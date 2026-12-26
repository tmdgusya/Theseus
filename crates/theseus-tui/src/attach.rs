//! Pictures that go with a message (`spec/Pictures.tla` `Attach`, `Remove`, `Say`).
//!
//! A picture in the box is its tag, `[Image 1: error.png]`: text among the text. What the box
//! shows is what is sent, so a picture goes exactly while its tag is there, and is taken out,
//! set aside and brought back with the words around it. One gets there only by what the sovereign
//! does here: dropping a file, pasting a picture, or typing the path of one, and then its tag is
//! on screen before anything is sent. Nothing a crew writes and no file of the project puts one
//! there.
//!
//! The file is read when its tag appears, and not again: what is sent is what was attached.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;
use std::time::Duration;

use ratatui::crossterm::event::KeyCode;
use theseus_ledger::{
    MessageId, NewAttachment, Original, Ref, content_hash, files, image_tag, is_own,
};
use theseus_pictures::{BYTES_PER_REQUEST, FILE, PER_REQUEST, Ready, is_picture};

use crate::Reply;
use crate::app::{Choice, Prompt, Tui, View};
use crate::connect::Typed;
use crate::svg;

/// Stands for a space inside a tag, so that a row of the box never breaks there and no two words
/// of the sovereign's are taken for one.
const JOIN: char = 0xa0 as char;
/// Most characters of a file's name in its tag.
const NAME: usize = 40;
/// How long a clipboard tool may take.
const PATIENCE: Duration = Duration::from_millis(1500);
const ENDINGS: [&str; 6] = [".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg"];

/// A message as the sovereign sends it, with its pictures and with what of it they pasted.
#[derive(Debug, Clone, Default)]
pub struct WithPictures {
    /// With the tag of each picture in them.
    pub words: String,
    pub about: Option<Ref>,
    pub pictures: Vec<NewAttachment>,
    /// The one model picked for this message, of [`Eyes::others`].
    pub model: Option<String>,
    /// The pieces of `words` that were pasted, not typed: they count as read, not said.
    pub pasted: Vec<String>,
}

/// Whether the model that would answer now takes pictures.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Eyes {
    /// Its name.
    pub model: String,
    pub sees: bool,
    /// Where it takes none: connected models that do, by what names each and what it is called.
    pub others: Vec<(String, String)>,
}

/// A picture whose tag is in the box, or was: a message set aside or wiped brings it back.
struct Attached {
    /// As the box has it, its spaces joined.
    tag: String,
    name: String,
    /// The path it was typed as, so that the same one is not attached twice.
    typed: Option<String>,
    picture: Making,
}

enum Making {
    /// Being made ready to leave the machine, on a thread of its own.
    Busy(Receiver<Result<(NewAttachment, Option<String>), String>>),
    Ready(Arc<NewAttachment>),
}

/// A message whose model takes no pictures, until the sovereign picks how it goes on.
struct Unseen {
    words: String,
    prompt: Prompt,
    eyes: Eyes,
}

#[derive(Default)]
pub(crate) struct Attachments {
    all: Vec<Attached>,
    /// Typed paths whose tag was taken out again: they stay words.
    declined: BTreeSet<String>,
    /// Enter was pressed while a picture was still being made ready.
    sending: bool,
    /// The model picked for the message in the box.
    model: Option<String>,
    unseen: Option<Unseen>,
}

/// What a file is called on screen: one line without what would end its tag.
fn shown_name(name: &str) -> String {
    let clean = |c: char| match c {
        '[' => '(',
        ']' => ')',
        c if c.is_control() || c.is_whitespace() => ' ',
        c => c,
    };
    let name: String = theseus_ledger::plain(name).chars().map(clean).collect();
    let name = name.trim();
    let length = name.chars().count();
    if length <= NAME {
        return name.to_owned();
    }
    // the end tells more than the middle: a screenshot's name ends in its time
    let start: String = name.chars().take(NAME / 2).collect();
    let end: String = name.chars().skip(length - (NAME / 2 - 1)).collect();
    format!("{start}…{end}")
}

