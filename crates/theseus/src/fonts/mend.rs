//! Setting Korean right: a font as wide as two columns of the terminal's own, made from
//! D2Coding, and the one change that has the terminal use it. Nothing here runs before the
//! person has seen that change and picked it, and [`undo`] takes all of it back.
//!
//! foot, Alacritty and kitty ask fontconfig for the letters their own font lacks, so for them it
//! is a file of Theseus's own among the person's fontconfig settings, which only that program
//! heeds. Ghostty shrinks a font it finds that way, and takes one named in its settings as it
//! is, so there it is a line between two marks.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::config::{Kind, places};
use super::fetch::{fetch, sha256};
use super::install::{add, notes, unwritten, write};
use super::look::Why;
use super::machine::Machine;
use super::sfnt::{Fit, made_over};
use super::spacing::{Loose, loose, measured};
use super::{D2CODING, D2CODING_BOLD, File};

const BEGIN: &str = "# >>> Theseus: Korean letters (`theseus fonts undo` takes these lines out)";
const END: &str = "# <<< Theseus";
/// What the names of the fonts and files made here begin with.
const FONTS: &str = "TheseusKorean-";
/// Late among the person's settings, so that what they put behind their font stays behind this.
const RULES: &str = "99-theseus-korean-";
/// What is noted when [`undo`] took something back.
pub const TOOK_BACK: &str = "took Korean back";

/// The change to the person's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Change {
    /// A file of its own.
    File(PathBuf, String),
    /// Lines at the end of the person's file, by the path they know it under.
    Lines(PathBuf, String),
}

/// What would be done, for the person to see before they pick it.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub loose: Loose,
    change: Change,
}

/// What there is to do about Korean letters here. The error says why Theseus cannot do it, and
/// what the person can.
pub fn plan(m: &Machine, loose: Loose) -> Result<Plan, Why> {
    let family = loose.family();
    if loose.own {
        return Err(Why::again(format!(
            "{} is set to take Korean from {}; take that out of its settings, and I can set a font that fits",
            loose.terminal, loose.korean
        )));
    }
    if [&family, &loose.main, &loose.set]
        .iter()
        .any(|n| n.contains(['"', '\n', '<', '&']))
    {
        return Err(Why::never(format!("I cannot write down {}", loose.main)));
    }
    let change = match loose.kind {
        Kind::Ghostty => {
            let file = loose.choice.last.clone().ok_or_else(|| {
                Why::again("Ghostty's fonts are named in a file that its settings include, and a line of mine would come before them")
            })?;
            Change::Lines(file, format!("font-family = \"{family}\"\n"))
        }
        kind => {
            let dir = m
                .config()
                .ok_or_else(|| Why::again("there is no home folder"))?;
            let program = kind.program();
            // what the terminal asks for when a letter is missing, and the font that is: right
            // behind that one, it comes before what the person's own rules put there
            let asked = match kind {
                Kind::Kitty => "monospace",
                _ => loose.set.as_str(),
            };
            let mut after = vec![asked];
            if !asked.eq_ignore_ascii_case(&loose.main) {
                after.push(&loose.main);
            }
            let file = format!("fontconfig/conf.d/{RULES}{program}.conf");
            Change::File(dir.join(file), rule(program, &after, &family))
        }
    };
    Ok(Plan { loose, change })
}

fn rule(program: &str, after: &[&str], family: &str) -> String {
    let each = after.iter().map(|name| {
        format!(
            r#"<match target="pattern">
  <test name="prgname"><string>{program}</string></test>
  <test name="family"><string>{name}</string></test>
  <edit name="family" mode="append" binding="strong">
    <string>{family}</string>
  </edit>
</match>
"#
        )
    });
    format!(
        r#"<?xml version="1.0"?>
<!-- Made by Theseus. `theseus fonts undo` takes it away. -->
<fontconfig>
{}</fontconfig>
"#,
        each.collect::<String>()
    )
}

impl Plan {
    /// The exact change, in words and in full.
    pub fn told(&self, m: &Machine, undo: &str) -> String {
        let Loose { terminal, main, .. } = &self.loose;
        let mut out = format!(
            "1. Make the font “{}”: D2Coding, with letters as wide as two columns. It goes into your own font folder; 8.5 MB are fetched for it.\n",
            self.loose.family()
        );
        let (first, text) = match &self.change {
            Change::File(file, text) => (
                format!(
                    "2. Add the file {}. Only {terminal} heeds it, and your settings of {terminal} stay as they are:\n",
                    m.shown(file)
                ),
                text.clone(),
            ),
            Change::Lines(file, lines) => {
                let real = file.canonicalize().unwrap_or_else(|_| file.clone());
                let through = match real == *file {
                    true => String::new(),
                    false => format!(" (that is {})", m.shown(&real)),
                };
                (
                    format!(
                        "2. Add this to the end of {}{through}, and keep a copy of the file as it is now:\n",
                        m.shown(file)
                    ),
                    block(lines),
                )
            }
        };
        out += &first;
        for line in text.lines() {
            out += &format!("     {line}\n");
        }
        out += &format!(
            "Latin letters stay in {main}. Korean ones get a little bigger. {undo} takes it all back."
        );
        out
    }
}

