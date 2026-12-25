//! The configuration: the ship's own `config.toml`, over the user's defaults in
//! `~/.config/theseus/config.toml` when the ship was found rather than named on the command line.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

#[derive(Debug, Clone)]
pub struct Config {
    /// The ship's own file. It need not exist.
    pub path: PathBuf,
    /// The user's defaults, for every key the ship's own file leaves out.
    pub user: Option<PathBuf>,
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
        let dir = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
        Config {
            path: path.into(),
            user: dir.map(|d| d.join("theseus/config.toml")),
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
}

fn file(path: &Path) -> Result<Option<Table>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => text
            .parse()
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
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
}
