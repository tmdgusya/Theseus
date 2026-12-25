//! What the fonts of this computer have of what Theseus shows, asked of fontconfig.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::machine::{Machine, Place, Terminal};
use super::spacing::loose;
use super::{CASCADIA, D2CODING, DOTS, Font, KOREAN, LINES, SIGNS, install, mend};

/// What no font here has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lack {
    pub korean: bool,
    pub signs: String,
    pub lines: bool,
    pub dots: bool,
}

impl Lack {
    pub fn nothing(&self) -> bool {
        *self == Lack::default()
    }

    /// The fonts that have it.
    pub fn fonts(&self) -> Vec<&'static Font> {
        let first = self.korean || self.lines || !self.signs.is_empty();
        let all = [(first, &D2CODING), (self.dots, &CASCADIA)];
        all.into_iter()
            .filter_map(|(it, f)| it.then_some(f))
            .collect()
    }
}

/// Why fonts are not installed from here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Why {
    pub text: String,
    /// It may be otherwise the next time.
    pub again: bool,
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl Why {
    pub(super) fn again(text: impl Into<String>) -> Why {
        Why {
            text: text.into(),
            again: true,
        }
    }

    pub(super) fn never(text: impl Into<String>) -> Why {
        Why {
            text: text.into(),
            again: false,
        }
    }
}

/// Why nothing in this place can be installed for the terminal that shows Theseus.
pub fn elsewhere(place: Place) -> Option<Why> {
    let (d2, cascadia) = (D2CODING.name, CASCADIA.name);
    Some(Why::never(match place {
        Place::Here | Place::Mac => return None,
        Place::Ssh => format!(
            "over SSH your own computer draws the letters, so {d2} and {cascadia} belong there"
        ),
        Place::Wsl => {
            format!("in WSL Windows draws the letters, so {d2} and {cascadia} belong there")
        }
        Place::Container => format!(
            "in a container the computer around it draws the letters, so {d2} and {cascadia} belong there"
        ),
        Place::Console => "the text console draws only its own few letters".to_owned(),
        Place::Sudo => {
            "fonts go into your own folder; run `theseus fonts install` without sudo".to_owned()
        }
    }))
}

/// One font as `fc-list` tells of it.
pub(super) struct Installed {
    /// Every letter is as wide as the next, or exactly twice.
    pub(super) even: bool,
    has: Letters,
}

impl Installed {
    pub(super) fn read(line: &str) -> Option<Installed> {
        let mut fields = line.splitn(4, '\t');
        let (spacing, color, family, has) = (
            fields.next()?,
            fields.next()?,
            fields.next()?,
            fields.next()?,
        );
        // emoji take two cells
        if color == "True" {
            return None;
        }
        // fontconfig calls 90 dual, 100 mono and 110 charcell, and leaves some fonts out that
        // are; the ones for Chinese, Japanese and Korean have signs two cells wide
        let even = spacing.parse().is_ok_and(|n: u32| n >= 90)
            || (family.contains("Mono") && !family.contains("CJK"));
        Some(Installed {
            even,
            has: Letters::read(has),
        })
    }

    pub(super) fn has(&self, c: char) -> bool {
        self.has.has(c)
    }
}

/// The characters of a font as fontconfig writes them: `first, last`, in order.
pub(super) struct Letters(Vec<(u32, u32)>);

impl Letters {
    pub(super) fn read(charset: &str) -> Letters {
        let hex = |s| u32::from_str_radix(s, 16).ok();
        let has = charset.split_whitespace().filter_map(|r| {
            let (first, last) = r.split_once('-').unwrap_or((r, r));
            Some((hex(first)?, hex(last)?))
        });
        Letters(has.collect())
    }

    pub(super) fn has(&self, c: char) -> bool {
        let c = u32::from(c);
        let after = self.0.partition_point(|(first, _)| *first <= c);
        after > 0 && self.0[after - 1].1 >= c
    }
}

