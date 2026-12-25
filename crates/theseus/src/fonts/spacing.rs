//! Whether Korean letters stand too far apart in the terminal in use.
//!
//! A terminal gives a Korean letter two columns, whatever font it takes it from. The columns are
//! as wide as the letters of the terminal's own font: 0.6 of the letter size in most, 0.55 in
//! Dank Mono. That makes 1.2 or 1.1 for two, and a Korean letter is made to stand in 1.0 or
//! less, so what is left over shows as a gap beside each. Another font to fall back on changes
//! nothing about it, unless its letters are wider.

use super::config::{Choice, Kind, choice};
use super::look::{Aside, Letters, Why, elsewhere};
use super::machine::{Machine, Place};
use super::sfnt::{Cell, Sfnt};

/// A Korean letter that leaves so much of its two columns empty stands apart from the next.
const CLOSE: f64 = 0.95;

/// Korean letters stand too far apart, and in what.
#[derive(Debug, Clone, PartialEq)]
pub struct Loose {
    pub(super) kind: Kind,
    pub(super) terminal: &'static str,
    /// The terminal's font as its settings call it, and the font that is.
    pub(super) set: String,
    pub(super) main: String,
    pub(super) cell: Cell,
    /// What Korean is drawn in now, and how wide a letter of it is.
    pub(super) korean: String,
    pub(super) drawn: f64,
    /// The person chose that font themselves, in the terminal's settings.
    pub(super) own: bool,
    pub(super) choice: Choice,
}

/// A font as fontconfig finds it.
struct Found {
    families: Vec<String>,
    file: String,
    index: usize,
}

impl Found {
    fn read(line: &str) -> Option<Found> {
        let mut fields = line.split('\t');
        let families = fields.next()?.split(',').map(str::to_owned).collect();
        let file = fields.next()?.to_owned();
        // above the first 16 bits it says which shape of a variable font
        let index: usize = fields.next()?.trim().parse().ok()?;
        Some(Found {
            families,
            file,
            index: index & 0xffff,
        })
    }

    fn measure<T>(&self, how: impl Fn(&Sfnt) -> Option<T>) -> Option<T> {
        let bytes = std::fs::read(&self.file).ok()?;
        how(&Sfnt::open(&bytes, self.index)?)
    }
}

const FOUND: &str = "%{family}\t%{file}\t%{index}\t%{charset}\n";

/// `family` as a pattern of fontconfig, which has its own use for some signs.
fn pattern(family: &str) -> String {
    let escaped = family.chars().flat_map(|c| {
        let special = matches!(c, '-' | ':' | ',' | '\\' | '=');
        special.then_some('\\').into_iter().chain([c])
    });
    escaped.collect()
}

fn best(m: &Machine, pattern: &str) -> Option<Found> {
    Found::read(m.ask("fc-match", &["-f", FOUND, pattern])?.lines().next()?)
}

/// The font `kind` takes a Korean letter from when its settings name none for it.
fn fallback(m: &Machine, kind: Kind, set: &str) -> Option<Found> {
    let program = kind.program();
    match kind {
        // these go through all fonts in the order fontconfig puts them for the terminal's own
        Kind::Foot | Kind::Alacritty => {
            let asked = format!("{}:prgname={program}", pattern(set));
            let sorted = m.ask("fc-match", &["-s", "-f", FOUND, &asked])?;
            let has = |line: &&str| {
                let charset = line.rsplit('\t').next().unwrap_or("");
                Letters::read(charset).has('한')
            };
            Found::read(sorted.lines().find(has)?)
        }
        // these ask for the best one that has the letter
        Kind::Kitty => best(m, &format!("monospace:charset=d55c:prgname={program}")),
        Kind::Ghostty => best(m, &format!("{}:charset=d55c", pattern(set))),
    }
}

/// `None`: they stand as they should. The error says why that cannot be told. It looks without
/// leaving anything behind.
pub fn loose(m: &Machine) -> Result<Option<Loose>, Why> {
    let aside = Aside::new(m).map_err(|e| Why::again(e.to_string()))?;
    measured(&aside.machine(m))
}

/// [`loose`] through the fontconfig in force.
pub(super) fn measured(m: &Machine) -> Result<Option<Loose>, Why> {
    let place = m.place();
    if let Some(why) = elsewhere(place) {
        return Err(why);
    }
    if place == Place::Mac {
        return Err(Why::never("macOS does not say which fonts it takes"));
    }
    let terminal = m
        .terminal()
        .ok_or_else(|| Why::never("this terminal does not say which one it is"))?;
    let kind = Kind::of(terminal)
        .ok_or_else(|| Why::never(format!("I cannot read the settings of {}", terminal.name)))?;
    let choice = choice(m, kind).map_err(Why::again)?;
    let set = choice.main.clone().ok_or_else(|| {
        Why::again(format!(
            "{} draws in the font it brings along; name one in its settings first",
            terminal.name
        ))
    })?;
    let gone = || Why::again("fontconfig, which programs here find fonts with, is not installed");
    let found = best(m, &pattern(&set)).ok_or_else(gone)?;
    let named = found.families.iter().any(|f| f.eq_ignore_ascii_case(&set));
    if kind == Kind::Ghostty && !named {
        return Err(Why::again(format!("there is no font here called {set}")));
    }
    let main = match named {
        true => set.clone(),
        false => found.families[0].clone(),
    };
    let cell = found
        .measure(|font| font.cell())
        .ok_or_else(|| Why::never(format!("I cannot tell how wide the letters of {main} are")))?;
    let wide = |f: &Found| f.measure(|font| font.advance('한'));
    let own = choice.more.iter().find_map(|(name, size)| {
        let found = best(m, &pattern(name))?;
        let it = found.families.iter().any(|f| f.eq_ignore_ascii_case(name));
        let drawn = wide(&found).filter(|_| it)?;
        Some((found, drawn * size))
    });
    let is_own = own.is_some();
    let korean = own.or_else(|| {
        let found = fallback(m, kind, &set)?;
        let drawn = wide(&found)?;
        Some((found, drawn))
    });
    let (korean, drawn) = korean.ok_or_else(|| Why::again("no font here has Korean letters"))?;
    let cells = 2.0 * cell.width;
    let close = cells <= 1.0 / CLOSE || drawn >= CLOSE * cells;
    Ok((!close).then(|| Loose {
        kind,
        terminal: terminal.name,
        set,
        main,
        cell,
        korean: korean.families[0].clone(),
        drawn,
        own: is_own,
        choice,
    }))
}

impl Loose {
    /// The font that is made for it. fontconfig takes a name with `mono`, `sans` or `serif` in
    /// it for another word for monospace and the like, and a person's settings may well put a
    /// font of theirs before those, so the name goes without.
    pub(super) fn family(&self) -> String {
        let mut name = self.main.clone();
        for guessed in ["mono", "sans", "serif"] {
            while let Some(at) = name.to_ascii_lowercase().find(guessed) {
                name.replace_range(at..at + guessed.len(), " ");
            }
        }
        let words: Vec<&str> = name.split_whitespace().collect();
        match words.is_empty() {
            true => "Theseus Korean".into(),
            false => format!("Theseus Korean for {}", words.join(" ")),
        }
    }

    /// What is wrong, in a sentence or two.
    pub fn told(&self) -> String {
        format!(
            "Korean letters stand too far apart in {}: each gets two columns, and a letter of {} fills only {:.0}% of two columns of {}.",
            self.terminal,
            self.korean,
            100.0 * self.drawn / (2.0 * self.cell.width),
            self.main,
        )
    }
}
