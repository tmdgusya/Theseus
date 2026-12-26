//! Which fonts a terminal is set to, read from its settings the way it reads them itself.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use theseus_lang::Phrase;

use super::machine::{Machine, Terminal};

/// The terminals whose settings Theseus reads, each tried with the real program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Foot,
    Kitty,
    Alacritty,
    Ghostty,
}

impl Kind {
    pub(super) fn of(t: &Terminal) -> Option<Kind> {
        match t.name {
            "foot" => Some(Kind::Foot),
            "kitty" => Some(Kind::Kitty),
            "Alacritty" => Some(Kind::Alacritty),
            "Ghostty" => Some(Kind::Ghostty),
            _ => None,
        }
    }

    /// The name of its program, by which fontconfig knows it.
    pub(super) fn program(self) -> &'static str {
        match self {
            Kind::Foot => "foot",
            Kind::Kitty => "kitty",
            Kind::Alacritty => "alacritty",
            Kind::Ghostty => "ghostty",
        }
    }
}

/// The fonts in a terminal's settings.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Choice {
    /// What Latin letters are drawn in. `None`: none is set, and the terminal brings its own.
    pub(super) main: Option<String>,
    /// What else is named, in order: where it looks for letters the first one lacks. With each,
    /// how large it is set beside the first.
    pub(super) more: Vec<(String, f64)>,
    /// Ghostty: the file a line can go into so that it is read after those that name fonts.
    pub(super) last: Option<PathBuf>,
}

/// A line of settings: the section it stands in, its name and value.
type Entry = (String, String, String);

struct Reader<'a> {
    m: &'a Machine,
    kind: Kind,
    /// Files already read, for settings that include themselves.
    seen: BTreeSet<PathBuf>,
}

/// What `kind` is set to here. The error says what keeps Theseus from telling.
pub(super) fn choice(m: &Machine, kind: Kind) -> Result<Choice, Phrase> {
    let files = places(m, kind);
    let there = |files: &[PathBuf]| files.iter().filter(|f| f.is_file()).cloned().collect();
    let mut files: Vec<PathBuf> = there(&files);
    if matches!(kind, Kind::Foot | Kind::Alacritty) {
        // the first that is there is the only one
        files.truncate(1);
    }
    if kind == Kind::Alacritty {
        let family = match files.first() {
            Some(file) => alacritty(m, file, 0)?,
            None => None,
        };
        return Ok(Choice {
            main: Some(family.unwrap_or_else(|| "monospace".into())),
            ..Choice::default()
        });
    }
    let mut reader = Reader {
        m,
        kind,
        seen: BTreeSet::new(),
    };
    let (mut entries, mut included) = (Vec::new(), Vec::new());
    for file in &files {
        reader.read(file, &mut entries, &mut included)?;
    }
    if kind == Kind::Ghostty {
        // it reads what is included after everything else
        let named = |e: &Vec<Entry>| e.iter().any(|(_, k, _)| k == "font-family");
        let mut later = Vec::new();
        while !included.is_empty() {
            for file in std::mem::take(&mut included) {
                reader.read(&file, &mut later, &mut included)?;
            }
        }
        let last = files.last().filter(|_| !named(&later)).cloned();
        entries.extend(later);
        return Ok(ghostty(&entries, last));
    }
    Ok(match kind {
        Kind::Foot => foot(&entries),
        _ => kitty(&entries)?,
    })
}

