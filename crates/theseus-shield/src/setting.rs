//! `[crew] shield` in the user's own configuration. No other file counts: a project's could be
//! written by a crew, or come with a clone.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use theseus_ledger::files;

/// Who decides, and what they last said.
pub(crate) struct Setting {
    file: Option<PathBuf>,
    seen: Option<Stamp>,
    on: bool,
}

#[derive(PartialEq, Clone, Copy)]
struct Stamp {
    changed: Option<SystemTime>,
    size: u64,
    id: u64,
}

fn stamp(file: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(file).ok()?;
    #[cfg(unix)]
    let id = std::os::unix::fs::MetadataExt::ino(&meta);
    #[cfg(not(unix))]
    let id = 0;
    Some(Stamp {
        changed: meta.modified().ok(),
        size: meta.len(),
        id,
    })
}

impl Setting {
    pub(crate) fn fixed(on: bool) -> Setting {
        Setting {
            file: None,
            seen: None,
            on,
        }
    }

    pub(crate) fn follow(file: &Path) -> Result<Setting, String> {
        let seen = stamp(file);
        Ok(Setting {
            on: read(file)?,
            file: Some(file.to_path_buf()),
            seen,
        })
    }

    pub(crate) fn last(&self) -> bool {
        self.on
    }

    /// Whether it is on, and whether that is new. A file that cannot be read changes nothing.
    pub(crate) fn now(&mut self) -> (bool, bool) {
        let was = self.on;
        if let Some(file) = &self.file {
            let mut is = stamp(file);
            if is != self.seen
                && let Ok(mut on) = look(file)
            {
                // an editor empties a file, or takes it away, before it writes it anew
                if was && !on {
                    std::thread::sleep(Duration::from_millis(50));
                    is = stamp(file);
                    on = look(file).unwrap_or(true);
                }
                (self.on, self.seen) = (on, is);
            }
        }
        (self.on, self.on != was)
    }
}

/// What `file` says. `Err`: it says something about the shield that cannot be read.
pub fn read(file: &Path) -> Result<bool, String> {
    match look(file) {
        Ok(on) => Ok(on),
        Err(Flaw::Ours(why)) => Err(why),
        // the mistake is somewhere else, and is for those to tell who read that
        Err(Flaw::Other) => Ok(false),
    }
}

enum Flaw {
    Ours(String),
    Other,
}

fn look(file: &Path) -> Result<bool, Flaw> {
    let ours = |why: &str| Flaw::Ours(format!("{}: {why}", file.display()));
    let text = match files::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(ours(&e.to_string())),
    };
    let all: toml::Table = match text.parse() {
        Ok(all) => all,
        Err(_) if !text.contains("shield") => return Err(Flaw::Other),
        Err(_) => {
            return Err(ours(
                "it is not TOML that I can read, so I do not know whether it turns the shield on",
            ));
        }
    };
    match all.get("crew").and_then(|crew| crew.get("shield")) {
        None => Ok(false),
        Some(toml::Value::Boolean(on)) => Ok(*on),
        Some(_) => Err(ours("`shield` under [crew] takes true or false")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_users_file_decides_and_a_change_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        let mut setting = Setting::follow(&file).unwrap();
        assert_eq!(setting.now(), (false, false));
        std::fs::write(&file, "[crew]\nshield = true\n").unwrap();
        assert_eq!(setting.now(), (true, true));
        assert_eq!(setting.now(), (true, false));
        // half a file, as an editor may leave it for a moment
        std::fs::write(&file, "[crew\n").unwrap();
        assert_eq!(setting.now(), (true, false));
        std::fs::write(&file, "[crew]\nshield = false\n").unwrap();
        assert_eq!(setting.now(), (false, true));
        std::fs::write(&file, "[crew]\nshield = true\n").unwrap();
        assert_eq!(setting.now(), (true, true));
        std::fs::remove_file(&file).unwrap();
        assert_eq!(setting.now(), (false, true));
    }

    #[test]
    fn what_cannot_be_read_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        for (text, said) in [
            ("[crew]\nshield = \"yes\"\n", Some("takes true or false")),
            ("[crew]\nshield = tru\n", Some("not TOML")),
            ("[budget\n", None),
            ("[budget]\n", None),
            ("crew = 3\n", None),
        ] {
            std::fs::write(&file, text).unwrap();
            match (read(&file), said) {
                (Err(why), Some(said)) => assert!(why.contains(said), "{why}"),
                (Ok(on), None) => assert!(!on, "{text}"),
                (other, _) => panic!("{text}: {other:?}"),
            }
        }
    }
}
