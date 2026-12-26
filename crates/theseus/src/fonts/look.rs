//! What the fonts of this computer have of what Theseus shows, asked of fontconfig.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use theseus_lang::{Lang, Phrase};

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
    pub text: Phrase,
    /// It may be otherwise the next time.
    pub again: bool,
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.text.en())
    }
}

impl Why {
    pub(super) fn again(text: impl Into<Phrase>) -> Why {
        Why {
            text: text.into(),
            again: true,
        }
    }

    pub(super) fn never(text: impl Into<Phrase>) -> Why {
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
        Place::Ssh => Phrase::of(|l| l.fonts.over_ssh(&d2, &cascadia)),
        Place::Wsl => Phrase::of(|l| l.fonts.in_wsl(&d2, &cascadia)),
        Place::Container => Phrase::of(|l| l.fonts.in_container(&d2, &cascadia)),
        Place::Console => Phrase::of(|l| l.fonts.console),
        Place::Sudo => Phrase::of(|l| l.fonts.no_sudo),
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
        return Err(Why::never(Phrase::of(|l| l.fonts.mac_mute)));
    }
    let format = "%{spacing}\t%{color}\t%{family}\t%{charset}\n";
    let listed = m
        .ask("fc-list", &["--format", format])
        .ok_or_else(|| Why::again(Phrase::of(|l| l.fonts.no_fontconfig)))?;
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
pub fn report(m: &Machine, typed: &How) -> Phrase {
    let found = Found {
        lack: peek(m),
        placed: install::placed(m, &D2CODING),
        korean: korean(m),
        last: install::last(m),
    };
    Phrase::with(|lang| found.told(m, typed, lang))
}

/// What [`report`] tells of.
struct Found {
    lack: Result<Lack, Why>,
    /// D2Coding lies in the folder.
    placed: bool,
    korean: Option<Korean>,
    last: Option<Phrase>,
}

/// How Korean letters stand in this terminal, once they are there at all.
enum Korean {
    /// As they should; whether by what Theseus set.
    Fine {
        set: bool,
    },
    /// Too far apart, and Theseus can mend it.
    Mends(Phrase),
    /// Too far apart, and why Theseus cannot.
    ByHand(Phrase, Why, Hand),
    Unknown(Why, Hand),
}

/// What a person does about it in their terminal, if it is known, and whether D2Coding is there.
struct Hand {
    terminal: Option<&'static Terminal>,
    has_font: bool,
}

fn korean(m: &Machine) -> Option<Korean> {
    // the letters have to be there first
    if !matches!(m.place(), Place::Here | Place::Mac) || peek(m).is_ok_and(|lack| lack.korean) {
        return None;
    }
    let hand = || Hand {
        terminal: m.terminal(),
        has_font: m
            .ask("fc-list", &[D2CODING.name, "family"])
            .is_some_and(|said| !said.trim().is_empty()),
    };
    Some(match loose(m) {
        Ok(None) => Korean::Fine {
            set: mend::is_set(m),
        },
        Ok(Some(found)) => {
            let told = found.told();
            match mend::plan(m, found) {
                Ok(_) => Korean::Mends(told),
                Err(why) => Korean::ByHand(told, why, hand()),
            }
        }
        Err(why) => Korean::Unknown(why, hand()),
    })
}

impl Korean {
    fn told(&self, typed: &How, lang: Lang) -> Vec<String> {
        let t = &lang.fonts;
        match self {
            Korean::Fine { set: true } => vec![t.korean_fine_back(&typed.undo)],
            Korean::Fine { set: false } => vec![t.korean_fine.into()],
            Korean::Mends(told) => vec![told.is(lang).into(), t.can_mend(&typed.set)],
            Korean::ByHand(told, why, hand) => {
                let mut out = vec![told.is(lang).to_owned(), t.cannot_set(&why.text.is(lang))];
                out.extend(hand.told(lang));
                out
            }
            Korean::Unknown(why, hand) => {
                let mut out = vec![t.korean_untold(&why.text.is(lang))];
                let how = hand.told(lang);
                if !how.is_empty() {
                    out.push(t.see_gap.into());
                }
                out.extend(how);
                out
            }
        }
    }
}

impl Hand {
    fn told(&self, lang: Lang) -> Vec<String> {
        let Some(terminal) = self.terminal else {
            return Vec::new();
        };
        let name = &terminal.name;
        let how = terminal.korean.unwrap_or(terminal.choose);
        vec![
            match self.has_font {
                true => lang.fonts.by_hand(name),
                false => lang.fonts.by_hand_at(name, &D2CODING.page),
            },
            format!("  {how}"),
        ]
    }
}

impl Found {
    fn told(&self, m: &Machine, typed: &How, lang: Lang) -> String {
        let t = &lang.fonts;
        let how = &typed.install;
        let mut out: Vec<String> = Vec::new();
        match &self.lack {
            Ok(lack) if lack.nothing() => {
                out.push(t.every_one.into());
                if let (Some(terminal), true) = (m.terminal(), self.placed) {
                    out.push(t.still_wrong(&terminal.name));
                    out.push(format!("  {}", terminal.choose));
                }
            }
            Ok(lack) => {
                let terminal = m.terminal();
                let row = |missing: bool, draws: bool| match terminal.filter(|_| draws) {
                    _ if missing => t.missing.to_owned(),
                    Some(terminal) => t.draws_itself(&terminal.name),
                    None => t.here.to_owned(),
                };
                let signs = match lack.signs.chars().count() {
                    0 => t.here.to_owned(),
                    n => t.some_missing(n, &spaced(&lack.signs)),
                };
                out.push(t.head.into());
                out.push(t.row_korean(&row(lack.korean, false)));
                out.push(t.row_signs(&signs));
                let lines = terminal.is_some_and(|t| t.lines);
                out.push(t.row_lines(&row(lack.lines, lines)));
                let dots = terminal.is_some_and(|t| t.dots);
                out.push(t.row_dots(&row(lack.dots, dots)));
                let fonts = named(&lack.fonts(), true, lang);
                out.push(match m.folder() {
                    Some(dir) => t.adds_to(how, &fonts, &m.shown(&dir)),
                    None => t.adds(how, &fonts),
                });
            }
            Err(why) => {
                let place = m.place();
                out.push(t.untold(&why.text.is(lang)));
                if place == Place::Mac {
                    out.push(t.macs_have(how));
                } else if matches!(place, Place::Ssh | Place::Wsl | Place::Container) {
                    out.push(t.install_there.into());
                    for f in [&D2CODING, &CASCADIA] {
                        out.push(format!("  {:<14} {}", f.name, f.page));
                    }
                    if place != Place::Wsl {
                        out.push(t.with_theseus.into());
                    }
                } else if why.again {
                    out.push(t.once_it_is(how));
                }
                if let Some(terminal) = m.terminal().filter(|_| place != Place::Sudo) {
                    out.push(t.then_set(&terminal.name));
                    out.push(format!("  {}", terminal.choose));
                }
            }
        }
        if let Some(korean) = &self.korean {
            out.extend(korean.told(typed, lang));
        }
        out.extend(self.last.iter().map(|last| last.is(lang).to_owned()));
        out.join("\n")
    }
}

fn spaced(signs: &str) -> String {
    let all: Vec<String> = signs.chars().map(String::from).collect();
    all.join(" ")
}

/// `D2Coding (4.1 MB) and Cascadia Mono (0.7 MB)`.
pub(super) fn named(fonts: &[&Font], sizes: bool, lang: Lang) -> String {
    let all: Vec<String> = fonts
        .iter()
        .map(|f| match sizes {
            true => format!("{} ({:.1} MB)", f.name, f.file.bytes as f64 / 1e6),
            false => f.name.to_owned(),
        })
        .collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    listed(&all, lang)
}

pub(super) fn listed(all: &[&str], lang: Lang) -> String {
    match all {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [most @ .., last] => lang.fonts.and(&most.join(", "), last),
    }
}
