//! Where the ship lives when `--world` and `--db` are not given: in the project Theseus was
//! opened in (`world/decisions/2026-12-25-world-per-project.md`).
//!
//! The project is the nearest folder with a World, from the working directory up to the top of
//! its git repository. Without one it is the top of the repository, or the working directory
//! outside git, and its World is blank. Only the home directory itself is no project: there
//! Theseus keeps the user's personal World, in `$THESEUS_HOME` or `~/.local/share/theseus`.
//! Finding a project writes nothing to it.

use std::path::{Path, PathBuf};

use theseus_genesis::place::{self, WORLDS};
use theseus_genesis::{STARTER, identify};
use theseus_host::ledger::{Ledger, files};
use theseus_host::shield::Shield;

use crate::budget;
use crate::config::Config;

const LEDGER: &str = ".theseus/ledger.sqlite";

/// Where the ship lies.
#[derive(Debug, PartialEq, Eq)]
pub struct Berth {
    /// The project's folder, which `world` and `db` are relative to. `None`: the ship was named
    /// on the command line, or is the user's own.
    pub project: Option<PathBuf>,
    pub world: PathBuf,
    pub db: PathBuf,
}

/// The World and ledger to use: the given ones, the project's, or the user's own.
pub fn locate(world: Option<PathBuf>, db: Option<PathBuf>) -> Result<Berth, String> {
    if world.is_some() || db.is_some() {
        return Ok(Berth {
            project: None,
            world: world.unwrap_or_else(|| WORLDS[0].into()),
            db: db.unwrap_or_else(|| LEDGER.into()),
        });
    }
    let cwd = std::env::current_dir().map_err(nowhere)?;
    let user = var("HOME").and_then(|h| h.canonicalize().ok());
    if let Some((project, world)) = project(&cwd, user.as_deref()) {
        return Ok(Berth {
            project: Some(project),
            world: world.into(),
            db: LEDGER.into(),
        });
    }
    let home = home().ok_or("no home directory: pass --world and --db")?;
    let world = home.join("world");
    if !world.join("world.md").is_file() {
        lay_down(&home, &world).map_err(|e| format!("{}: {e}", world.display()))?;
    }
    Ok(Berth {
        project: None,
        world,
        db: home.join("ledger.sqlite"),
    })
}

/// The project `cwd` is in, and the name of its World's folder there. `None`: `cwd` is the
/// user's home directory or the root of the file system.
fn project(cwd: &Path, user: Option<&Path>) -> Option<(PathBuf, String)> {
    let not_one = |d: &Path| Some(d) == user || d.parent().is_none();
    if not_one(cwd) {
        return None;
    }
    let mut top = cwd;
    for d in cwd.ancestors().take_while(|d| !not_one(d)) {
        let whole = WORLDS.into_iter().find(|n| place::is_world(&d.join(n)));
        // A page that no longer says it is a World is a damaged one where there was a World, and
        // somebody else's file where there never was.
        let damaged = || place::kept(&d.join(LEDGER), d);
        if let Some(name) = whole.map(str::to_owned).or_else(damaged) {
            return Some((d.to_path_buf(), name));
        }
        if d.join(".git").exists() {
            top = d;
            break;
        }
    }
    let name = place::committed(top).unwrap_or_else(|| {
        // a folder that merely has the name is not to be written into
        let free = WORLDS
            .into_iter()
            .find(|n| place::room(&top.join(n)).is_ok());
        free.unwrap_or(WORLDS[1])
    });
    Some((top.to_path_buf(), name.to_owned()))
}

/// Why there is no telling where Theseus was started.
pub fn nowhere(e: std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => {
            "the folder you are in is not there any more. Go to one that is, and start again".into()
        }
        _ => format!("the working directory: {e}"),
    }
}

/// Why nothing can start in a project whose World is not in its folder now, when git has it
/// somewhere, or the ledger at `db` knows of one, or one was `agreed` on.
pub fn gone(world: &Path, db: &Path, agreed: bool) -> Option<String> {
    let shown = world.display();
    match theseus_genesis::Ship::elsewhere(world).first() {
        Some(head) if head == "HEAD" => Some(format!(
            "What this project is for was deleted from {shown}. Restore it from git."
        )),
        // one line of an 80-column screen, for a short name
        Some(branch) => Some(format!(
            "What this project is for is on branch {branch}. Switch to it or merge it."
        )),
        None if agreed || place::kept(db, Path::new("")).is_some() => Some(format!(
            "What we agreed on is gone from {shown}, and no branch has it. Bring it back."
        )),
        None => None,
    }
}