/// The files the font is made from.
pub(crate) struct Source {
    pub(super) regular: File,
    pub(super) bold: File,
    pub(super) licence: File,
}

/// Does what [`plan`] says; `by` says who asked, for the record. Ok: how it went, in a line.
/// Either all of it is done or none.
pub fn set(m: &Machine, by: &str) -> Result<String, Why> {
    let source = Source {
        regular: D2CODING.file,
        bold: D2CODING_BOLD,
        licence: D2CODING.licence,
    };
    set_from(m, by, &source)
}

pub(crate) fn set_from(m: &Machine, by: &str, source: &Source) -> Result<String, Why> {
    let Some(found) = loose(m)? else {
        return Ok("Korean letters stand as they should here.".into());
    };
    let plan = plan(m, found)?;
    let (terminal, family) = (plan.loose.terminal, plan.loose.family());
    let folder = m
        .folder()
        .ok_or_else(|| Why::again("there is no home folder"))?;
    let fit = Fit::into(plan.loose.cell);
    // what was installed before need not be fetched again
    let at_hand = |f: &File| {
        let bytes = fs::read(folder.join(f.name)).ok()?;
        (sha256(&bytes) == f.sha256).then_some(bytes)
    };
    let one = |f: &File| match at_hand(f) {
        Some(bytes) => Ok(bytes),
        None => Ok(fetch(&[f])?.remove(0)),
    };
    let word: String = (plan.loose.main.chars())
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let licence = one(&source.licence)?;
    let mut files = vec![(source.licence.name.to_owned(), licence)];
    for (style, file) in [("Regular", &source.regular), ("Bold", &source.bold)] {
        let made = made_over(&one(file)?, &fit, &family)
            .ok_or_else(|| Why::never("D2Coding could not be made over"))?;
        files.push((format!("{FONTS}{word}-{style}.ttf"), made));
    }
    let named: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    write(m, &folder, &named)?;
    let fonts: Vec<PathBuf> = files[1..].iter().map(|(n, _)| folder.join(n)).collect();
    seen_anew(m, &folder);
    let done = change(m, &plan.change).and_then(|kept| match measured(m)? {
        None => Ok(kept),
        Some(_) => {
            unchange(m, &plan.change);
            Err(Why::again(format!(
                "{terminal} would not take Korean from it, so I took it back"
            )))
        }
    });
    let kept = done.inspect_err(|_| {
        for font in &fonts {
            let _ = fs::remove_file(font);
        }
        seen_anew(m, &folder);
    })?;
    let (Change::File(changed, _) | Change::Lines(changed, _)) = &plan.change;
    let more = json!({
        "terminal": terminal, "font": family, "changed": changed, "copy": kept, "made": fonts,
        "from": [source.regular.url, source.bold.url],
        "sha256": [source.regular.sha256, source.bold.sha256],
    });
    let unnoted = match add(m, by, "set Korean", more) {
        Ok(()) => "",
        Err(_) => " I could not note down that I did it.",
    };
    Ok(format!(
        "Korean is set for {terminal}. Quit {terminal} and start it again to see it.{unnoted}"
    ))
}

/// Takes back all that [`set`] did here, in every terminal. Ok: how it went, in a line.
pub fn undo(m: &Machine, by: &str) -> Result<String, Why> {
    let mut gone = Vec::new();
    let mut files = places(m, Kind::Ghostty);
    // where the settings were when they were changed
    let noted = notes(m);
    let noted = noted.iter().filter_map(|n| n["changed"].as_str());
    files.extend(noted.map(PathBuf::from));
    files.sort();
    files.dedup();
    for file in files {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let rule = file.file_name().and_then(|n| n.to_str());
        if rule.is_some_and(|n| n.starts_with(RULES)) {
            fs::remove_file(&file).map_err(|e| unwritten(m, &file, &e))?;
            gone.push(file);
        } else if let Some(rest) = without(m, &file, &text)? {
            replace(&file, &rest).map_err(|e| unwritten(m, &file, &e))?;
            gone.push(file);
        }
    }
    let rules = m.config().map(|dir| dir.join("fontconfig/conf.d"));
    for (dir, begins) in [(rules, RULES), (m.folder(), FONTS)] {
        let Some(dir) = dir else { continue };
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let ours = |n: &str| n.starts_with(begins);
            if entry.file_name().to_str().is_some_and(ours) {
                let file = entry.path();
                fs::remove_file(&file).map_err(|e| unwritten(m, &file, &e))?;
                gone.push(file);
            }
        }
    }
    if gone.is_empty() {
        return Ok("There is nothing to take back: Korean is as your terminal has it.".into());
    }
    if let Some(folder) = m.folder() {
        // the licence belongs to the fonts it came with
        if !folder.join(D2CODING.file.name).exists() {
            let _ = fs::remove_file(folder.join(D2CODING.licence.name));
        }
        seen_anew(m, &folder);
    }
    let unnoted = match add(m, by, TOOK_BACK, json!({ "removed": gone })) {
        Ok(()) => "",
        Err(_) => " I could not note down that I did it.",
    };
    Ok(format!(
        "Korean is as it was before. Quit your terminal and start it again to see it.{unnoted}"
    ))
}

