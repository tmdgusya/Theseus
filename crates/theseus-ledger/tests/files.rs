//! Whoever opens a file in this process opens it with `theseus_ledger::files`, so that no path or
//! link leads to the ledger's own files.

use std::path::{Path, PathBuf};

/// Who opens files otherwise, and why nobody can name the ledger there.
const OTHERWISE: [(&str, &str); 14] = [
    ("theseus-ledger/src/files.rs", "it is what the others use"),
    ("theseus-ledger/src/hold.rs", "its own files in .theseus/"),
    ("theseus-crew/src/talk.rs", "its own file in .theseus/"),
    ("theseus/src/keep.rs", "its own file in .theseus/"),
    ("theseus-genesis/src/ship.rs", "its own file in .theseus/"),
    ("theseus/src/ground.rs", "/proc"),
    ("theseus-tui/src/screen.rs", "/sys"),
    ("theseus-tui/src/meter.rs", "a log the developer asks for"),
    (
        "theseus/src/connect/mod.rs",
        "the user's models.toml, written anew",
    ),
    ("theseus/src/fonts/", "the user's fonts and terminals"),
    ("theseus-ai/src/auth/", "the user's keys"),
    ("theseus-shield/src/place.rs", "a folder of its own"),
    ("theseus-shield/src/run.rs", "/proc"),
    ("theseus-shield/src/trial.rs", "/proc and /etc"),
];

const OPENS: [&str; 9] = [
    "fs::read(",
    "fs::read)",
    "fs::read_to_string",
    "fs::write",
    "fs::copy",
    "File::open",
    "File::create",
    "OpenOptions::new(",
    "File::options(",
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in dir.read_dir().unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if !path.ends_with("tests") && !path.ends_with("walk") {
                sources(&path, out);
            }
        } else if path.extension().is_some_and(|x| x == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_file_somebody_names_is_opened_apart_from_the_ledger() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()
        .unwrap();
    let mut files = Vec::new();
    for one in crates.read_dir().unwrap() {
        let src = one.unwrap().path().join("src");
        if src.is_dir() {
            sources(&src, &mut files);
        }
    }
    let (mut found, mut used) = (Vec::new(), vec![false; OTHERWISE.len()]);
    for file in &files {
        let name = file.strip_prefix(&crates).unwrap().display().to_string();
        let source = std::fs::read_to_string(file).unwrap();
        // what follows is compiled for tests only
        let tests = ["mod ", "pub(crate) mod "].map(|m| format!("\n#[cfg(test)]\n{m}"));
        let end = tests.iter().filter_map(|t| source.find(t)).min();
        let source = &source[..end.unwrap_or(source.len())];
        for (i, line) in source.lines().enumerate() {
            let line = line.trim();
            let how = line.contains("ptions") && source.contains("files::open_with(");
            if line.starts_with("//") || how || !OPENS.iter().any(|o| line.contains(o)) {
                continue;
            }
            match OTHERWISE.iter().position(|(who, _)| name.starts_with(who)) {
                Some(who) => used[who] = true,
                None => found.push(format!("{name}:{}: {line}", i + 1)),
            }
        }
    }
    assert!(files.len() > 100, "{} files", files.len());
    assert!(
        found.is_empty(),
        "use theseus_ledger::files:\n{}",
        found.join("\n")
    );
    for (who, used) in OTHERWISE.iter().zip(used) {
        assert!(used, "{} opens nothing any more", who.0);
    }
}