/// Where its settings can be, in the order it looks.
pub(super) fn places(m: &Machine, kind: Kind) -> Vec<PathBuf> {
    let own = m.config();
    let own = |rel: &str| own.as_ref().map(|dir| dir.join(rel));
    let etc = |rel: &str| m.root.join("etc").join(rel);
    let shared = m
        .var("XDG_CONFIG_DIRS")
        .map_or_else(|| etc("xdg").into_os_string(), Clone::clone);
    let shared: Vec<PathBuf> = std::env::split_paths(&shared).collect();
    let anywhere = |rel: &str| shared.iter().map(|d| d.join(rel)).collect::<Vec<_>>();
    let home = |rel: &str| m.path("HOME").map(|home| home.join(rel));
    let list = |first: Vec<Option<PathBuf>>, then: Vec<PathBuf>| {
        first.into_iter().flatten().chain(then).collect()
    };
    match kind {
        Kind::Foot => list(vec![own("foot/foot.ini")], anywhere("foot/foot.ini")),
        Kind::Kitty => {
            let named = m.path("KITTY_CONFIG_DIRECTORY");
            let named = named.map(|dir| dir.join("kitty.conf"));
            let mine = named.or_else(|| own("kitty/kitty.conf"));
            // what holds for everybody is read first
            list(vec![Some(etc("xdg/kitty/kitty.conf")), mine], vec![])
        }
        Kind::Alacritty => list(
            vec![
                own("alacritty/alacritty.toml"),
                own("alacritty.toml"),
                home(".config/alacritty/alacritty.toml"),
                home(".alacritty.toml"),
                Some(etc("alacritty/alacritty.toml")),
            ],
            vec![],
        ),
        Kind::Ghostty => list(
            vec![own("ghostty/config"), own("ghostty/config.ghostty")],
            vec![],
        ),
    }
}

fn text(file: &Path) -> Result<String, Phrase> {
    std::fs::read_to_string(file).map_err(|_| Phrase::of(|l| l.fonts.cannot_read(&file.display())))
}

/// `value` without the quotes around it.
fn bare(value: &str) -> &str {
    let inside = value.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
    inside.unwrap_or(value)
}

impl Reader<'_> {
    /// The path an include names, seen from the file it stands in.
    fn path(&self, from: &Path, value: &str) -> Result<PathBuf, Phrase> {
        if value.contains('$') {
            return Err(Phrase::of(|l| l.fonts.includes(&from.display(), &value)));
        }
        Ok(within(self.m, from, value))
    }

    fn read(
        &mut self,
        file: &Path,
        out: &mut Vec<Entry>,
        included: &mut Vec<PathBuf>,
    ) -> Result<(), Phrase> {
        let real = file.canonicalize().unwrap_or_else(|_| file.to_owned());
        if !file.is_file() || !self.seen.insert(real) {
            return Ok(());
        }
        let mut section = String::new();
        for line in text(file)?.lines().map(str::trim) {
            if line.is_empty() || line.starts_with(['#', ';']) {
                continue;
            }
            if self.kind == Kind::Foot
                && let Some(name) = line.strip_prefix('[')
            {
                section = name.trim_end_matches(']').trim().to_owned();
                continue;
            }
            let split = match self.kind {
                Kind::Kitty => line.split_once(char::is_whitespace),
                _ => line.split_once('='),
            };
            let Some((key, value)) = split.map(|(k, v)| (k.trim(), v.trim())) else {
                continue;
            };
            match (self.kind, key) {
                (Kind::Ghostty, "config-file") => {
                    let value = bare(value);
                    // `?`: it need not be there
                    let value = bare(value.strip_prefix('?').unwrap_or(value));
                    included.push(self.path(file, value)?);
                }
                (Kind::Foot | Kind::Kitty, "include") => {
                    let path = self.path(file, value)?;
                    self.read(&path, out, included)?;
                }
                (Kind::Kitty, "globinclude" | "envinclude" | "geninclude") => {
                    return Err(Phrase::of(|l| l.fonts.uses(&self.m.shown(file), &key)));
                }
                _ => out.push((section.clone(), key.to_owned(), value.to_owned())),
            }
        }
        Ok(())
    }
}

fn within(m: &Machine, from: &Path, value: &str) -> PathBuf {
    match (value.strip_prefix("~/"), m.path("HOME")) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => from.parent().unwrap_or(from).join(value),
    }
}

