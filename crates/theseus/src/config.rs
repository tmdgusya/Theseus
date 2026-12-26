//! The configuration: the ship's own `config.toml`, over the user's defaults in
//! `~/.config/theseus/config.toml` when the ship was found rather than named on the command line.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use theseus_ai::toml_flaw;
use theseus_host::ledger::files;
use toml::{Table, Value};

use crate::autonomy::Named;

#[derive(Debug, Clone)]
pub struct Config {
    /// The ship's own file. It need not exist.
    pub path: PathBuf,
    /// The user's defaults, for every key the ship's own file leaves out.
    pub user: Option<PathBuf>,
}

/// How the bridge opens: `[bridge]`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bridge {
    pub autonomy: Option<Named>,
    /// Whether what is under way stands beside the talk.
    pub panel: Option<bool>,
}

/// The user's own file, whatever ship this is.
pub fn users_own() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    dir.map(|d| d.join("theseus/config.toml"))
}

impl Config {
    pub fn alone(path: impl Into<PathBuf>) -> Config {
        Config {
            path: path.into(),
            user: None,
        }
    }

    /// `path` over the user's defaults.
    pub fn over_defaults(path: impl Into<PathBuf>) -> Config {
        Config {
            path: path.into(),
            user: users_own(),
        }
    }

    /// Both files as one table, and the files `table` was found in, for the record.
    pub fn read(&self, table: &str) -> Result<(Table, String), String> {
        let mut all = Table::new();
        let mut from = Vec::new();
        for path in self.user.iter().chain([&self.path]) {
            let Some(t) = file(path)? else { continue };
            if t.contains_key(table) {
                from.push(path.display().to_string());
            }
            lay_over(&mut all, t);
        }
        from.reverse();
        let from = match from.is_empty() {
            false => from.join(" over "),
            true if self.path.exists() => format!("{} has no [{table}]", self.path.display()),
            true => format!("{} does not exist", self.path.display()),
        };
        Ok((all, from))
    }

    /// `[bridge]`. The other tables are other readers'.
    pub fn bridge(&self) -> Result<Bridge, String> {
        #[derive(Deserialize)]
        struct File {
            bridge: Option<Bridge>,
        }
        let (file, _) = self.parse("bridge", typed::<File>)?;
        Ok(file.bridge.unwrap_or_default())
    }

    /// What `read` makes of both files, which it gets as one text, and where `table` was found.
    /// For a mistake `read` made out, the message names the file that has it, and the line.
    pub fn parse<T>(
        &self,
        table: &str,
        read: impl Fn(&str) -> Result<T, String>,
    ) -> Result<(T, String), String> {
        let (all, from) = self.read(table)?;
        let why = match read(&all.to_string()) {
            Ok(value) => return Ok((value, from)),
            Err(why) => why,
        };
        // The lines of both files as one are nobody's: the file that has the mistake alone is asked.
        let reason = |why: &str| {
            let line = why.strip_prefix("line ").and_then(|w| w.split_once(": "));
            line.map_or(why, |(_, reason)| reason).to_owned()
        };
        for path in [Some(&self.path), self.user.as_ref()].into_iter().flatten() {
            let text = files::read_to_string(path).unwrap_or_default();
            if let Err(own) = read(&text)
                && reason(&own) == reason(&why)
            {
                return Err(at(path, &own));
            }
        }
        Err(format!("{from}: {}", reason(&why)))
    }
}

/// What a mistake in the configuration stops, and what helps. What may be spent and done without
/// asking is set there, so nothing goes on with a guess.
pub fn mend(why: String) -> String {
    format!("I can't read {why}\nMend it there, then try again.")
}

pub const MODES: &str = "takes ask, pilot, auto or yolo";

/// The names in the tables read here, and what is said of a mode: all of a file that is ever told
/// in a message. (`[dreaming]` has its own.)
const SETTINGS: &[&str] = &[
    "budget", "daily", "task", "run", "tokens", "cost", "turns", "bridge", "autonomy", "panel",
    "dreaming", "crew", "shield", MODES,
];

/// `text` as TOML; a mistake comes with its line.
pub fn typed<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    toml::from_str(text).map_err(|e| toml_flaw(text, &e, SETTINGS))
}

