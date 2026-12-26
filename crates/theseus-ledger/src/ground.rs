//! When the ledger's file will not take a word: why, in plain ones, and whether it would now.

use std::cell::Cell;
use std::fmt;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OpenFlags};
use theseus_lang::Lang;

use crate::opening::PATIENCE;
use crate::{Error, Result};

thread_local! {
    static WAITS: Cell<Duration> = const { Cell::new(PATIENCE) };
}

/// How long this thread waits for whoever else has the ledger file.
pub fn patience() -> Duration {
    WAITS.get()
}

/// This thread has a screen to draw: it waits for the ledger file a moment only, and says so when
/// that was not enough.
pub fn be_brief() {
    WAITS.set(Duration::from_secs(1));
}

/// Why nothing can be written, or read, where the ledger is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Somebody else has the file and does not let go of it.
    Held,
    ReadOnly,
    Full,
    /// There is no such file, or no way to it.
    Gone,
}

impl Refusal {
    pub fn said(self, lang: Lang) -> &'static str {
        let t = &lang.records;
        match self {
            Refusal::Held => t.held,
            Refusal::ReadOnly => t.read_only,
            Refusal::Full => t.full,
            Refusal::Gone => t.no_file,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.said(Lang::En))
    }
}

impl Error {
    /// What the ledger's file has against it; `None`: the trouble is another.
    pub fn refusal(&self) -> Option<Refusal> {
        let e = match self {
            Error::Sqlite(e) => e,
            Error::Busy(_) => return Some(Refusal::Held),
            Error::Missing(_) | Error::Told(_) | Error::Invalid(_) => return None,
        };
        Some(match e.sqlite_error_code()? {
            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => Refusal::Held,
            ErrorCode::ReadOnly => Refusal::ReadOnly,
            ErrorCode::DiskFull => Refusal::Full,
            ErrorCode::CannotOpen => Refusal::Gone,
            _ => return None,
        })
    }
}

/// Whether the ledger at `path` would take a word now. Waits for nobody and writes nothing: it
/// takes the write lock and gives it back.
pub fn try_write(path: &Path) -> Result<()> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)?;
    crate::files::opened(path);
    conn.busy_timeout(Duration::ZERO)?;
    // SQLite opens a file it may not write for reading, and lets it be locked
    if conn.is_readonly("main")? {
        let e = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_READONLY);
        return Err(rusqlite::Error::SqliteFailure(e, None).into());
    }
    conn.execute_batch("BEGIN IMMEDIATE; ROLLBACK")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Ledger;

    #[test]
    fn a_held_ledger_is_read_at_once_and_says_who_is_in_the_way() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ledger.db");
        let gone = try_write(&path).unwrap_err();
        assert_eq!(gone.refusal(), Some(Refusal::Gone));
        drop(Ledger::open(&path).unwrap());
        try_write(&path).unwrap();

        let other = Connection::open(&path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        let held = try_write(&path).unwrap_err();
        assert_eq!(held.refusal(), Some(Refusal::Held));
        assert_eq!(
            held.to_string(),
            "ledger: another program is using it and does not let go of it"
        );
        // to open it and to read takes no turn at writing
        let from = std::time::Instant::now();
        let l = Ledger::open(&path).unwrap();
        assert_eq!(l.conversation().unwrap(), None);
        assert!(from.elapsed() < Duration::from_secs(5));
        other.execute_batch("ROLLBACK").unwrap();
        try_write(&path).unwrap();
    }

    #[test]
    fn a_ledger_opened_without_a_turn_at_writing_still_minds_its_references() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ledger.db");
        for _ in 0..2 {
            let l = Ledger::open(&path).unwrap();
            let on = |r: &rusqlite::Row<'_>| r.get::<_, bool>(0);
            assert!(l.conn.query_row("PRAGMA foreign_keys", [], on).unwrap());
        }
    }

    /// What has something to write waits for whoever writes: a moment only where a screen has to
    /// be drawn, and it says that the ledger is held. The wait is each thread's own.
    #[test]
    fn a_thread_with_a_screen_gives_up_soon_on_a_ledger_that_is_held() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ledger.db");
        let other = Connection::open(&path).unwrap();
        other.pragma_update(None, "journal_mode", "WAL").unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        let (took, why) = std::thread::spawn(move || {
            be_brief();
            let from = std::time::Instant::now();
            let why = Ledger::open(&path).err().and_then(|e| e.refusal());
            (from.elapsed(), why)
        })
        .join()
        .unwrap();
        assert_eq!(why, Some(Refusal::Held));
        assert!(took < PATIENCE / 2, "{took:?}");
        assert_eq!(patience(), PATIENCE);
    }
}
