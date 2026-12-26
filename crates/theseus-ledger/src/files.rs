//! Opening a file that somebody named, in a process that has a ledger open.
//!
//! SQLite keeps processes out of each other's way with locks on the ledger's files, and such a
//! lock belongs to the process, not to the handle: when the process closes any other handle on
//! the same file, all of its locks are gone and nobody is told. Another process then writes into
//! the middle of a commit, or takes away the log this one goes on writing to. So a path that a
//! script, a page, a link or a person names is opened here, where no way leads to the ledger's own
//! files. A child process has locks of its own, and may read them.

use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

/// The ledgers this process has opened. They stay here when they are closed.
static LEDGERS: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// What SQLite keeps beside a ledger, by how the names end.
pub(crate) const BESIDE: [&str; 4] = ["", "-wal", "-shm", "-journal"];

/// Every connection to the ledger at `path` is told here before it is used.
pub fn opened(path: &Path) {
    // SQLite follows the links as well before it names what it keeps beside the ledger
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let known = |all: &[PathBuf]| all.contains(&path);
    if !known(&LEDGERS.read().unwrap_or_else(PoisonError::into_inner)) {
        let mut all = LEDGERS.write().unwrap_or_else(PoisonError::into_inner);
        if !known(&all) {
            all.push(path);
        }
    }
}

/// The ledger that has a file of which `is` is true.
fn ledger_with(is: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let all = LEDGERS.read().unwrap_or_else(PoisonError::into_inner);
    let has = |db: &&PathBuf| {
        BESIDE.iter().any(|end| {
            let mut name = db.as_os_str().to_owned();
            name.push(end);
            is(Path::new(&name))
        })
    };
    all.iter().find(has).cloned()
}

/// The ledger whose file this is, whatever it was called.
fn whose(file: &Metadata) -> Option<PathBuf> {
    ledger_with(|own| own.metadata().is_ok_and(|own| same(&own, file)))
}

#[cfg(unix)]
fn same(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (a.dev(), a.ino()) == (b.dev(), b.ino())
}

/// Elsewhere closing a file takes no lock away.
#[cfg(not(unix))]
fn same(_: &Metadata, _: &Metadata) -> bool {
    false
}

fn refused(db: &Path) -> io::Error {
    io::Error::other(format!(
        "this file belongs to the ledger, and only SQLite may open it. To read the records, run \
         `theseus --db '{0}' log` or `theseus --db '{0}' why <ref>` in a shell",
        db.display()
    ))
}

/// Whether `path` leads to a file of a ledger: for code that lets others open what is there.
pub fn is_ledger(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| whose(&m).is_some())
}

/// An error where `path` is, leads to or would become a file of a ledger: for whoever puts
/// another file in its place.
pub fn apart(path: &Path) -> io::Result<()> {
    if let Some(db) = path.metadata().ok().and_then(|m| whose(&m)) {
        return Err(refused(&db));
    }
    // one that SQLite has not made yet, or has taken away
    let whole = std::path::absolute(path)?;
    let (Some(dir), Some(name)) = (whole.parent(), whole.file_name()) else {
        return Ok(());
    };
    let named = dir.canonicalize().unwrap_or_else(|_| dir.into()).join(name);
    ledger_with(|own| own == named).map_or(Ok(()), |db| Err(refused(&db)))
}

/// `file`, unless it is a ledger's. Then it stays open for good, for only closing it does harm.
fn unless_ledger(file: File) -> io::Result<File> {
    let why = match file.metadata().map(|m| whose(&m)) {
        Ok(None) => return Ok(file),
        Ok(Some(db)) => refused(&db),
        Err(e) => e,
    };
    std::mem::forget(file);
    Err(why)
}

/// [`OpenOptions::open`] of a file that is not a ledger's. `how` must not truncate: that is done
/// before anyone can tell which file it is.
pub fn open_with(how: &OpenOptions, path: &Path) -> io::Result<File> {
    if let Some(db) = path.metadata().ok().and_then(|m| whose(&m)) {
        return Err(refused(&db));
    }
    // a link may have been turned round since
    unless_ledger(how.open(path)?)
}

/// [`File::open`] of a file that is not a ledger's.
pub fn open(path: impl AsRef<Path>) -> io::Result<File> {
    open_with(File::options().read(true), path.as_ref())
}

/// [`std::fs::read`] of a file that is not a ledger's.
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open(path)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// [`std::fs::read_to_string`] of a file that is not a ledger's.
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    let mut text = String::new();
    open(path)?.read_to_string(&mut text)?;
    Ok(text)
}

/// [`std::fs::write`] to a file that is not a ledger's.
pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    let how = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .to_owned();
    let mut file = open_with(&how, path.as_ref())?;
    file.set_len(0)?;
    file.write_all(bytes.as_ref())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{Ledger, connect};

    /// Not a test of its own: the other process, which wants to write now.
    #[test]
    fn another_process_writes() {
        if let Some(db) = std::env::var_os("WRITE_INTO") {
            let taken = crate::try_write(Path::new(&db)).is_ok();
            println!("{}", if taken { "it writes" } else { "it waits" });
        }
    }

    fn another_can_write(db: &Path) -> bool {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "files::tests::another_process_writes",
                "--exact",
                "--nocapture",
            ])
            .env("WRITE_INTO", db)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            said.contains("it writes") || said.contains("it waits"),
            "{said}"
        );
        said.contains("it writes")
    }

    #[test]
    fn a_ledger_is_never_opened_by_name_and_a_commit_under_way_stays_alone() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("l.db");
        let own = |end: &str| dir.path().join(format!("l.db{end}"));
        drop(Ledger::open(&db).unwrap());
        let conn = connect(&db).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(!another_can_write(&db));

        let link = dir.path().join("link");
        std::os::unix::fs::symlink(own("-shm"), &link).unwrap();
        for path in [own(""), own("-wal"), own("-shm"), link.clone()] {
            assert!(is_ledger(&path));
            for refused in [
                read(&path).map(drop),
                read_to_string(&path).map(drop),
                write(&path, "x"),
                apart(&path),
                // the link was turned round after it was looked at
                unless_ledger(File::open(&path).unwrap()).map(drop),
            ] {
                let why = refused.unwrap_err().to_string();
                assert!(why.contains("theseus --db"), "{why}");
            }
        }
        // not there, and still nobody else's to make
        assert!(!own("-journal").exists() && !is_ledger(&own("-journal")));
        assert!(apart(&own("-journal")).is_err());
        assert!(!another_can_write(&db));

        let other = dir.path().join("l.db-notes");
        write(&other, "longer").unwrap();
        write(&other, "mine").unwrap();
        assert_eq!(read_to_string(&other).unwrap(), "mine");
        assert!(apart(&other).is_ok());

        // this is what all of it is for
        drop(File::open(&link).unwrap());
        assert!(another_can_write(&db));
    }
}