/// `why` as [`toml_flaw`] says it, with the file it is in.
fn at(path: &Path, why: &str) -> String {
    let sep = if why.starts_with("line ") { "," } else { ":" };
    format!("{}{sep} {why}", path.display())
}

fn file(path: &Path) -> Result<Option<Table>, String> {
    match files::read_to_string(path) {
        Ok(text) => typed(&text).map(Some).map_err(|why| at(path, &why)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn lay_over(under: &mut Table, over: Table) {
    for (key, value) in over {
        match (under.get_mut(&key), value) {
            (Some(Value::Table(a)), Value::Table(b)) => lay_over(a, b),
            (_, value) => {
                under.insert(key, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ship_overrides_the_user_s_defaults_key_by_key() {
        let dir = tempfile::tempdir().unwrap();
        let (user, own) = (dir.path().join("user.toml"), dir.path().join("own.toml"));
        let config = Config {
            path: own.clone(),
            user: Some(user.clone()),
        };
        assert!(
            config
                .read("budget")
                .unwrap()
                .1
                .ends_with("own.toml does not exist")
        );
        std::fs::write(&user, "[budget]\ndaily = { tokens = 5, cost = 1.0 }\n").unwrap();
        let (t, from) = config.read("budget").unwrap();
        assert_eq!(t["budget"]["daily"]["tokens"].as_integer(), Some(5));
        assert_eq!(from, user.display().to_string());
        std::fs::write(&own, "[budget]\ndaily = { tokens = 9 }\n").unwrap();
        let (t, from) = config.read("budget").unwrap();
        assert_eq!(t["budget"]["daily"]["tokens"].as_integer(), Some(9));
        assert_eq!(t["budget"]["daily"]["cost"].as_float(), Some(1.0));
        assert_eq!(from, format!("{} over {}", own.display(), user.display()));
        assert_eq!(
            Config::alone(&own).read("dreaming").unwrap().1,
            format!("{} has no [dreaming]", own.display())
        );
        std::fs::write(&own, "budget = [").unwrap();
        assert!(config.read("budget").is_err());
    }

    #[test]
    fn a_mistake_names_the_file_that_has_it_and_the_line() {
        let dir = tempfile::tempdir().unwrap();
        let (user, own) = (dir.path().join("user.toml"), dir.path().join("own.toml"));
        let config = Config {
            path: own.clone(),
            user: Some(user.clone()),
        };
        let good = "[budget]\n# mine\ndaily = { tokens = 9 }\n";
        for (bad, place, why) in [
            ("[budget", "line 1, column 8", "a `[` has no `]`"),
            (
                "[budget]\ndaily = \"sk-1\"",
                "line 2, column 9",
                "`daily` takes a table of names and values",
            ),
            (
                "[budget]\ndaily = { cost = \"sk-1\" }",
                "line 2, column 18",
                "`cost` takes a number",
            ),
            (
                "[budget]\nsk-1 = 5",
                "line 2, column 1",
                "there is no such setting here; there are daily, task, run",
            ),
            (
                "[dreaming]\nexecutions = \"sk-1\"",
                "line 2, column 14",
                "`executions` takes a whole number from 0 up",
            ),
            (
                "[dreaming]\nsk-1 = 1",
                "line 2, column 1",
                "there is no such setting here; there are time, idle_minutes",
            ),
            (
                "\n[dreaming]\ntime = \"sk-1\"",
                "line 3, column 8",
                "`time` takes a time as HH:MM",
            ),
            (
                "[bridge]\nautonomy = \"sk-1\"",
                "line 2, column 12",
                "`autonomy` takes ask, pilot, auto or yolo",
            ),
            (
                "[bridge]\nautonomy = sk-1",
                "line 2, column 12",
                "text needs quotes",
            ),
        ] {
            for (broken, other) in [(&user, &own), (&own, &user)] {
                std::fs::write(broken, bad).unwrap();
                std::fs::write(other, good.replace("budget", "other")).unwrap();
                let said = [
                    crate::budget::Limits::read(&config).err(),
                    crate::autonomy::Standing::open(None, &config).err(),
                ];
                let said = said.into_iter().flatten().next().expect(bad);
                let said_at = format!("{}, {place}: {why}", broken.display());
                assert!(said.starts_with(&said_at), "{said}");
                assert!(!said.contains('\n') && !said.contains("sk-1"), "{said}");
            }
        }
    }
}