/// What the fonts here lack, or why that cannot be told.
pub fn look(m: &Machine) -> Result<Lack, Why> {
    let place = m.place();
    if let Some(why) = elsewhere(place) {
        return Err(why);
    }
    if place == Place::Mac {
        return Err(Why::never(
            "macOS does not say which characters its fonts have",
        ));
    }
    let format = "%{spacing}\t%{color}\t%{family}\t%{charset}\n";
    let listed = m.ask("fc-list", &["--format", format]).ok_or_else(|| {
        Why::again("fontconfig, which programs here find fonts with, is not installed")
    })?;
    let fonts: Vec<Installed> = listed.lines().filter_map(Installed::read).collect();
    // one cell wide: only a font whose letters are all that wide has it at the right width
    let sign = |c: char| fonts.iter().any(|f| f.even && f.has(c));
    // Korean is two cells wide, and fits them in any font
    let wide = |c: char| fonts.iter().any(|f| f.has(c));
    let terminal = m.terminal();
    Ok(Lack {
        korean: !KOREAN.chars().all(wide),
        signs: SIGNS.chars().filter(|c| !sign(*c)).collect(),
        lines: !terminal.is_some_and(|t| t.lines) && !LINES.chars().all(sign),
        dots: !terminal.is_some_and(|t| t.dots) && !DOTS.chars().all(sign),
    })
}

/// [`look`] that leaves nothing behind, for before anyone asked. Fontconfig keeps what it read
/// for the next program, in the user's cache folder; here that goes to a folder that is thrown
/// away, and what the cache has already is read all the same.
pub fn peek(m: &Machine) -> Result<Lack, Why> {
    if let Some(why) = elsewhere(m.place()) {
        return Err(why);
    }
    let aside = Aside::new(m).map_err(|e| Why::again(e.to_string()))?;
    look(&aside.machine(m))
}

/// A folder in the temporary one, removed when this goes.
pub(super) struct Aside(PathBuf);

impl Aside {
    /// `m` as fontconfig sees it when what it keeps goes in here.
    pub(super) fn machine(&self, m: &Machine) -> Machine {
        let mut m = m.clone();
        m.env
            .insert("FONTCONFIG_FILE".into(), self.0.join("fonts.conf").into());
        m
    }

