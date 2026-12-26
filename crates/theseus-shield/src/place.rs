//! A folder of this process's own, for what the shield lays over other things. Every shield hides
//! all of these folders, so that no command can change what the next one is given.

use std::fs::{DirBuilder, File, TryLockError};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) struct Place {
    dir: PathBuf,
    /// Held while this process lives: whoever finds it free may clear the folder away.
    _alive: File,
    folders: AtomicU64,
}

/// Where the places of all of this user's processes are. Not by `TMPDIR`, which one of them may
/// have set and another not.
pub(crate) fn all() -> PathBuf {
    let us = rustix::process::geteuid().as_raw();
    PathBuf::from(format!("/tmp/theseus-shield-{us}"))
}

fn folder(at: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(at)
}

impl Place {
    pub(crate) fn make() -> io::Result<Place> {
        let all = all();
        match folder(&all) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let meta = std::fs::symlink_metadata(&all)?;
        let ours = meta.uid() == rustix::process::geteuid().as_raw();
        if !meta.is_dir() || !ours || meta.mode() & 0o022 != 0 {
            return Err(io::Error::other(format!(
                "{} is there already, and is not a folder that only you can write in",
                all.display()
            )));
        }
        sweep(&all);
        for n in 0..1000 {
            let dir = all.join(format!("{}-{n}", std::process::id()));
            match folder(&dir) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
            // it gets its name once it is held, so that nobody clears a place being made away
            let new = dir.join("new");
            let alive = File::create(&new)?;
            alive.lock()?;
            std::fs::rename(new, dir.join("alive"))?;
            return Ok(Place {
                dir,
                _alive: alive,
                folders: AtomicU64::new(0),
            });
        }
        Err(io::Error::other(format!("{} is full", all.display())))
    }

    /// An empty folder nobody has.
    pub(crate) fn folder(&self) -> io::Result<PathBuf> {
        let n = self.folders.fetch_add(1, Ordering::Relaxed);
        let dir = self.dir.join(format!("run-{n}"));
        folder(&dir)?;
        Ok(dir)
    }

    pub(crate) fn file(&self, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        let file = self.dir.join(name);
        std::fs::write(&file, bytes)?;
        Ok(file)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Clears away what processes left that ended without a word.
fn sweep(all: &Path) {
    for entry in std::fs::read_dir(all).into_iter().flatten().flatten() {
        let dir = entry.path();
        let left = match File::open(dir.join("alive")) {
            Ok(alive) => match alive.try_lock() {
                Ok(()) => true,
                Err(TryLockError::WouldBlock | TryLockError::Error(_)) => false,
            },
            // one that is just being made has no such file yet
            Err(_) => false,
        };
        if left {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
