//! Opening the ledger while others write it (`spec/Opening.tla`).
//!
//! A commit waits for the disk, and on a busy disk that can be longer than anyone waits for the
//! write lock. So whoever opens a ledger looks first, without the lock, and takes it only when
//! there is something to write; under the lock it looks again, because another process may have
//! done the work meanwhile. [`Step`] is that protocol, and [`bring_up`] runs it on a file.

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode, Transaction, TransactionBehavior};

use crate::ground::patience;
use crate::hold::keeper;
use crate::{Error, Result};

/// How long to wait for another process to finish writing. On a disk that many builds share, a
/// single commit was seen to take eleven seconds.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// What a look at the file found, next to what this process wants there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Saw {
    Settled,
    Behind,
    /// A newer build wrote it.
    Ahead,
}

/// Where a process stands with one thing it brings up to date.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Looking,
    Waiting,
    Holding,
    /// Written under the lock, and seen by nobody else yet.
    Written,
    Passed,
    Refused,
    GaveUp,
}

impl Step {
    /// `Look`: without the lock.
    pub fn look(saw: Saw) -> Step {
        match saw {
            Saw::Settled => Step::Passed,
            Saw::Behind => Step::Waiting,
            Saw::Ahead => Step::Refused,
        }
    }

    /// `LookAgain`: under the lock.
    pub fn look_again(saw: Saw) -> Step {
        match saw {
            Saw::Settled => Step::Passed,
            Saw::Behind => Step::Written,
            Saw::Ahead => Step::Refused,
        }
    }
}

/// Brings one thing in the ledger file up to date: `look` says how it stands, and `write` puts it
/// right, in one commit. Returns what was found; after [`Saw::Behind`] it was written, and after
/// [`Saw::Ahead`] nothing was.
pub fn bring_up(
    conn: &Connection,
    look: impl Fn(&Connection) -> Result<Saw>,
    write: impl FnOnce(&Transaction<'_>) -> Result<()>,
) -> Result<Saw> {
    let saw = look(conn)?;
    if Step::look(saw) != Step::Waiting {
        return Ok(saw);
    }
    let tx = match Transaction::new_unchecked(conn, TransactionBehavior::Immediate) {
        Err(e) if is_busy(&e) => return Err(busy(conn)),
        tx => tx?,
    };
    let saw = look(&tx)?;
    if Step::look_again(saw) == Step::Written {
        write(&tx)?;
        tx.commit()?;
    }
    Ok(saw)
}

pub(crate) fn is_busy(e: &rusqlite::Error) -> bool {
    e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
}

/// The error of waiting in vain on the ledger `conn` has open.
pub(crate) fn busy(conn: &Connection) -> Error {
    Error::Busy(conn.path().and_then(|p| keeper(Path::new(p))))
}

/// A connection to the ledger file at `path` that waits its turn and commits durably, for the
/// ledger and for a crate whose own tables are there.
pub fn connect(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    crate::files::opened(path);
    // First of all: whatever follows may have to wait.
    conn.busy_timeout(patience())?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "foreign_keys", true)?;
    Ok(conn)
}

/// Turns WAL on, which a file keeps: from then on nobody who reads waits for whoever writes.
/// SQLite does not wait its turn for this change, so when several processes create one ledger
/// they try until it is done.
pub(crate) fn use_wal(conn: &Connection) -> Result<()> {
    let until = Instant::now() + patience();
    loop {
        let turned = conn
            .pragma_query_value(None, "journal_mode", |r| r.get::<_, String>(0))
            .and_then(|mode| match mode.as_str() {
                "wal" => Ok(()),
                _ => conn.pragma_update(None, "journal_mode", "WAL"),
            });
        match turned {
            Err(e) if is_busy(&e) && Instant::now() < until => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) if is_busy(&e) => return Err(busy(conn)),
            turned => return Ok(turned?),
        }
    }
}

/// Brings the tables of a crate up to date with `schema`, whose statements are idempotent:
/// `CREATE … IF NOT EXISTS`, and `DROP TRIGGER IF EXISTS` before a trigger that is made anew.
/// The ledger comes first: such tables refer to its rows.
pub fn bring_up_tables(conn: &Connection, schema: &str) -> Result<()> {
    let wanted = objects(&{
        let blank = Connection::open_in_memory()?;
        blank.execute_batch(schema)?;
        blank
    })?;
    bring_up(
        conn,
        |conn| {
            let there = objects(conn)?;
            let settled = wanted.iter().all(|w| {
                // What the schema only creates when it is missing stays as it is; a trigger that
                // it makes anew has to be the one it makes.
                let anew = schema.contains(&format!("DROP TRIGGER IF EXISTS {};", w.name));
                there
                    .iter()
                    .any(|t| t.kind == w.kind && t.name == w.name && (!anew || t.sql == w.sql))
            });
            Ok(if settled { Saw::Settled } else { Saw::Behind })
        },
        |tx| Ok(tx.execute_batch(schema)?),
    )?;
    Ok(())
}

struct Object {
    kind: String,
    name: String,
    sql: String,
}

/// What the schema of `conn` made. SQLite's own tables and indexes have no SQL, or its prefix.
fn objects(conn: &Connection) -> Result<Vec<Object>> {
    let mut stmt = conn.prepare(
        "SELECT type, name, sql FROM sqlite_master
         WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite~_%' ESCAPE '~'",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Object {
            kind: r.get(0)?,
            name: r.get(1)?,
            sql: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