    pub(super) fn new(m: &Machine) -> std::io::Result<Aside> {
        let tmp = m.env.get(&OsString::from("TMPDIR"));
        let tmp = tmp
            .filter(|t| !t.is_empty())
            .map_or("/tmp".into(), PathBuf::from);
        static LOOKS: AtomicUsize = AtomicUsize::new(0);
        let (pid, n) = (std::process::id(), LOOKS.fetch_add(1, Ordering::Relaxed));
        let at = tmp.join(format!("fonts-{pid}-{n}"));
        // whoever made it first, it is not ours
        std::fs::create_dir(&at)?;
        let aside = Aside(at);
        // the settings in force, by the name fontconfig finds them under
        let set = m.env.get(&OsString::from("FONTCONFIG_FILE"));
        let set = set
            .filter(|s| !s.is_empty())
            .map_or("fonts.conf".into(), PathBuf::from);
        let xml = |p: &Path| {
            let text = p.display().to_string();
            text.replace('&', "&amp;").replace('<', "&lt;")
        };
        let conf = format!(
            "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n\
             <fontconfig><cachedir>{}</cachedir><include>{}</include></fontconfig>\n",
            xml(&aside.0),
            xml(&set)
        );
        std::fs::write(aside.0.join("fonts.conf"), conf)?;
        Ok(aside)
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What to type to install, to have Korean set and to take that back.
pub struct How {
    pub install: &'static str,
    pub set: &'static str,
    pub undo: &'static str,
}

/// `theseus fonts` and `/fonts`: what is there, what is missing, how Korean stands, and what to
/// do about it.
pub fn report(m: &Machine, typed: &How) -> String {
    let how = typed.install;
    let mut out = String::new();
    let mut say = |line: &str| {
        let _ = writeln!(out, "{line}");
    };
    match peek(m) {
        Ok(lack) if lack.nothing() => {
            say("Every character Theseus shows has a font here, Korean text included.");
            if let (Some(t), true) = (m.terminal(), install::placed(m, &D2CODING)) {
                say(&format!(
                    "Should some still look wrong, set the font of {}:",
                    t.name
                ));
                say(&format!("  {}", t.choose));
            }
        }
        Ok(lack) => {
            let t = m.terminal();
            let drawn = |it: bool| match t.filter(|_| it) {
                Some(t) => format!("{} draws them itself", t.name),
                None => "here".to_owned(),
            };
            let row = |missing: bool, there: String| match missing {
                true => "missing".to_owned(),
                false => there,
            };
            let signs = match lack.signs.chars().count() {
                0 => "here".to_owned(),
                n => format!("{n} missing: {}", spaced(&lack.signs)),
            };
            say("What Theseus shows, and whether a font here has it:");
            say(&format!(
                "  Korean text       {}",
                row(lack.korean, "here".into())
            ));
            say(&format!("  signs             {signs}"));
            let lines = row(lack.lines, drawn(t.is_some_and(|t| t.lines)));
            say(&format!("  lines and blocks  {lines}"));
            let dots = row(lack.dots, drawn(t.is_some_and(|t| t.dots)));
            say(&format!("  dots of the ship  {dots}"));
            let folder = m.folder().map_or_else(String::new, |f| {
                format!(" to your own fonts, in {}", m.shown(&f))
            });
            say(&format!(
                "{how} adds {}{folder}.",
                named(&lack.fonts(), true)
            ));
        }
        Err(why) => {
            let place = m.place();
            let mac = place == Place::Mac;
            say(&format!(
                "Whether every character has a font cannot be told: {why}."
            ));
            if mac {
                say(&format!(
                    "Most Macs have all of them. If you see boxes: {how}"
                ));
            } else if matches!(place, Place::Ssh | Place::Wsl | Place::Container) {
                say("If you see boxes instead of letters, install these there:");
                for f in [&D2CODING, &CASCADIA] {
                    say(&format!("  {:<14} {}", f.name, f.page));
                }
                if place != Place::Wsl {
                    say("With Theseus on that computer, `theseus fonts install` does it.");
                }
            } else if why.again {
                say(&format!("Once it is: {how}"));
            }
            if let Some(t) = m.terminal().filter(|_| place != Place::Sudo) {
                say(&format!("Then, if need be, set the font of {}:", t.name));
                say(&format!("  {}", t.choose));
            }
        }
    }
    for line in korean(m, typed) {
        say(&line);
    }
    if let Some(done) = install::last(m) {
        say(&done);
    }
    out.trim_end().to_owned()
}

/// How Korean letters stand in this terminal, and what mends it.
fn korean(m: &Machine, typed: &How) -> Vec<String> {
    let place = m.place();
    // the letters have to be there first
    if !matches!(place, Place::Here | Place::Mac) || peek(m).is_ok_and(|lack| lack.korean) {
        return Vec::new();
    }
    let by_hand = |t: &Terminal| {
        let has = m.ask("fc-list", &[D2CODING.name, "family"]);
        let there = has.is_some_and(|said| !said.trim().is_empty());
        let get = match there {
            true => String::new(),
            false => format!(" It is at {}", D2CODING.page),
        };
        let how = t.korean.unwrap_or(t.choose);
        vec![
            format!("By hand, D2Coding mends it in {}.{get}", t.name),
            format!("  {how}"),
        ]
    };
    match loose(m) {
        Ok(None) => {
            let back = match mend::is_set(m) {
                true => format!(" {} takes back what I set.", typed.undo),
                false => String::new(),
            };
            vec![format!("Korean letters stand as they should here.{back}")]
        }
        Ok(Some(found)) => {
            let mut out = vec![found.told()];
            match mend::plan(m, found) {
                Ok(_) => out.push(format!(
                    "I can mend that. {} shows the change first.",
                    typed.set
                )),
                Err(why) => {
                    out.push(format!("I cannot set it: {why}."));
                    out.extend(m.terminal().map(by_hand).into_iter().flatten());
                }
            }
            out
        }
        Err(why) => {
            let mut out = vec![format!("How Korean letters stand cannot be told: {why}.")];
            if let Some(t) = m.terminal() {
                out.push("If you see a gap beside each of them:".into());
                out.extend(by_hand(t));
            }
            out
        }
    }
}

fn spaced(signs: &str) -> String {
    let all: Vec<String> = signs.chars().map(String::from).collect();
    all.join(" ")
}

/// `D2Coding (4.1 MB) and Cascadia Mono (0.7 MB)`.
pub(super) fn named(fonts: &[&Font], sizes: bool) -> String {
    let all: Vec<String> = fonts
        .iter()
        .map(|f| match sizes {
            true => format!("{} ({:.1} MB)", f.name, f.file.bytes as f64 / 1e6),
            false => f.name.to_owned(),
        })
        .collect();
    all.join(" and ")
}