/// The words of a drop: a shell's quotes and escapes, as terminals write the paths of dropped
/// files. `None`: a quote does not end.
fn split(text: &str) -> Option<Vec<String>> {
    let (mut out, mut word, mut any, mut quote) = (Vec::new(), String::new(), false, None);
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, '\'' | '"') => (quote, any) = (Some(c), true),
            (Some(q), c) if c == q => quote = None,
            (None, '\\') => word.push(chars.next()?),
            (Some('"'), '\\') => match chars.next()? {
                c @ ('"' | '\\' | '$' | '`') => word.push(c),
                c => word.extend(['\\', c]),
            },
            (None, c) if c.is_whitespace() => {
                if any || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                any = false;
            }
            (_, c) => word.push(c),
        }
    }
    if any || !word.is_empty() {
        out.push(word);
    }
    quote.is_none().then_some(out)
}

/// The file a word names: a path, `~/…`, or a `file://` address.
fn path_of(word: &str) -> Option<PathBuf> {
    if let Some(address) = word.strip_prefix("file://") {
        let path = &address[address.find('/')?..];
        let mut bytes = Vec::new();
        let mut rest = path.as_bytes();
        while let [first, more @ ..] = rest {
            let hex = |b: &u8| char::from(*b).to_digit(16).map(|n| n as u8);
            match (first, more) {
                (b'%', [a, b, after @ ..]) if hex(a).is_some() && hex(b).is_some() => {
                    bytes.push(hex(a)? * 16 + hex(b)?);
                    rest = after;
                }
                _ => {
                    bytes.push(*first);
                    rest = more;
                }
            }
        }
        return String::from_utf8(bytes).ok().map(PathBuf::from);
    }
    match word.strip_prefix("~/") {
        Some(rest) => Some(PathBuf::from(std::env::var_os("HOME")?).join(rest)),
        None => Some(PathBuf::from(word)),
    }
}

/// The files that `text` names and nothing else: what a terminal types when files are dropped on
/// it.
fn dropped(text: &str) -> Option<Vec<PathBuf>> {
    let file = |word: &str| path_of(word).filter(|p| p.is_absolute() && p.is_file());
    let text = text.trim();
    // some type the path as it is, spaces and all
    if let Some(path) = file(text) {
        return Some(vec![path]);
    }
    let lines: Option<Vec<_>> = text.lines().map(|l| file(l.trim())).collect();
    let words = || split(text)?.iter().map(|w| file(w)).collect();
    lines.or_else(words).filter(|files| !files.is_empty())
}