fn foot(entries: &[Entry]) -> Choice {
    let main = |section: &str| matches!(section, "" | "main");
    let set = entries
        .iter()
        .rfind(|(section, key, _)| main(section) && key == "font");
    let mut fonts = set.map_or("monospace", |(_, _, v)| v).split(',').map(|f| {
        let mut parts = f.split(':').map(str::trim);
        let name = parts.next().unwrap_or("").to_owned();
        let size = parts.find_map(|p| p.strip_prefix("size=")?.parse().ok());
        // what foot takes when none is set
        (name, size.unwrap_or(8.0f64))
    });
    let (main, size) = fonts.next().unwrap_or_default();
    Choice {
        main: Some(main).filter(|n| !n.is_empty()),
        more: fonts
            .filter(|(n, _)| !n.is_empty())
            .map(|(n, its)| (n, its / size))
            .collect(),
        last: None,
    }
}

fn kitty(entries: &[Entry]) -> Result<Choice, Phrase> {
    let set = entries.iter().rfind(|(_, key, _)| key == "font_family");
    let set = set.map_or("monospace", |(_, _, v)| v);
    let main = match set {
        "auto" => "monospace",
        v if v.contains('=') => v
            .split_once("family=")
            .filter(|(before, _)| before.is_empty() || before.ends_with(' '))
            .and_then(|(_, rest)| match rest.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next(),
                None => rest.split_whitespace().next(),
            })
            .ok_or_else(|| Phrase::of(|l| l.fonts.font_set_as(&v)))?,
        v => bare(v),
    };
    let more = entries.iter().filter(|(_, key, _)| key == "symbol_map");
    let more = more.filter_map(|(_, _, v)| {
        let (ranges, font) = v.split_once(char::is_whitespace)?;
        korean(ranges).then(|| (font.trim().to_owned(), 1.0))
    });
    Ok(Choice {
        main: Some(main.to_owned()),
        more: more.collect(),
        last: None,
    })
}

fn ghostty(entries: &[Entry], last: Option<PathBuf>) -> Choice {
    let (mut names, mut mapped) = (Vec::new(), Vec::new());
    for (_, key, value) in entries {
        match (key.as_str(), bare(value)) {
            // nothing: forget those before
            ("font-family", "") => names.clear(),
            ("font-family", name) => names.push(name.to_owned()),
            ("font-codepoint-map", map) => mapped.extend(
                map.split_once('=')
                    .filter(|(ranges, _)| korean(ranges))
                    .map(|(_, font)| font.trim().to_owned()),
            ),
            _ => {}
        }
    }
    let mut names = names.into_iter();
    Choice {
        main: names.next(),
        more: mapped.into_iter().chain(names).map(|n| (n, 1.0)).collect(),
        last,
    }
}

/// `U+AC00-U+D7A3,U+3131` takes in 한.
fn korean(ranges: &str) -> bool {
    let code = |s: &str| u32::from_str_radix(s.trim().trim_start_matches("U+"), 16).ok();
    ranges.split(',').any(|r| {
        let (first, last) = r.split_once('-').unwrap_or((r, r));
        let ends = code(first).zip(code(last));
        ends.is_some_and(|(first, last)| (first..=last).contains(&u32::from('한')))
    })
}

fn alacritty(m: &Machine, file: &Path, depth: usize) -> Result<Option<String>, Phrase> {
    if !file.is_file() || depth > 5 {
        return Ok(None);
    }
    let set: toml::Table = text(file)?
        .parse()
        .map_err(|_| Phrase::of(|l| l.fonts.cannot_read(&m.shown(file))))?;
    let at = |path: &[&str]| {
        let mut names = path.iter();
        let first = set.get(*names.next()?)?;
        names.try_fold(first, |value, name| value.get(name))
    };
    if let Some(family) = at(&["font", "normal", "family"]).and_then(toml::Value::as_str) {
        return Ok(Some(family.to_owned()));
    }
    let imports = at(&["general", "import"]).or_else(|| at(&["import"]));
    let imports = imports.and_then(toml::Value::as_array);
    // a later one has the last word
    for import in imports.into_iter().flatten().rev() {
        let Some(import) = import.as_str() else {
            continue;
        };
        if let Some(family) = alacritty(m, &within(m, file, import), depth + 1)? {
            return Ok(Some(family));
        }
    }
    Ok(None)
}
