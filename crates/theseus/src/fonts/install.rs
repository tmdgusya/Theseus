//! Putting the missing fonts into the person's own folder, and noting that it was done.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

use serde_json::{Value, json};

use super::fetch::{fetch, sha256};
use super::look::{Lack, Why, elsewhere, look, named};
use super::machine::{Machine, Place};
use super::{File, Font};

/// Installs those of `fonts` that have what is missing here; `by` says who asked, for the
/// record. Ok: how it went, in a line. All of them arrive or none is written, and when nothing
/// is missing nothing is touched.
pub fn install(m: &Machine, by: &str, fonts: &[&Font]) -> Result<String, Why> {
    let place = m.place();
    if let Some(why) = elsewhere(place) {
        return Err(why);
    }
    // where nothing tells what is missing, the fonts themselves do
    let wanted: Vec<&Font> = match place {
        Place::Mac => fonts.to_vec(),
        _ => {
            let lack = look(m)?;
            if lack.nothing() {
                return Ok("every character Theseus shows has one here already.".into());
            }
            let needed = lack.fonts();
            let of_it = |f: &&&Font| needed.iter().any(|n| n.name == f.name);
            fonts.iter().filter(of_it).copied().collect()
        }
    };
    let folder = m
        .folder()
        .ok_or_else(|| Why::again("there is no home folder to put them in"))?;
    let missing: Vec<&Font> = wanted
        .iter()
        .filter(|f| !present(m, &folder, f))
        .copied()
        .collect();
    // the licence is there before its font is
    let files: Vec<&File> = missing.iter().flat_map(|f| [&f.licence, &f.file]).collect();
    let bytes = fetch(&files)?;
    let named: Vec<(&str, &[u8])> = files
        .iter()
        .zip(&bytes)
        .map(|(f, bytes)| (f.name, bytes.as_slice()))
        .collect();
    write(m, &folder, &named)?;
    let mut unnoted = "";
    if !missing.is_empty() && note(m, by, "installed", &missing).is_err() {
        unnoted = " I could not note down that I did it.";
    }
    if place == Place::Mac {
        return Ok(match missing.is_empty() {
            true => "they are in your font folder already.".into(),
            false => format!("added {}.{unnoted}", added(m, &missing)),
        });
    }
    if let Some(folder) = folder.to_str() {
        // the programs that start next would do it themselves, and be slow once
        m.ask("fc-cache", &[folder]);
    }
    if look(m).as_ref().is_ok_and(Lack::nothing) {
        return Ok(format!("added {}.{unnoted}", added(m, &wanted)));
    }
    Err(Why::again(format!(
        "they are in {}, but this computer does not look for fonts there",
        m.shown(&folder)
    )))
}

fn added(m: &Machine, fonts: &[&Font]) -> String {
    let terminal = m.terminal().map_or("your terminal", |t| t.name);
    format!(
        "{}. Quit {terminal} and start it again to see them",
        named(fonts, false)
    )
}

/// `font` lies in the folder as it was published. In a Mac's folder, which holds the person's
/// other fonts too, whatever has its name is theirs and stays.
fn present(m: &Machine, folder: &Path, font: &Font) -> bool {
    let is = |f: &File| fs::read(folder.join(f.name)).is_ok_and(|b| sha256(&b) == f.sha256);
    if m.mac {
        return folder.join(font.file.name).exists();
    }
    is(&font.file) && is(&font.licence)
}

/// `font` lies in the folder.
pub(super) fn placed(m: &Machine, font: &Font) -> bool {
    m.folder()
        .is_some_and(|dir| dir.join(font.file.name).exists())
}

/// Writes them all under names that begin with a dot, which no program looks at, and only then
/// gives them their own: a font is there whole or not at all.
pub(super) fn write(m: &Machine, folder: &Path, files: &[(&str, &[u8])]) -> Result<(), Why> {
    if files.is_empty() {
        return Ok(());
    }
    let part = |name: &str| folder.join(format!(".{name}.{}", std::process::id()));
    let all = || {
        fs::create_dir_all(folder)?;
        for (name, bytes) in files {
            let mut file = fs::File::create(part(name))?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        (files.iter()).try_for_each(|(name, _)| fs::rename(part(name), folder.join(name)))
    };
    all().map_err(|e| {
        for (name, _) in files {
            let _ = fs::remove_file(part(name));
        }
        unwritten(m, folder, &e)
    })
}

/// Why nothing could be written to `place`.
pub(super) fn unwritten(m: &Machine, place: &Path, e: &std::io::Error) -> Why {
    Why::again(match e.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "the disk is full".to_owned(),
        _ => format!("{} cannot be written to", m.shown(place)),
    })
}

/// Adds a line to the record: `what` was done or said about fonts, by whom, and from where they
/// came.
pub fn note(m: &Machine, by: &str, what: &str, fonts: &[&Font]) -> Result<(), String> {
    let from: Vec<Value> = fonts
        .iter()
        .map(|f| {
            json!({
                "name": f.name, "version": f.version, "file": f.file.name,
                "from": f.file.url, "sha256": f.file.sha256,
            })
        })
        .collect();
    add(m, by, what, json!({ "folder": m.folder(), "fonts": from }))
}

/// Adds a line to the record: `what` was done, by whom, and `more` about it.
pub(super) fn add(m: &Machine, by: &str, what: &str, mut more: Value) -> Result<(), String> {
    let path = m.record().ok_or("there is no home folder")?;
    let shown = |e: std::io::Error| format!("{}: {e}", path.display());
    more["at"] = chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
        .into();
    more["by"] = by.into();
    more["did"] = what.into();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(shown)?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(shown)?;
    file.write_all(format!("{more}\n").as_bytes())
        .map_err(shown)
}

pub(super) fn notes(m: &Machine) -> Vec<Value> {
    let read = m.record().and_then(|p| fs::read_to_string(p).ok());
    let lines = read.unwrap_or_default();
    lines
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// The person said what they think of an offer, in one of these `words`: it is not made again.
pub fn settled(m: &Machine, words: &[&str]) -> bool {
    let said = |n: &Value| n["did"].as_str().is_some_and(|did| words.contains(&did));
    notes(m).iter().any(said)
}

/// When fonts were last installed, and how that was asked for.
pub(super) fn last(m: &Machine) -> Option<String> {
    let notes = notes(m);
    let done = notes.iter().rfind(|n| n["did"] == "installed")?;
    let names = done["fonts"].as_array()?.iter();
    let names: Vec<&str> = names.filter_map(|f| f["name"].as_str()).collect();
    Some(format!(
        "{} added on {} by {}; {} says from where.",
        names.join(" and "),
        done["at"].as_str()?.get(..10)?,
        done["by"].as_str()?,
        m.shown(&m.record()?),
    ))
}
