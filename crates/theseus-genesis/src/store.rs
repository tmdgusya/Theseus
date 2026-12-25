//! The `genesis_events` table, in the ledger file, on a connection of its own.

use std::path::Path;

use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use theseus_ledger::Ledger;

use crate::machine::{Event, Genesis, Stage};
use crate::{Error, Result};

const SCHEMA: &str = include_str!("schema.sql");

pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens the ledger at `path`, creating it if need be, and the table in it.
    pub fn open(path: &Path) -> Result<Store> {
        drop(Ledger::open(path)?);
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.execute_batch(SCHEMA)?;
        Ok(Store { conn })
    }

    /// Where Genesis stands; `None` before a goal was stated, and once it was dropped.
    pub fn load(&self) -> Result<Option<Genesis>> {
        Ok(fold(&self.conn)?.filter(|g| g.stage != Stage::Dropped))
    }

    /// Appends `event` if the state it meets takes it. Two processes that append at once are put
    /// in order by the write lock, so the second meets what the first left.
    pub fn append(&self, event: &Event) -> Result<Genesis> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let at: String = tx.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')", [], |r| {
            r.get(0)
        })?;
        let after = Genesis::apply(fold(&tx)?.as_ref(), event, &at)?;
        tx.execute(
            "INSERT INTO genesis_events (event, at) VALUES (?1, ?2)",
            params![serde_json::to_string(event)?, at],
        )?;
        tx.commit()?;
        Ok(after)
    }
}

/// Where Genesis stands in the ledger `conn` reads; `None` when no goal stands in it.
pub fn recall(conn: &Connection) -> Option<Genesis> {
    fold(conn).ok()?.filter(|g| g.stage != Stage::Dropped)
}

fn fold(conn: &Connection) -> Result<Option<Genesis>> {
    let mut stmt = conn.prepare_cached("SELECT id, event, at FROM genesis_events ORDER BY id")?;
    let mut rows = stmt.query([])?;
    let mut g = None;
    while let Some(row) = rows.next()? {
        let (id, event, at): (i64, String, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let event: Event = serde_json::from_str(&event)?;
        let after = Genesis::apply(g.as_ref(), &event, &at)
            .map_err(|e| Error::Other(format!("genesis event {id} does not follow: {e}")))?;
        g = Some(after);
    }
    Ok(g)
}
