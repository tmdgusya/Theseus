//! The dream's own tables, in the ledger's SQLite file. Created by an idempotent migration
//! (`CREATE … IF NOT EXISTS dream_*`); the ledger's schema and its version are left alone.
//!
//! Everything a dream leaves is append-only by trigger, like the ledger. The one mutable row,
//! `dream_state`, holds the dream in progress and the `/dream off` switch. Whether a dream waits
//! to be applied, and the plank bit, are derived from the records rather than stored twice.
//! `dream_orders` is how `theseus dream now|off|on` reaches a keeper in another process: an
//! order is written once and taken once, with what came of it.

use std::path::Path;

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_ledger::{ExecutionId, RunId, TaskId};

use crate::DreamError;
use crate::keeper::Order;
use crate::spec::Phase;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS dream_state (
  id      INTEGER PRIMARY KEY CHECK (id = 1),
  off     INTEGER NOT NULL DEFAULT 0 CHECK (off IN (0, 1)),
  current TEXT CHECK (current IS NULL OR json_valid(current))
);
INSERT OR IGNORE INTO dream_state (id) VALUES (1);

CREATE TABLE IF NOT EXISTS dream_records (
  run_id  INTEGER PRIMARY KEY REFERENCES runs (id),
  woke_at TEXT NOT NULL,
  record  TEXT NOT NULL CHECK (json_valid(record))
);
CREATE TRIGGER IF NOT EXISTS dream_records_no_update BEFORE UPDATE ON dream_records
BEGIN SELECT RAISE(ABORT, 'dream_records: append-only'); END;
CREATE TRIGGER IF NOT EXISTS dream_records_no_delete BEFORE DELETE ON dream_records
BEGIN SELECT RAISE(ABORT, 'dream_records: append-only'); END;

CREATE TABLE IF NOT EXISTS dream_digested (
  execution_id INTEGER PRIMARY KEY REFERENCES executions (id),
  run_id       INTEGER NOT NULL REFERENCES runs (id)
);
CREATE TRIGGER IF NOT EXISTS dream_digested_no_update BEFORE UPDATE ON dream_digested
BEGIN SELECT RAISE(ABORT, 'dream_digested: append-only'); END;
CREATE TRIGGER IF NOT EXISTS dream_digested_no_delete BEFORE DELETE ON dream_digested
BEGIN SELECT RAISE(ABORT, 'dream_digested: append-only'); END;

CREATE TABLE IF NOT EXISTS dream_procedures (
  run_id    INTEGER NOT NULL REFERENCES runs (id),
  shape     TEXT NOT NULL,
  candidate TEXT NOT NULL CHECK (json_valid(candidate)),
  PRIMARY KEY (run_id, shape)
);
CREATE TRIGGER IF NOT EXISTS dream_procedures_no_update BEFORE UPDATE ON dream_procedures
BEGIN SELECT RAISE(ABORT, 'dream_procedures: append-only'); END;
CREATE TRIGGER IF NOT EXISTS dream_procedures_no_delete BEFORE DELETE ON dream_procedures
BEGIN SELECT RAISE(ABORT, 'dream_procedures: append-only'); END;

CREATE TABLE IF NOT EXISTS dream_briefings (
  run_id   INTEGER NOT NULL REFERENCES runs (id),
  task_id  INTEGER NOT NULL REFERENCES tasks (id),
  briefing TEXT NOT NULL CHECK (json_valid(briefing)),
  PRIMARY KEY (run_id, task_id)
);
CREATE TRIGGER IF NOT EXISTS dream_briefings_no_update BEFORE UPDATE ON dream_briefings
BEGIN SELECT RAISE(ABORT, 'dream_briefings: append-only'); END;
CREATE TRIGGER IF NOT EXISTS dream_briefings_no_delete BEFORE DELETE ON dream_briefings
BEGIN SELECT RAISE(ABORT, 'dream_briefings: append-only'); END;

