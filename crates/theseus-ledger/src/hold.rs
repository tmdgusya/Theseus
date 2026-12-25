//! Who works on what, across processes: a locked file beside the ledger for each piece of work
//! taken. The lock is the operating system's, so a process that dies, however it dies, holds
//! nothing. The file says which process has it.

use std::fmt::Display;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::ExecutionId;

/// How long to wait for whoever has it to let go: a crew whose question was just answered may
/// still be on its way back.
const PATIENCE: Duration = Duration::from_secs(1);

/// One piece of work, a Task or an execution of no run, taken by this process until it is dropped.
pub struct Hold {
    file: File,
    path: PathBuf,
}

impl Drop for Hold {
    fn drop(&mut self) {
        // While it is still locked: whoever opened the file meanwhile sees that it is gone.
        if cfg!(unix) {
            let _ = std::fs::remove_file(&self.path);
        }
        let _ = self.file.unlock();
    }
}

fn beside(db: &Path, suffix: &str) -> PathBuf {
    let mut name = db.file_name().unwrap_or_default().to_owned();
    name.push(suffix);
    db.with_file_name(name)
}

fn path_of(db: &Path, what: &impl Display) -> PathBuf {
    beside(db, ".crews").join(what.to_string().replace('/', "-"))
}

/// Whether `file` is still what `path` names.
#[cfg(unix)]
fn current(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |m: std::fs::Metadata| (m.dev(), m.ino());
    match (file.metadata(), std::fs::metadata(path)) {
        (Ok(a), Ok(b)) => id(a) == id(b),
        _ => false,
    }
}

#[cfg(not(unix))]
fn current(_: &File, _: &Path) -> bool {
    true
}

const HERE: &str = "this theseus";

fn holder(file: &mut File) -> String {
    let mut said = String::new();
    let _ = file.read_to_string(&mut said);
    match said.trim() {
        "" => "another theseus".into(),
        pid if pid == std::process::id().to_string() => HERE.into(),
        pid => format!("another theseus (process {pid})"),
    }
}

impl Hold {
    /// Takes `what` of the ledger at `db`, waiting a moment for whoever has it. `Err` inside: who
    /// that is.
    pub fn take(db: &Path, what: &impl Display) -> io::Result<Result<Hold, String>> {
        let until = Instant::now() + PATIENCE;
        loop {
            match Hold::try_take(db, what)? {
                Err(_) if Instant::now() < until => thread::sleep(Duration::from_millis(10)),
                taken => return Ok(taken),
            }
        }
    }

    /// [`Hold::take`] without waiting.
    pub fn try_take(db: &Path, what: &impl Display) -> io::Result<Result<Hold, String>> {
        let path = path_of(db, what);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        loop {
            let mut file = OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(&path)?;
            match file.try_lock() {
                Ok(()) if !current(&file, &path) => continue,
                Ok(()) => {
                    file.set_len(0)?;
                    write!(file, "{}", std::process::id())?;
                    return Ok(Ok(Hold { file, path }));
                }
                Err(TryLockError::WouldBlock) => return Ok(Err(holder(&mut file))),
                Err(TryLockError::Error(e)) => return Err(e),
            }
        }
    }

    /// Takes `what` once whoever has it lets go, however long that is.
    pub fn wait(db: &Path, what: &impl Display) -> io::Result<Hold> {
        loop {
            if let Ok(hold) = Hold::take(db, what)? {
                return Ok(hold);
            }
        }
    }

    /// Takes an execution that belongs to no run, before running it.
    pub fn execution(db: &Path, id: ExecutionId) -> Result<Hold, String> {
        Hold::take(db, &id)
            .map_err(|e| format!("{id}: {e}"))?
            .map_err(|who| format!("{id} is being run by {who}"))
    }
}

fn locked(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    match file.try_lock_shared() {
        Err(TryLockError::WouldBlock) => Some(holder(&mut file)),
        _ => None,
    }
}

/// Who works on `what` (a Task, or an execution of no run) now, if anyone does. Creates nothing.
pub fn held(db: &Path, what: &impl Display) -> Option<String> {
    locked(&path_of(db, what))
}

/// A process is answering the sovereign now (`theseus_crew::talk::Talker`).
pub fn answering(db: &Path) -> bool {
    locked(&beside(db, ".talk")).is_some()
}

/// A process other than this one is answering the sovereign now.
pub fn answered_elsewhere(db: &Path) -> bool {
    locked(&beside(db, ".talk")).is_some_and(|who| who != HERE)
}

/// Which other process keeps the ship, as it says it, for telling who may be writing the ledger.
pub(crate) fn keeper(db: &Path) -> Option<String> {
    let said = kept(db).then(|| std::fs::read_to_string(beside(db, ".keeper")))?;
    let me = format!("(pid {})", std::process::id());
    said.ok()
        .filter(|said| !said.is_empty() && !said.ends_with(&me))
}

/// A process keeps the ship, and with it whatever is dreamt (`theseus tui`, `theseus watch`).
pub fn kept(db: &Path) -> bool {
    locked(&beside(db, ".keeper")).is_some()
}