/// What Theseus set here is still in force for some terminal.
pub fn is_set(m: &Machine) -> bool {
    let folder = m.folder().and_then(|dir| fs::read_dir(dir).ok());
    (folder.into_iter().flatten().flatten())
        .any(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(FONTS)))
}

fn seen_anew(m: &Machine, folder: &Path) {
    if let Some(folder) = folder.to_str() {
        m.ask("fc-cache", &[folder]);
    }
}

fn block(lines: &str) -> String {
    format!("{BEGIN}\n{lines}{END}\n")
}

/// Makes the change. Ok: where the copy of a changed file is.
fn change(m: &Machine, change: &Change) -> Result<Option<PathBuf>, Why> {
    match change {
        Change::File(file, text) => {
            let (dir, name) = (file.parent(), file.file_name().and_then(|n| n.to_str()));
            let (dir, name) = dir
                .zip(name)
                .ok_or_else(|| Why::never("there is no place for it"))?;
            write(m, dir, &[(name, text.as_bytes())])?;
            Ok(None)
        }
        Change::Lines(file, lines) => {
            let failed = |e: std::io::Error| unwritten(m, file, &e);
            let now = fs::read_to_string(file).map_err(failed)?;
            let copy = copy_of(m, file)?;
            let mut text = without(m, file, &now)?.unwrap_or(now);
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text += &block(lines);
            replace(file, &text).map_err(failed)?;
            Ok(Some(copy))
        }
    }
}

fn unchange(m: &Machine, change: &Change) {
    match change {
        Change::File(file, _) => {
            let _ = fs::remove_file(file);
        }
        Change::Lines(file, _) => {
            if let Ok(text) = fs::read_to_string(file)
                && let Ok(Some(rest)) = without(m, file, &text)
            {
                let _ = replace(file, &rest);
            }
        }
    }
}

/// Keeps `file` as it is now, in Theseus's own folder.
fn copy_of(m: &Machine, file: &Path) -> Result<PathBuf, Why> {
    let dir = m.record().and_then(|r| Some(r.parent()?.join("copies")));
    let dir = dir.ok_or_else(|| Why::again("there is no home folder"))?;
    let bytes = fs::read(file).map_err(|e| unwritten(m, file, &e))?;
    let at = chrono::Utc::now().format("%Y%m%dT%H%M%S%3fZ");
    let name = format!("ghostty-config-{at}");
    write(m, &dir, &[(&name, &bytes)])?;
    Ok(dir.join(name))
}

/// `text` without Theseus's lines; `None` when it has none. The rest stays to the letter.
fn without(m: &Machine, file: &Path, text: &str) -> Result<Option<String>, Why> {
    let Some(from) = text.find(BEGIN) else {
        return Ok(None);
    };
    let end = text[from..].find(END).ok_or_else(|| {
        Why::again(format!(
            "the last of my lines is missing in {}; take them out by hand",
            m.shown(file)
        ))
    })?;
    let after = &text[from + end + END.len()..];
    let after = after.strip_prefix('\r').unwrap_or(after);
    let after = after.strip_prefix('\n').unwrap_or(after);
    Ok(Some(format!("{}{after}", &text[..from])))
}

/// Puts `text` in the place of what `file` holds, whole or not at all. A link stays a link: what
/// it points to is changed.
fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    let file = file.canonicalize()?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let part = file.with_file_name(format!(".{name}.{}", std::process::id()));
    let all = || {
        fs::write(&part, text)?;
        fs::set_permissions(&part, fs::metadata(&file)?.permissions())?;
        fs::File::open(&part)?.sync_all()?;
        fs::rename(&part, &file)
    };
    all().inspect_err(|_| {
        let _ = fs::remove_file(&part);
    })
}