CREATE TABLE IF NOT EXISTS dream_orders (
  id       INTEGER PRIMARY KEY,
  at       TEXT NOT NULL,
  kind     TEXT NOT NULL CHECK (kind IN ('now', 'off', 'on')),
  by       TEXT NOT NULL,
  taken_at TEXT,
  said     TEXT
);
CREATE TRIGGER IF NOT EXISTS dream_orders_taken_once BEFORE UPDATE ON dream_orders
WHEN OLD.taken_at IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'dream_orders: an order is taken once'); END;
CREATE TRIGGER IF NOT EXISTS dream_orders_no_delete BEFORE DELETE ON dream_orders
BEGIN SELECT RAISE(ABORT, 'dream_orders: append-only'); END;

CREATE TABLE IF NOT EXISTS dream_applies (
  run_id     INTEGER PRIMARY KEY REFERENCES dream_records (run_id),
  applied_at TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS dream_applies_no_update BEFORE UPDATE ON dream_applies
BEGIN SELECT RAISE(ABORT, 'dream_applies: append-only'); END;
CREATE TRIGGER IF NOT EXISTS dream_applies_no_delete BEFORE DELETE ON dream_applies
BEGIN SELECT RAISE(ABORT, 'dream_applies: append-only'); END;
";

/// The ledger's time format, so dream times compare with `executions.ended_at` as text.
pub fn stamp(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// How a dream ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Every phase ran to the end.
    Complete,
    /// Something was cut; [`DreamRecord::cut`] says what and why.
    Cut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CutReason {
    /// The sleep's budget ran out.
    Budget,
    /// `/dream off` while dreaming.
    Off,
    /// The Canon refused the change, or it needs the sovereign.
    Refused,
    /// The model failed.
    Failed,
}

/// Something a dream did not do. Deferred work is digested by a later sleep.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    pub phase: Phase,
    pub what: String,
    pub reason: CutReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sailor {
    User,
    Crew,
}

/// The dream gave way to the user or a Crew.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Yield {
    pub at: String,
    pub phase: Phase,
    pub to: Sailor,
}

/// One phase that ran: its execution, what it cost, and what it says it did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhaseRecord {
    pub phase: Phase,
    pub execution: ExecutionId,
    pub role: String,
    pub cost: u64,
    pub summary: Value,
}

/// A finished dream. Written once, when Theseus wakes; never changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DreamRecord {
    /// The dream's Run (origin `dream`, under the standing Task); also the dream's id.
    pub run: RunId,
    pub task: TaskId,
    /// Waking experience that ended by then was this dream's to digest.
    pub window_to: String,
    pub fell_asleep_at: String,
    pub woke_at: String,
    pub spent: u64,
    pub cap: u64,
    /// The waking executions this dream digested.
    pub digested: Vec<ExecutionId>,
    pub outcome: Outcome,
    pub cut: Vec<Cut>,
    pub phases: Vec<PhaseRecord>,
    pub yields: Vec<Yield>,
}

/// The dream in progress, kept across yields and restarts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Current {
    pub run: RunId,
    pub task: TaskId,
    pub window_to: String,
    pub fell_asleep_at: String,
    pub cap: u64,
    /// The scheduler's `phase` and `spent`, saved with each `DreamStep`.
    pub phase: Phase,
    pub spent: u64,
    /// Phases a jump to the report skipped.
    pub cut: Vec<Cut>,
    pub yields: Vec<Yield>,
}

pub struct Store {
    conn: Connection,
}

fn json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, DreamError> {
    Ok(serde_json::from_str(text)?)
}