/// The path of a picture that `word` of a sentence names, and where it ends. After it may stand
/// what a sentence puts there: a comma, a closing quote, a Korean particle.
fn named(word: &str) -> Option<(&str, PathBuf)> {
    const OPENING: char = char::from_u32(0x2018).unwrap(); // the single quote of a sentence
    let word = word.trim_start_matches(['"', '\'', '`', '(', '<', '“', OPENING]);
    let small = word.to_ascii_lowercase();
    let ends = |ending: &&str| {
        let at = small.find(*ending)? + ending.len();
        let next = word[at..].chars().next();
        next.is_none_or(|c| !(c.is_ascii_alphanumeric() || "_-/\\".contains(c)))
            .then_some(at)
    };
    let at = ENDINGS.iter().filter_map(ends).min()?;
    // `a.png.txt`
    let mut after = word[at..].chars();
    if after.next() == Some('.') && after.next().is_some_and(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let path = path_of(&word[..at])?;
    (path.is_file() && begins_as_picture(&path)).then_some((&word[..at], path))
}

fn begins_as_picture(path: &Path) -> bool {
    let mut start = Vec::new();
    files::open(path)
        .and_then(|f| f.take(64 << 10).read_to_end(&mut start))
        .is_ok_and(|_| can_be_sent(&start))
}

/// A picture, or a drawing (SVG) one can be made of, by its content.
fn can_be_sent(bytes: &[u8]) -> bool {
    is_picture(bytes) || svg::size_in(bytes).is_some()
}

/// Makes what is in a file ready to leave the machine. A drawing never does itself: the guarded
/// process ([`svg`]) draws it, which follows nothing it refers to, and that picture goes.
fn make_ready(bytes: &[u8]) -> Result<Ready, String> {
    let drawing = (!is_picture(bytes)).then(|| svg::size_in(bytes)).flatten();
    let Some(((w, h), _)) = drawing else {
        return theseus_pictures::ready(bytes).map_err(|e| e.to_string());
    };
    let drawn = svg::draw_text(bytes.to_vec(), theseus_pictures::drawn_size(w, h))
        .map_err(|why| format!("cannot be sent: {why}"))?;
    theseus_pictures::drawing(drawn, w, h).map_err(|e| e.to_string())
}

/// Reads a file, and what it is called: the one a link leads to, so that nobody sends another
/// than they see.
fn read(path: &Path) -> Result<(PathBuf, Vec<u8>), String> {
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    files::open(&path)
        .and_then(|f| f.take(FILE + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    Ok((path, bytes))
}

// ── the clipboard ───────────────────────────────────────────────────────────────

/// What `tool` prints, if it is there, ends well and in time.
fn output(tool: &str, args: &[&str]) -> Option<Vec<u8>> {
    let mut child = Command::new(tool)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let from = child.stdout.take()?;
    let (to, heard) = channel();
    thread::spawn(move || {
        let mut out = Vec::new();
        let read = from.take(FILE + 1).read_to_end(&mut out);
        let _ = to.send(read.map(|_| out));
    });
    let out = heard.recv_timeout(PATIENCE);
    // it has said what it had to say, or is not going to
    let ended = match &out {
        Ok(_) => child.wait().is_ok_and(|status| status.success()),
        Err(_) => false,
    };
    if !ended {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    out.ok()?.ok().filter(|out| !out.is_empty())
}

/// The picture in the clipboard, by the platform's own tool. `None`: there is none, or no tool.
fn clipboard() -> Option<Vec<u8>> {
    const KINDS: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];
    let kind = |list: Vec<u8>| {
        let list = String::from_utf8_lossy(&list).into_owned();
        KINDS.into_iter().find(|k| list.lines().any(|l| l == *k))
    };
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    let wayland = || {
        let kind = kind(output("wl-paste", &["--list-types"])?)?;
        output("wl-paste", &["--no-newline", "--type", kind])
    };
    let x11 = || {
        let of = |target| output("xclip", &["-selection", "clipboard", "-t", target, "-o"]);
        of(kind(of("TARGETS")?)?)
    };
    let mac = || {
        output("pngpaste", &["-"]).or_else(|| {
            // «data PNGf89504E47…»
            // guillemets, by number: they are for the tool, and nothing here draws them
            let (open, close) = (0xab as char, 0xbb as char);
            let ask = format!("the clipboard as {open}class PNGf{close}");
            let said = output("osascript", &["-e", &ask])?;
            let said = String::from_utf8_lossy(&said);
            let hex = said
                .split("PNGf")
                .nth(1)?
                .trim_end()
                .trim_end_matches(close);
            let pair = |i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
            (0..hex.len()).step_by(2).map(pair).collect()
        })
    };
    let there = |picture: Option<Vec<u8>>| picture.filter(|p| is_picture(p));
    if cfg!(target_os = "macos") {
        return there(mac());
    }
    let first = there(set("WAYLAND_DISPLAY").then(wayland).flatten());
    first.or_else(|| there(set("DISPLAY").then(x11).flatten()))
}

// ── tags in the text ────────────────────────────────────────────────────────────

/// `text` as it is read: a tag's spaces are spaces.
pub(crate) fn spaced(text: &str) -> String {
    text.replace(JOIN, " ")
}

/// Whether a word of the box, as [`spaced`] has not touched it, is a tag.
pub(crate) fn is_tag(word: &str) -> bool {
    word.strip_prefix("[Image")
        .is_some_and(|rest| rest.starts_with(JOIN))
}

/// `text` without `tag`, and without the space it leaves behind.
fn without(text: &str, tag: &str) -> String {
    let Some(at) = text.find(tag) else {
        return text.to_owned();
    };
    let (before, after) = (&text[..at], &text[at + tag.len()..]);
    let after = match before.chars().last() {
        None | Some(' ' | '\n') => after.strip_prefix(' ').unwrap_or(after),
        Some(_) => after,
    };
    format!("{before}{after}")
}

impl Attachments {
    /// Those whose tag is in `text`, in its order.
    fn in_text(&self, text: &str) -> Vec<&Attached> {
        let mut out: Vec<_> = (self.all.iter())
            .filter_map(|a| Some((text.find(&a.tag)?, a)))
            .collect();
        out.sort_by_key(|(at, _)| *at);
        out.into_iter().map(|(_, a)| a).collect()
    }

    /// A tag no other picture has, numbered on from those in `text`.
    fn tag(&self, text: &str, name: &str) -> String {
        let taken = |tag: &String| self.all.iter().any(|a| a.tag == *tag);
        let from = self.in_text(text).len() as u32 + 1;
        (from..)
            .map(|n| image_tag(n, name).replace(' ', &JOIN.to_string()))
            .find(|tag| !taken(tag))
            .expect("numbers do not run out")
    }

    /// Hears what became of pictures being made ready: what to tell, the tags of those that
    /// cannot be sent, and whether something changed.
    fn hear(&mut self) -> (Vec<String>, Vec<String>, bool) {
        let (mut said, mut gone, mut changed) = (Vec::new(), Vec::new(), false);
        for a in &mut self.all {
            let Making::Busy(from) = &a.picture else {
                continue;
            };
            let made = match from.try_recv() {
                Ok(made) => made,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => Err("cannot be read".into()),
            };
            changed = true;
            match made {
                Ok((picture, note)) => {
                    a.picture = Making::Ready(Arc::new(picture));
                    said.extend(note.map(|note| format!("{}: {note}", a.name)));
                }
                Err(why) => {
                    said.push(format!("{} {why}", a.name));
                    gone.push(a.tag.clone());
                }
            }
        }
        self.all.retain(|a| !gone.contains(&a.tag));
        (said, gone, changed)
    }

    fn busy(&self) -> bool {
        self.all
            .iter()
            .any(|a| matches!(a.picture, Making::Busy(_)))
    }

    /// Whether a picture goes with `text`.
    pub fn mentioned(&self, text: &str) -> bool {
        !self.in_text(text).is_empty()
    }

    /// A message waits on its card for the sovereign's pick.
    pub fn waits(&self) -> bool {
        self.unseen.is_some()
    }
}

/// What of `piece` stands in `words` as it was pasted: all of it, or else its lines, or else the
/// sentences of a line. A single word of it counts only as a line of its own: anywhere else they may
/// well have typed it.
fn left_of<'p>(piece: &'p str, words: &str) -> Vec<&'p str> {
    let has_words = |s: &str| s.contains(char::is_alphanumeric);
    if has_words(piece) && words.contains(piece) {
        return vec![piece];
    }
    let stands = |s: &str| {
        let several = s.split_whitespace().nth(1).is_some();
        has_words(s) && (several && words.contains(s) || words.lines().any(|l| l.trim() == s))
    };
    let mut left = Vec::new();
    for line in piece.lines().map(str::trim) {
        match stands(line) {
            true => left.push(line),
            false => {
                let sentences = line.split_inclusive(['.', '!', '?']).map(str::trim);
                left.extend(sentences.filter(|s| *s != line && stands(s)));
            }
        }
    }
    left
}

impl Tui {
    /// Puts a picture in the box, where the cursor is. `Err`: why not.
    fn attach(
        &mut self,
        name: &str,
        path: Option<&Path>,
        typed: Option<String>,
        bytes: Vec<u8>,
    ) -> Result<(), String> {
        if self.attached.in_text(&self.console.line.text).len() >= PER_REQUEST {
            return Err(format!(
                "{PER_REQUEST} pictures go with one message at most"
            ));
        }
        let name = shown_name(name);
        let tag = self.attached.tag(&self.console.line.text, &name);
        let (to, made) = channel();
        let path = path.map(|p| p.display().to_string());
        let called = name.clone();
        thread::spawn(move || {
            let ready = make_ready(&bytes).map(|r| {
                let note = r.note();
                let original = Original {
                    hash: content_hash(&bytes),
                    media_type: r.original_type.into(),
                    size: bytes.len() as u64,
                    width: r.original_width,
                    height: r.original_height,
                };
                let picture = NewAttachment {
                    number: 1,
                    name: called,
                    media_type: r.media_type.into(),
                    width: r.width,
                    height: r.height,
                    bytes: r.bytes,
                    path,
                    original,
                };
                (picture, note)
            });
            let _ = to.send(ready);
        });
        self.attached.all.push(Attached {
            tag: tag.clone(),
            name,
            typed,
            picture: Making::Busy(made),
        });
        let line = &mut self.console.line;
        let before = line.text.chars().nth(line.cursor.wrapping_sub(1));
        let lead = if before.is_none_or(char::is_whitespace) {
            ""
        } else {
            " "
        };
        line.insert(&format!("{lead}{tag} "));
        self.dirty = true;
        Ok(())
    }

    /// What is typed now is a message, not a command or a decision: a picture can go with it.
    fn takes_pictures(&self) -> bool {
        let text = &self.console.line.text;
        self.console.prompt.talks()
            && !crate::is_command(text.trim_start())
            && !self.before_the_goal()
    }

    /// What is typed goes to the first goal, which is all words. Before one is stated a model that
    /// is connected answers, pictures too.
    fn before_the_goal(&self) -> bool {
        (self.is_blank() && self.blocked().is_some())
            || self.first_goal.as_ref().is_some_and(|f| !f.g.is_over())
    }

    fn told_of(&mut self, why: Option<String>, what: &str) {
        self.notice = Some(match why {
            Some(why) => (format!("✗ {why}"), true),
            None => match self.eyes() {
                Some(eyes) if !eyes.sees => {
                    let model = eyes.model;
                    let line = format!("{model} takes no pictures · Enter shows what you can do");
                    (line, false)
                }
                _ => (what.to_owned(), false),
            },
        });
    }

    /// A paste that is the paths of dropped files, or an empty one, which is how terminals paste
    /// a picture. `false`: it is text like any other.
    pub(crate) fn paste_pictures(&mut self, text: &str) -> bool {
        if !self.takes_pictures() {
            return false;
        }
        if text.trim().is_empty() {
            return self.paste_clipboard();
        }
        let Some(files) = dropped(text) else {
            return false;
        };
        let (mut refused, mut any) = (None, false);
        for file in files {
            let put = read(&file).and_then(|(path, bytes)| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                match can_be_sent(&bytes) {
                    true => self.attach(&name, Some(&path), None, bytes),
                    false => match theseus_pictures::ready(&bytes) {
                        Err(why) => Err(format!("{} {why}", shown_name(&name))),
                        Ok(_) => Err(format!("{} cannot be sent", shown_name(&name))),
                    },
                }
            });
            match put {
                Ok(()) => any = true,
                // the path stays, as the words it is
                Err(why) => {
                    let looks = ENDINGS.iter().chain(&[".heic", ".bmp", ".avif", ".tiff"]);
                    let name = file.to_string_lossy().to_lowercase();
                    let meant = looks.into_iter().any(|e| name.ends_with(e));
                    refused = refused.or(meant.then_some(why));
                    self.console.line.insert(&format!("{} ", file.display()));
                }
            }
        }
        if any || refused.is_some() {
            self.told_of(
                refused,
                "It goes with your message · Backspace takes it out",
            );
        }
        true
    }

    /// The picture in the clipboard goes into the box. `false`: there is none.
    pub(crate) fn paste_clipboard(&mut self) -> bool {
        if !self.takes_pictures() {
            return false;
        }
        let Some(bytes) = clipboard() else {
            return false;
        };
        let refused = self.attach("pasted picture", None, None, bytes).err();
        self.told_of(
            refused,
            "It goes with your message · Backspace takes it out",
        );
        true
    }

    /// The word before the cursor is the path of a picture: its tag appears beside it, before
    /// anything is sent. The path stays, for it is part of the sentence.
    pub(crate) fn name_picture(&mut self) -> bool {
        if !self.takes_pictures() {
            return false;
        }
        let line = &self.console.line;
        let before: String = line.text.chars().take(line.cursor).collect();
        let Some(word) = before.split(char::is_whitespace).rfind(|w| !w.is_empty()) else {
            return false;
        };
        let Some((typed, path)) = named(word) else {
            return false;
        };
        let typed = typed.to_owned();
        let there = self.attached.in_text(&self.console.line.text);
        if self.attached.declined.contains(&typed)
            || there.iter().any(|a| a.typed.as_deref() == Some(&*typed))
        {
            return false;
        }
        let put = read(&path).and_then(|(path, bytes)| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.attach(&name, Some(&path), Some(typed.clone()), bytes)
        });
        if put.is_err() {
            self.attached.declined.insert(typed);
        }
        let there = "It goes along as a picture · Enter sends · Backspace takes it out";
        self.told_of(put.err(), there);
        true
    }

    /// Moves over a tag, or takes it out, as if it were one letter. `false`: there is none.
    pub(crate) fn tag_key(&mut self, code: KeyCode) -> bool {
        let line = &mut self.console.line;
        let at = |n: usize| {
            line.text
                .char_indices()
                .nth(n)
                .map_or(line.text.len(), |(i, _)| i)
        };
        let (before, after) = line.text.split_at(at(line.cursor));
        let back = matches!(code, KeyCode::Backspace | KeyCode::Left);
        let found = self.attached.all.iter().find(|a| match back {
            true => before.ends_with(&a.tag),
            false => after.starts_with(&a.tag),
        });
        let Some(a) = found else {
            return false;
        };
        let length = a.tag.chars().count();
        match code {
            KeyCode::Left => line.cursor -= length,
            KeyCode::Right => line.cursor += length,
            KeyCode::Backspace | KeyCode::Delete => {
                let start = if back {
                    before.len() - a.tag.len()
                } else {
                    before.len()
                };
                let end = start + a.tag.len();
                line.text.replace_range(start..end, "");
                line.cursor -= if back { length } else { 0 };
                self.attached.declined.extend(a.typed.clone());
                self.attached.model = None;
            }
            _ => return false,
        }
        true
    }

    /// Whether what is in the box cannot go out as it is yet, because of a picture. What there is
    /// to do about it is on the screen then, and the words are kept.
    pub(crate) fn pictures_wait(&mut self, command: bool) -> bool {
        self.attached.sending = false;
        if !command && self.name_picture() {
            return true;
        }
        let text = self.console.line.text.clone();
        let there = self.attached.in_text(&text);
        if there.is_empty() {
            return false;
        }
        let no = |why: &str| Some((why.to_owned(), true));
        if command || !self.console.prompt.talks() {
            self.notice =
                no("✗ a picture goes with a message only: take it out, or say it in words");
            return true;
        }
        if self.before_the_goal() {
            self.notice =
                no("✗ first tell me the goal in words; pictures can go with what you say after");
            return true;
        }
        let mut size = 0;
        for a in there {
            match &a.picture {
                Making::Busy(_) => {
                    let line = format!("making {} ready to send…", a.name);
                    self.notice = Some((line, false));
                    self.attached.sending = true;
                    return true;
                }
                Making::Ready(p) => size += p.bytes.len(),
            }
        }
        if size > BYTES_PER_REQUEST {
            self.notice = no("✗ these pictures are too heavy for one message: take one out");
            return true;
        }
        if self.attached.model.is_some() {
            return false;
        }
        let Some(eyes) = self.eyes().filter(|e| !e.sees) else {
            return false;
        };
        if self.attached.waits() {
            self.notice = no("✗ your message above still waits for your pick");
            return true;
        }
        self.attached.unseen = Some(Unseen {
            words: text,
            prompt: self.console.prompt,
            eyes,
        });
        self.console.line = Typed::default();
        self.talk_again();
        self.chat.top = None;
        self.chat.pick = None;
        self.go(View::Chat);
        true
    }

    /// Which model would answer now ([`crate::Bridge::eyes`]).
    fn eyes(&mut self) -> Option<Eyes> {
        self.ask_engine(|b| b.eyes()).flatten()
    }

    /// Sends a message, with the pictures whose tags are in it, numbered in its order.
    pub(crate) fn deliver(&mut self, words: &str, about: Option<Ref>) -> Reply {
        let mut words = words.to_owned();
        let mut pictures = Vec::new();
        for a in self.attached.in_text(&words.clone()) {
            let Making::Ready(p) = &a.picture else {
                return Err(format!("{} is not ready yet", a.name));
            };
            let mut p = NewAttachment::clone(p);
            p.number = pictures.len() as u32 + 1;
            // once is enough
            words = words.replacen(&a.tag, &p.tag(), 1).replace(&a.tag, "");
            pictures.push(p);
        }
        let pasted = self.pasted_in(&words);
        if pictures.is_empty() && pasted.is_empty() {
            return match about {
                Some(Ref::Petition(p)) => self.has_engine(move |b| b.discuss(p, &words)),
                Some(Ref::Proposal(p)) => self.has_engine(move |b| b.discuss_proposal(p, &words)),
                Some(Ref::Task(t)) => self.has_engine(move |b| b.discuss_work(t, &words)),
                _ => self.submits(&words),
            };
        }
        let model = self.attached.model.take();
        let said = WithPictures {
            words,
            about,
            pictures,
            model,
            pasted,
        };
        let reply = self.has_engine(move |b| b.say_with(said));
        if reply.is_ok() {
            self.attached.declined.clear();
        }
        reply
    }

    /// What of `words` was pasted into the box. Of a piece that was changed since, it is what still
    /// reads as it did; and what is left of a page is still a page's, so it keeps a line break
    /// ([`is_own`]).
    pub(crate) fn pasted_in(&self, words: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        for piece in &self.pasted {
            let left = left_of(piece.trim(), words);
            match left.as_slice() {
                [] => {}
                [all] if *all == piece.trim() => found.push(piece.clone()),
                _ if is_own(piece) => found.extend(left.iter().map(|&l| l.to_owned())),
                _ => found.push(left.join("\n") + "\n"),
            }
        }
        found.sort();
        found.dedup();
        found
    }

    /// Forgets the pictures no words mention any more, and what was pasted into none.
    pub(crate) fn drop_pictures(&mut self) {
        let mut texts: Vec<&str> = self.drafts.values().map(String::as_str).collect();
        texts.push(&self.console.line.text);
        texts.extend(self.console.wiped.as_deref());
        texts.extend(self.attached.unseen.as_ref().map(|u| &*u.words));
        self.attached
            .all
            .retain(|a| texts.iter().any(|t| t.contains(&a.tag)));
        texts.extend(self.held.as_ref().map(|h| &*h.words));
        if let Some(o) = &self.opener {
            texts.push(&o.words);
            texts.extend(o.before.as_deref());
        }
        self.pasted
            .retain(|p| texts.iter().any(|t| !left_of(p.trim(), t).is_empty()));
    }

    /// Hears of pictures made ready, and sends the message that waited for them.
    pub(crate) fn hear_pictures(&mut self) {
        let (said, gone, changed) = self.attached.hear();
        if !changed {
            return;
        }
        self.dirty = true;
        for tag in &gone {
            let text = without(&self.console.line.text, tag);
            self.console.line = Typed::new(text);
        }
        if !said.is_empty() {
            let bad = !gone.is_empty();
            self.attached.sending &= !bad;
            let mark = if bad { "✗ " } else { "" };
            self.notice = Some((format!("{mark}{}", said.join(" · ")), bad));
        }
        if self.attached.sending && !self.attached.busy() {
            self.submit();
        }
    }

    pub(crate) fn making_pictures(&self) -> bool {
        self.attached.busy()
    }

    /// A key while a message waits for its pictures: it is not sent by itself any more.
    pub(crate) fn hold_pictures(&mut self) {
        self.attached.sending = false;
    }

    /// `text`, a message of the ledger, as the box takes it: its pictures are attached again.
    pub(crate) fn attached_again(&mut self, message: MessageId, text: &str) -> String {
        let again = (self.reader.conn()).map(|conn| theseus_ledger::said_again(conn, message));
        let pasted = (self.reader.conn()).map(|conn| theseus_ledger::pasted(conn, message));
        self.pasted
            .extend(pasted.and_then(Result::ok).unwrap_or_default());
        let mut text = text.to_owned();
        for p in again.and_then(Result::ok).unwrap_or_default() {
            let tag = self.attached.tag("", &p.name);
            text = text.replacen(&p.tag(), &tag, 1);
            self.attached.all.push(Attached {
                tag,
                name: p.name.clone(),
                typed: None,
                picture: Making::Ready(Arc::new(p)),
            });
        }
        text
    }

    // ── a model that takes no pictures ──────────────────────────────────────────

    /// The message that waits, for its card: its words, and why it was not sent.
    pub(crate) fn unseen(&self) -> Option<(String, String)> {
        let u = self.attached.unseen.as_ref()?;
        let more = match u.eyes.others.is_empty() {
            true => " None of your other models does either; /models connects one.",
            false => "",
        };
        let why = format!(
            "{} takes no pictures. Nothing was sent.{more}",
            u.eyes.model
        );
        Some((spaced(&u.words), why))
    }

    pub(crate) fn unseen_choices(&self) -> Vec<(Choice, String)> {
        let Some(u) = &self.attached.unseen else {
            return Vec::new();
        };
        let ask = |(n, (_, name)): (usize, &(String, String))| {
            (Choice::AskOther(n), format!("Ask {name}, this once"))
        };
        let mut out: Vec<_> = u.eyes.others.iter().enumerate().map(ask).collect();
        if !self.bare_words(&u.words).is_empty() {
            let without = "Send it without the picture".to_owned();
            out.push((Choice::Unpictured, without));
        }
        out.push((Choice::Rework, "Change it".to_owned()));
        out
    }

    fn bare_words(&self, words: &str) -> String {
        let tags = self.attached.in_text(words);
        let bare = tags
            .iter()
            .fold(words.to_owned(), |t, a| without(&t, &a.tag));
        bare.trim().to_owned()
    }

    pub(crate) fn choose_unseen(&mut self, choice: Choice) {
        let Some(u) = self.attached.unseen.take() else {
            return;
        };
        let words = match choice {
            Choice::Unpictured => self.bare_words(&u.words),
            _ => u.words.clone(),
        };
        self.ask(u.prompt, Some(&words));
        match choice {
            Choice::AskOther(n) => {
                self.attached.model = u.eyes.others.get(n).map(|(spec, _)| spec.clone());
                self.submit();
            }
            Choice::Unpictured => self.submit(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    #[test]
    fn dropped_files_are_known_however_a_terminal_writes_them() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a b's.png"), dir.path().join("한글.png"));
        std::fs::write(&a, PNG).unwrap();
        std::fs::write(&b, PNG).unwrap();
        let d = dir.path().display();
        for text in [
            format!("{d}/a b's.png"),
            format!("\"{d}/a b's.png\""),
            format!("'{d}/a b'\\''s.png' "),
            format!("{d}/a\\ b\\'s.png\r\n"),
            format!("file://{d}/a%20b%27s.png\r\n"),
            format!("file://localhost{d}/a%20b's.png"),
        ] {
            assert_eq!(dropped(&text), Some(vec![a.clone()]), "{text}");
        }
        for text in [
            format!("'{d}/a b'\\''s.png' '{d}/한글.png'"),
            format!("{d}/a b's.png\n{d}/한글.png"),
        ] {
            assert_eq!(dropped(&text), Some(vec![a.clone(), b.clone()]), "{text}");
        }
        for text in [
            "".to_owned(),
            "a b's.png".into(),
            format!("look at {d}/한글.png"),
            format!("{d}/none.png"),
            format!("{d}"),
            "it's".into(),
        ] {
            assert_eq!(dropped(&text), None, "{text}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn no_picture_is_read_out_of_the_ledger() {
        let dir = tempfile::tempdir().unwrap();
        let (db, png) = (dir.path().join("l.db"), dir.path().join("shot.png"));
        std::fs::write(&db, PNG).unwrap();
        std::os::unix::fs::symlink(&db, &png).unwrap();
        let sees = || {
            (
                named(&png.display().to_string()).is_some(),
                read(&png).is_ok(),
            )
        };
        assert_eq!(sees(), (true, true));
        files::opened(&db);
        assert_eq!(sees(), (false, false));
        assert!(read(&png).unwrap_err().contains("belongs to the ledger"));
    }

    #[test]
    fn a_path_in_a_sentence_ends_where_the_file_name_does() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("shot.png");
        std::fs::write(&png, PNG).unwrap();
        std::fs::write(dir.path().join("words.png"), "no picture").unwrap();
        let p = png.display().to_string();
        for word in [
            p.clone(),
            format!("{p}."),
            format!("({p}),"),
            format!("\"{p}\""),
            format!("{p}에서"),
        ] {
            assert_eq!(named(&word), Some((&*p, png.clone())), "{word}");
        }
        for word in [
            format!("{p}.txt"),
            format!("{p}s"),
            format!("{p}/x"),
            format!("{}/words.png", dir.path().display()),
            format!("{}/none.png", dir.path().display()),
            ".png".into(),
            "png".into(),
        ] {
            assert_eq!(named(&word), None, "{word}");
        }
    }

    #[test]
    fn a_name_cannot_end_its_tag_or_begin_a_line() {
        assert_eq!(shown_name("a]\n[b.png"), "a) (b.png");
        let long = format!("{}-12.30.01.png", "x".repeat(80));
        let short = shown_name(&long);
        assert_eq!(short.chars().count(), NAME);
        assert!(short.ends_with("-12.30.01.png"), "{short}");
        assert_eq!(without("see [T] now", "[T]"), "see now");
        assert_eq!(without("[T] now", "[T]"), "now");
        assert_eq!(without("see [T]", "[T]"), "see ");
    }
}
