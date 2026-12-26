//! The configuration: the ship's own `config.toml`, over the user's defaults in
//! `~/.config/theseus/config.toml` when the ship was found rather than named on the command line.

use std::fmt;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use theseus_ai::toml_flaw;
use theseus_host::ledger::files;
use theseus_lang::Phrase;
use toml::{Table, Value};
use toml_edit::{DocumentMut, Item};

use crate::words::Wrong;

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
    /// It counts in the user's own file alone ([`crate::speech`]); elsewhere it only has to be a
    /// name that is known.
    pub language: Option<crate::speech::Named>,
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

    /// Both files as one table, and where `table` was found.
    pub fn read(&self, table: &str) -> Result<(Table, Found), String> {
        let mut all = Table::new();
        let mut from = Vec::new();
        for path in self.user.iter().chain([&self.path]) {
            let Some(t) = file(path)? else { continue };
            if t.contains_key(table) {
                from.push(path.clone());
            }
            lay_over(&mut all, t);
        }
        from.reverse();
        let table = format!("[{table}]");
        let found = match from.is_empty() {
            false => Found::In(from),
            true if self.path.exists() => Found::Without(self.path.clone(), table),
            true => Found::NoFile(self.path.clone()),
        };
        Ok((all, found))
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
    ) -> Result<(T, Found), String> {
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

/// Where a table of the configuration was found. As text it is what the record says of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// The first of these over the others.
    In(Vec<PathBuf>),
    /// This file is there, and has no such table.
    Without(PathBuf, String),
    NoFile(PathBuf),
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Found::In(files) => {
                let files: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
                f.write_str(&files.join(" over "))
            }
            Found::Without(file, table) => write!(f, "{} has no {table}", file.display()),
            Found::NoFile(file) => write!(f, "{} does not exist", file.display()),
        }
    }
}

/// What a mistake in the configuration stops, and what helps. What may be spent and done without
/// asking is set there, so nothing goes on with a guess.
pub fn mend(why: impl fmt::Display) -> Wrong {
    Phrase::of(|l| l.budget.mend(&why)).into()
}

pub const MODES: &str = "takes ask, pilot, auto or yolo";
pub const LANGUAGES: &str = "takes auto, en or ko";

/// The names in the tables read here, and what is said of a mode and a language: all of a file that is ever told
/// in a message. (`[dreaming]` has its own.)
const SETTINGS: &[&str] = &[
    "budget", "daily", "task", "run", "tokens", "cost", "turns", "bridge", "autonomy", "language",
    "panel", "dreaming", "crew", "shield", MODES, LANGUAGES,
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

/// Why a file was not changed.
pub enum Unedited {
    /// It is not TOML, and why not.
    Broken(String),
    /// What was to be the table is something else.
    NoTable,
}

/// `text` with `keys` of `table` set to `value`, and everything else in it as the user wrote it.
pub fn put(
    text: &str,
    table: &str,
    keys: &[&str],
    value: impl Into<toml_edit::Value> + Clone,
) -> Result<String, Unedited> {
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| Unedited::Broken(e.message().to_owned()))?;
    let table = doc
        .entry(table)
        .or_insert_with(|| Item::Table(toml_edit::Table::new()))
        .as_table_like_mut()
        .ok_or(Unedited::NoTable)?;
    for key in keys {
        let mut value: toml_edit::Value = value.clone().into();
        // A comment behind the old value stays behind the new one.
        if let Some(old) = table.get(key).and_then(Item::as_value) {
            *value.decor_mut() = old.decor().clone();
        }
        match table.get_mut(key) {
            Some(item) => *item = Item::Value(value),
            None => {
                table.insert(key, Item::Value(value));
            }
        }
    }
    Ok(doc.to_string())
}

/// What `file` says; empty where there is none yet.
pub fn text(file: &Path) -> std::io::Result<String> {
    match files::read_to_string(file) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        read => read,
    }
}

/// Puts `text` in `file`'s place at once. A new file is for the user alone, since it may come to
/// hold keys; one that exists keeps its mode, and a link to it stays a link.
pub fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    let (file, permissions) = match std::fs::canonicalize(file) {
        Ok(real) => {
            let permissions = std::fs::metadata(&real)?.permissions();
            (real, Some(permissions))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (file.to_path_buf(), None),
        Err(e) => return Err(e),
    };
    let dir = file
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let mut name = std::ffi::OsString::from(".");
    name.push(file.file_name().unwrap_or_default());
    name.push(format!(".{}.new", std::process::id()));
    let new = dir.join(name);
    let written = (|| {
        let mut out = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&new)?;
        out.write_all(text.as_bytes())?;
        if let Some(permissions) = permissions {
            out.set_permissions(permissions)?;
        }
        out.sync_all()?;
        std::fs::rename(&new, &file)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
        return written;
    }
    // The new file is in place. Where a directory cannot be synced, that is no failure.
    let _ = File::open(dir).and_then(|dir| dir.sync_all());
    Ok(())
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
                .to_string()
                .ends_with("own.toml does not exist")
        );
        std::fs::write(&user, "[budget]\ndaily = { tokens = 5, cost = 1.0 }\n").unwrap();
        let (t, from) = config.read("budget").unwrap();
        assert_eq!(t["budget"]["daily"]["tokens"].as_integer(), Some(5));
        assert_eq!(from, Found::In(vec![user.clone()]));
        std::fs::write(&own, "[budget]\ndaily = { tokens = 9 }\n").unwrap();
        let (t, from) = config.read("budget").unwrap();
        assert_eq!(t["budget"]["daily"]["tokens"].as_integer(), Some(9));
        assert_eq!(t["budget"]["daily"]["cost"].as_float(), Some(1.0));
        assert_eq!(
            from.to_string(),
            format!("{} over {}", own.display(), user.display())
        );
        assert_eq!(
            Config::alone(&own).read("dreaming").unwrap().1.to_string(),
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
