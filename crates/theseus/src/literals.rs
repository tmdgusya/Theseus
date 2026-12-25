//! The sources, as the tests that hold over all that Theseus prints read them.

#![cfg(test)]

use std::path::{Path, PathBuf};

/// The string and character literals of `source`, up to its tests, as they are written there.
pub fn literals(source: &str) -> Vec<&str> {
    let source = source.split("#[cfg(test)]\nmod ").next().unwrap_or("");
    let mut out = Vec::new();
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        let raw = rest
            .strip_prefix('r')
            .map(|r| (r, r.len() - r.trim_start_matches('#').len()))
            .filter(|(r, hashes)| r[*hashes..].starts_with('"'));
        let (literal, len) = if rest.starts_with("//") {
            ("", rest.find('\n').unwrap_or(rest.len()))
        } else if let Some((_, hashes)) = raw {
            let end = format!("\"{}", "#".repeat(hashes));
            let from = 2 + hashes;
            let to = from + rest[from..].find(&end).expect("a raw string ends");
            (&rest[from..to], to + end.len())
        } else if c == '"' {
            let mut escaped = false;
            let to = rest[1..]
                .find(|c| {
                    let end = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    end
                })
                .expect("a string ends");
            (&rest[1..=to], to + 2)
        } else if let Some(char) = rest.strip_prefix('\'') {
            // a lifetime has no second quote after its first letter
            let one = char.chars().next().map_or(0, char::len_utf8);
            let len = match char.as_bytes().first() {
                Some(b'\\') => 2 + char[2..].find('\'').expect("a character ends"),
                _ => one,
            };
            match char[len..].starts_with('\'') {
                true => (&char[..len], len + 2),
                false => ("", 1),
            }
        } else {
            ("", c.len_utf8())
        };
        if !literal.is_empty() {
            out.push(literal);
        }
        rest = &rest[len..];
    }
    out
}

/// The sources under `dir`, without the files of tests.
pub fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("tests.rs") {
            out.push(path);
        }
    }
}
