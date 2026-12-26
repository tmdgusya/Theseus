//! Whether the commands of a run ran behind the shield.

use rusqlite::params;

use crate::{ExecutionId, Ledger, Result, RunId, Seq};

/// The commands of a run, or of one execution, that began while the shield was on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shields {
    /// How many ran behind it.
    pub up: usize,
    /// How many ran without it, for it could not be had.
    pub without: usize,
    /// Why the last of those did.
    pub why: Option<String>,
}

impl Shields {
    /// Nothing is on record: the shield was off, or no command ran.
    pub fn is_empty(&self) -> bool {
        self.up + self.without == 0
    }
}

impl Ledger {
    /// The command of this call is about to begin behind the shield, or without it for the reason
    /// `without`.
    pub fn record_shield(&self, id: ExecutionId, seq: Seq, without: Option<&str>) -> Result<()> {
        let tx = self.write()?;
        tx.execute(
            "INSERT INTO command_shields (execution_id, seq, up, why) VALUES (?1, ?2, ?3, ?4)",
            params![id.0, seq, without.is_none(), without],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn shields_of(&self, id: ExecutionId) -> Result<Shields> {
        self.shields("execution_id = ?1", id.0)
    }

    pub fn shields_of_run(&self, run: RunId) -> Result<Shields> {
        self.shields(
            "execution_id IN (SELECT execution_id FROM run_calls WHERE run_id = ?1)",
            run.0,
        )
    }

    fn shields(&self, of: &str, id: i64) -> Result<Shields> {
        Ok(self.conn.query_row(
            &format!(
                "SELECT coalesce(sum(up), 0), coalesce(sum(1 - up), 0),
                   (SELECT why FROM command_shields WHERE {of} AND up = 0 ORDER BY id DESC LIMIT 1)
                 FROM command_shields WHERE {of}"
            ),
            [id],
            |r| {
                let count = |i| r.get::<_, i64>(i).map(|n| n.max(0) as usize);
                Ok(Shields {
                    up: count(0)?,
                    without: count(1)?,
                    why: r.get(2)?,
                })
            },
        )?)
    }
}