fn var(k: &str) -> Option<PathBuf> {
    std::env::var_os(k)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Where the ship is that is in no project.
pub fn home() -> Option<PathBuf> {
    home_of(var)
}

/// Where Theseus keeps what is the user's own, by the variables `var` tells.
pub fn home_of(var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    var("THESEUS_HOME")
        .or_else(|| var("XDG_DATA_HOME").map(|d| d.join("theseus")))
        .or_else(|| var("HOME").map(|h| h.join(".local/share/theseus")))
}

/// The user's starter World, committed to a git repository of its own when git is at hand: the
/// Canon's seals and the night's improvements are git commits.
fn lay_down(home: &Path, world: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(world)?;
    files::write(world.join("world.md"), STARTER)?;
    let git = |args: &[&str]| {
        Shield::ours()
            .git_in(home)
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if !home.join(".git").exists() && git(&["init", "--quiet"]) {
        identify(home);
        let _ = git(&["add", "world"]) && git(&["commit", "--quiet", "-m", "Lay down the World"]);
    }
    Ok(())
}

/// Opens the ledger at `db`, new or not, with the budgets of `config` in force. A `.theseus/`
/// ignores itself from its first ledger on, so the project's own `.gitignore` stays as it is.
pub fn moor(db: &Path, config: &Config) -> Result<(), String> {
    if let Some(dir) = db.parent().filter(|d| !d.as_os_str().is_empty()) {
        let shown = |e: std::io::Error| format!("{}: {e}", dir.display());
        std::fs::create_dir_all(dir).map_err(shown)?;
        let ignore = dir.join(".gitignore");
        if !db.exists() && !ignore.exists() && dir.file_name().is_some_and(|n| n == ".theseus") {
            files::write(ignore, "*\n").map_err(shown)?;
        }
    }
    budget::apply(&Ledger::open(db).map_err(|e| e.to_string())?, config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_project_is_the_nearest_world_then_the_repository_then_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let make = |p: &str| {
            let p = home.join(p);
            std::fs::create_dir_all(&p).unwrap();
            p
        };
        let found = |cwd: &str| {
            let at = project(&home.join(cwd), Some(&home));
            at.map(|(p, w)| (p.strip_prefix(&home).unwrap().display().to_string(), w))
        };
        let is = |p: &str, w: &str| Some((p.to_owned(), w.to_owned()));
        make("shop/packages/pay/src");
        make("shop/.git");
        assert_eq!(found("shop/packages/pay/src"), is("shop", "world"));
        let page = "---\ntitle: Shop\ntype: World\n---\n";
        std::fs::write(make("shop/world").join("world.md"), page).unwrap();
        assert_eq!(found("shop/packages/pay/src"), is("shop", "world"));
        std::fs::write(make("shop/packages/pay/world").join("world.md"), page).unwrap();
        assert_eq!(
            found("shop/packages/pay/src"),
            is("shop/packages/pay", "world")
        );
        assert_eq!(found("shop/packages"), is("shop", "world"));

        // a folder that is only named world/
        std::fs::write(make("game/world").join("map.txt"), "x").unwrap();
        assert_eq!(found("game"), is("game", "theseus-world"));
        std::fs::write(home.join("game/world/world.md"), "# type: World\n").unwrap();
        assert_eq!(found("game"), is("game", "theseus-world"));
        std::fs::write(make("game/theseus-world").join("world.md"), page).unwrap();
        make("game/src");
        assert_eq!(found("game/src"), is("game", "theseus-world"));

        // no git: the folder itself, and never the home directory or above it
        make("essay/notes");
        assert_eq!(found("essay/notes"), is("essay/notes", "world"));
        make(".git");
        std::fs::write(make("world").join("world.md"), page).unwrap();
        assert_eq!(found("essay"), is("essay", "world"));
        assert_eq!(found(""), None);
        assert_eq!(project(Path::new("/"), None), None);
    }
}
