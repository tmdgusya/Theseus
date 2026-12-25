//! Where the ship lives when `--world` and `--db` are not given.
//!
//! A `world/` in the current directory is a ship of its own (the repository's, or a project's).
//! Anywhere else, Theseus keeps one ship per user, in `$THESEUS_HOME` or
//! `$XDG_DATA_HOME/theseus` (default `~/.local/share/theseus`), and lays down a starter World
//! there the first time, so `theseus` opens the bridge from any directory.

use std::path::{Path, PathBuf};
use std::process::Command;

use theseus_genesis::STARTER;

/// The World and ledger to use: the given ones, the current directory's, or the user's ship.
pub fn locate(world: Option<PathBuf>, db: Option<PathBuf>) -> Result<(PathBuf, PathBuf), String> {
    if world.is_some() || db.is_some() || Path::new("world").is_dir() {
        return Ok((
            world.unwrap_or_else(|| "world".into()),
            db.unwrap_or_else(|| ".theseus/ledger.sqlite".into()),
        ));
    }
    let home = home().ok_or("no home directory: pass --world and --db")?;
    let world = home.join("world");
    if !world.join("world.md").is_file() {
        lay_down(&home, &world).map_err(|e| format!("{}: {e}", world.display()))?;
    }
    Ok((world, home.join("ledger.sqlite")))
}

fn home() -> Option<PathBuf> {
    let var = |k| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    var("THESEUS_HOME")
        .or_else(|| var("XDG_DATA_HOME").map(|d| d.join("theseus")))
        .or_else(|| var("HOME").map(|h| h.join(".local/share/theseus")))
}

/// A starter World, committed to a git repository of its own when git is at hand: the Canon's
/// seals and the night's improvements are git commits.
fn lay_down(home: &Path, world: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(world)?;
    std::fs::write(world.join("world.md"), STARTER)?;
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(home)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if !home.join(".git").exists() && git(&["init", "--quiet"]) {
        // Every write to the Canon is a commit, and git refuses one without an identity.
        for (key, value) in [
            ("user.name", "theseus"),
            ("user.email", "theseus@localhost"),
        ] {
            if !git(&["config", key]) {
                git(&["config", key, value]);
            }
        }
        let _ = git(&["add", "world"]) && git(&["commit", "--quiet", "-m", "Lay down the World"]);
    }
    Ok(())
}