impl Store {
    /// Opens the dream tables in the ledger file at `path`, creating them if needed. Open the
    /// ledger first: the tables refer to its rows.
    pub fn open(path: &Path) -> Result<Store, DreamError> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.execute_batch(&format!("BEGIN IMMEDIATE;{SCHEMA}COMMIT;"))?;
        Ok(Store { conn })
    }

    pub fn off(&self) -> Result<bool, DreamError> {
        Ok(self
            .conn
            .query_row("SELECT off FROM dream_state WHERE id = 1", [], |r| r.get(0))?)
    }

    pub(crate) fn set_off(&self, off: bool) -> Result<(), DreamError> {
        self.conn
            .execute("UPDATE dream_state SET off = ?1 WHERE id = 1", [off])?;
        Ok(())
    }

    /// Leaves `/dream <order>` for the keeper of this ledger, wherever it runs; `by` says who
    /// gave it. Returns the order's id.
    pub fn order(&self, order: Order, by: &str) -> Result<i64, DreamError> {
        self.conn.execute(
            "INSERT INTO dream_orders (at, kind, by) VALUES (?1, ?2, ?3)",
            params![stamp(Utc::now()), order.as_str(), by],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// The orders no keeper has taken yet, oldest first.
    pub fn orders(&self) -> Result<Vec<(i64, Order)>, DreamError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, kind FROM dream_orders WHERE taken_at IS NULL ORDER BY id")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        rows.map(|r| {
            let (id, kind) = r?;
            Ok((id, kind.parse().map_err(DreamError::Parse)?))
        })
        .collect()
    }

    /// The keeper took order `id`, and `said` what came of it. A `/dream off` or `/dream on`
    /// writes its switch in the same transaction, so whoever reads the answer reads the switch.
    pub fn took(&mut self, id: i64, order: Order, said: &str) -> Result<(), DreamError> {
        let tx = self.conn.transaction()?;
        match order {
            Order::Off => tx.execute("UPDATE dream_state SET off = 1 WHERE id = 1", [])?,
            Order::On => tx.execute("UPDATE dream_state SET off = 0 WHERE id = 1", [])?,
            Order::Now => 0,
        };
        tx.execute(
            "UPDATE dream_orders SET taken_at = ?2, said = ?3 WHERE id = ?1 AND taken_at IS NULL",
            params![id, stamp(Utc::now()), said],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// What the keeper said of order `id`, once it took it.
    pub fn said(&self, id: i64) -> Result<Option<String>, DreamError> {
        Ok(self
            .conn
            .query_row("SELECT said FROM dream_orders WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .flatten())
    }

    pub(crate) fn current(&self) -> Result<Option<Current>, DreamError> {
        let text: Option<String> =
            self.conn
                .query_row("SELECT current FROM dream_state WHERE id = 1", [], |r| {
                    r.get(0)
                })?;
        text.as_deref().map(json).transpose()
    }

    pub(crate) fn save_current(&self, current: &Current) -> Result<(), DreamError> {
        self.conn.execute(
            "UPDATE dream_state SET current = ?1 WHERE id = 1",
            [serde_json::to_string(current)?],
        )?;
        Ok(())
    }

    /// `Wake`, as stored: the record goes in and the dream in progress is cleared, together.
    pub(crate) fn wake(&mut self, record: &DreamRecord) -> Result<(), DreamError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO dream_records (run_id, woke_at, record) VALUES (?1, ?2, ?3)",
            params![record.run.0, record.woke_at, serde_json::to_string(record)?],
        )?;
        tx.execute("UPDATE dream_state SET current = NULL WHERE id = 1", [])?;
        tx.commit()?;
        Ok(())
    }

    /// Every finished dream, oldest first.
    pub fn records(&self) -> Result<Vec<DreamRecord>, DreamError> {
        let mut stmt = self
            .conn
            .prepare("SELECT record FROM dream_records ORDER BY woke_at, run_id")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|r| json(&r?)).collect()
    }

    pub fn record(&self, run: RunId) -> Result<Option<DreamRecord>, DreamError> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT record FROM dream_records WHERE run_id = ?1",
                [run.0],
                |r| r.get(0),
            )
            .optional()?;
        text.as_deref().map(json).transpose()
    }

    /// When the last dream woke.
    pub fn last_wake(&self) -> Result<Option<String>, DreamError> {
        Ok(self
            .conn
            .query_row("SELECT max(woke_at) FROM dream_records", [], |r| r.get(0))?)
    }

    /// The finished dream whose changes wait to be applied (the spec's `staged`), if any.
    pub fn staged(&self) -> Result<Option<RunId>, DreamError> {
        Ok(self
            .conn
            .query_row(
                "SELECT run_id FROM dream_records
                 WHERE run_id NOT IN (SELECT run_id FROM dream_applies)
                 ORDER BY woke_at DESC, run_id DESC LIMIT 1",
                [],
                |r| r.get(0).map(RunId),
            )
            .optional()?)
    }

    /// How many dreams have been applied: the spec's `plank` is its parity.
    pub fn applied_count(&self) -> Result<u64, DreamError> {
        Ok(self
            .conn
            .query_row("SELECT count(*) FROM dream_applies", [], |r| r.get(0))?)
    }

    pub(crate) fn applied(&self, run: RunId, at: &str) -> Result<(), DreamError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO dream_applies (run_id, applied_at) VALUES (?1, ?2)",
            params![run.0, at],
        )?;
        Ok(())
    }

    pub(crate) fn digest(&self, run: RunId, executions: &[ExecutionId]) -> Result<(), DreamError> {
        for e in executions {
            self.conn.execute(
                "INSERT OR IGNORE INTO dream_digested (execution_id, run_id) VALUES (?1, ?2)",
                params![e.0, run.0],
            )?;
        }
        Ok(())
    }

    /// The waking executions `run` digested.
    pub fn digested_by(&self, run: RunId) -> Result<Vec<ExecutionId>, DreamError> {
        let mut stmt = self.conn.prepare(
            "SELECT execution_id FROM dream_digested WHERE run_id = ?1 ORDER BY execution_id",
        )?;
        let rows = stmt.query_map([run.0], |r| r.get(0).map(ExecutionId))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn put_procedure(
        &self,
        run: RunId,
        shape: &str,
        candidate: &Value,
    ) -> Result<(), DreamError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO dream_procedures (run_id, shape, candidate) VALUES (?1, ?2, ?3)",
            params![run.0, shape, candidate.to_string()],
        )?;
        Ok(())
    }

    /// The procedure candidates `run` staged for Rehearse and the self-improvement gate.
    pub fn procedures(&self, run: RunId) -> Result<Vec<Value>, DreamError> {
        let mut stmt = self
            .conn
            .prepare("SELECT candidate FROM dream_procedures WHERE run_id = ?1 ORDER BY rowid")?;
        let rows = stmt.query_map([run.0], |r| r.get::<_, String>(0))?;
        rows.map(|r| json(&r?)).collect()
    }

    pub(crate) fn put_briefing(
        &self,
        run: RunId,
        task: TaskId,
        briefing: &Value,
    ) -> Result<(), DreamError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO dream_briefings (run_id, task_id, briefing) VALUES (?1, ?2, ?3)",
            params![run.0, task.0, briefing.to_string()],
        )?;
        Ok(())
    }

    /// The briefing a dream prepared for `task`, from the latest applied dream that briefed it.
    /// A dream's briefings go live when it is applied, never while anyone sails.
    pub fn briefing(&self, task: TaskId) -> Result<Option<Value>, DreamError> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT b.briefing FROM dream_briefings b JOIN dream_applies a ON a.run_id = b.run_id
                 WHERE b.task_id = ?1 ORDER BY a.applied_at DESC, b.run_id DESC LIMIT 1",
                [task.0],
                |r| r.get(0),
            )
            .optional()?;
        text.as_deref().map(json).transpose()
    }

    /// Every briefing `run` prepared, staged or applied.
    pub fn briefings(&self, run: RunId) -> Result<Vec<(TaskId, Value)>, DreamError> {
        let mut stmt = self.conn.prepare(
            "SELECT task_id, briefing FROM dream_briefings WHERE run_id = ?1 ORDER BY task_id",
        )?;
        let rows = stmt.query_map([run.0], |r| Ok((TaskId(r.get(0)?), r.get::<_, String>(1)?)))?;
        rows.map(|r| {
            let (task, text) = r?;
            Ok((task, json(&text)?))
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answered_switch_order_is_already_in_force() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("ledger.db")).unwrap();
        let off = store.order(Order::Off, "test").unwrap();
        store.took(off, Order::Off, "dreaming is off").unwrap();
        assert_eq!(store.said(off).unwrap().as_deref(), Some("dreaming is off"));
        assert!(store.off().unwrap());
        let on = store.order(Order::On, "test").unwrap();
        store.took(on, Order::On, "dreaming is on").unwrap();
        assert!(!store.off().unwrap());
    }
}
