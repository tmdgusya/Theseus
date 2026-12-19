//! The ledger: everything Theseus remembers about executions, in SQLite.
//!
//! Every method commits before it returns, so a caller that performs an effect after a write
//! knows the write is durable (WAL, `synchronous = FULL`). Append-only rules live in the schema
//! as triggers.

mod types;

use std::fmt;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub use types::*;

const SCHEMA: &str = include_str!("schema.sql");
const SCHEMA_VERSION: i64 = 1;

#[derive(Debug)]
pub enum Error {
    Sqlite(rusqlite::Error),
    /// A row the caller named does not exist, or is in a state that forbids the operation.
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Sqlite(e) => write!(f, "ledger: {e}"),
            Error::Invalid(m) => write!(f, "ledger: {m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Sqlite(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Invalid(format!("bad JSON in ledger: {e}"))
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Hex SHA-256: `code_hash`, `args_hash`.
pub fn content_hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub struct Ledger {
    conn: Connection,
}

impl Ledger {
    pub fn open(path: &Path) -> Result<Ledger> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        match version {
            0 => {
                let tx = conn.unchecked_transaction()?;
                tx.execute_batch(SCHEMA)?;
                tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
                tx.commit()?;
            }
            SCHEMA_VERSION => {}
            v => return Err(Error::Invalid(format!("unknown schema version {v}"))),
        }
        Ok(Ledger { conn })
    }

    // ── executions ──────────────────────────────────────────────────────────────

    pub fn create_execution(&self, new: &NewExecution) -> Result<ExecutionId> {
        self.conn.execute(
            "INSERT INTO executions (run_id, code, code_hash, status, origin, plank_set, role, model)
             VALUES (?1, ?2, ?3, 'running', ?4, ?5, ?6, ?7)",
            params![
                new.run_id,
                new.code,
                content_hash(new.code.as_bytes()),
                new.origin.as_str(),
                serde_json::to_string(&new.plank_set)?,
                new.role,
                new.model,
            ],
        )?;
        Ok(ExecutionId(self.conn.last_insert_rowid()))
    }

    pub fn execution(&self, id: ExecutionId) -> Result<Execution> {
        self.conn
            .query_row(
                "SELECT id, run_id, code, code_hash, status, origin, plank_set, role, model,
                        started_at, ended_at, outcome
                 FROM executions WHERE id = ?1",
                [id.0],
                |row| Ok(execution_row(row)),
            )
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("no {id}")))?
    }

    /// Executions to (re)run: crashed mid-pass, or parked and since answered.
    pub fn resumable(&self) -> Result<Vec<ExecutionId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM executions WHERE status = 'running' ORDER BY id")?;
        let ids = stmt
            .query_map([], |r| r.get(0).map(ExecutionId))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    /// Ends an execution. `status` must be terminal.
    pub fn finish(&self, id: ExecutionId, status: Status, outcome: &Value) -> Result<()> {
        if matches!(status, Status::Running | Status::Parked) {
            return Err(Error::Invalid(format!("{status} is not a final status")));
        }
        let n = self.conn.execute(
            "UPDATE executions SET status = ?2, outcome = ?3,
                    ended_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1 AND status = 'running'",
            params![id.0, status.as_str(), outcome.to_string()],
        )?;
        expect_one(n, || format!("{id} is not running"))
    }

    // ── journal ─────────────────────────────────────────────────────────────────

    pub fn journal(&self, id: ExecutionId) -> Result<Vec<JournalEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, fn, args_hash, grade, state, result, at FROM journal
             WHERE execution_id = ?1 ORDER BY seq",
        )?;
        let rows = stmt.query_map([id.0], |row| Ok(journal_row(row)))?;
        rows.map(|r| r?).collect()
    }

    pub fn journal_entry(&self, id: ExecutionId, seq: Seq) -> Result<Option<JournalEntry>> {
        self.conn
            .query_row(
                "SELECT seq, fn, args_hash, grade, state, result, at FROM journal
                 WHERE execution_id = ?1 AND seq = ?2",
                params![id.0, seq],
                |row| Ok(journal_row(row)),
            )
            .optional()?
            .transpose()
    }

    pub fn commit_intent(
        &self,
        id: ExecutionId,
        seq: Seq,
        key: &CallKey,
        grade: Grade,
    ) -> Result<()> {
        insert_intent(&self.conn, id, seq, key, grade)
    }

    /// Completes an intent with its result.
    pub fn commit_done(&self, id: ExecutionId, seq: Seq, result: &Value) -> Result<()> {
        complete(&self.conn, id, seq, result)
    }

    /// Records a call that was decided without an effect (a policy denial): done from the start.
    pub fn commit_settled(
        &self,
        id: ExecutionId,
        seq: Seq,
        key: &CallKey,
        grade: Grade,
        result: &Value,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO journal (execution_id, seq, fn, args_hash, grade, state, result)
             VALUES (?1, ?2, ?3, ?4, ?5, 'done', ?6)",
            params![
                id.0,
                seq,
                key.name,
                key.args_hash,
                grade.as_str(),
                result.to_string()
            ],
        )?;
        Ok(())
    }

    // ── petitions ───────────────────────────────────────────────────────────────

    /// Opens a petition for call `seq` and parks the execution, in one transaction. With
    /// `intent`, the call's journal intent commits in the same transaction (a `park`-grade call);
    /// without, the call has not been journaled (a policy asked before letting it run).
    pub fn park(
        &self,
        id: ExecutionId,
        seq: Seq,
        question: &str,
        intent: Option<(&CallKey, Grade)>,
    ) -> Result<PetitionId> {
        let tx = self.conn.unchecked_transaction()?;
        if let Some((key, grade)) = intent {
            insert_intent(&tx, id, seq, key, grade)?;
        }
        tx.execute(
            "INSERT INTO petitions (execution_id, seq, question) VALUES (?1, ?2, ?3)",
            params![id.0, seq, question],
        )?;
        let petition = PetitionId(tx.last_insert_rowid());
        let n = tx.execute(
            "UPDATE executions SET status = 'parked' WHERE id = ?1 AND status = 'running'",
            [id.0],
        )?;
        expect_one(n, || format!("{id} is not running"))?;
        tx.commit()?;
        Ok(petition)
    }

    /// The sovereign answers. In one transaction: the answer is recorded; if the petition is a
    /// `park` call's, the call's journal entry completes with `result`; the execution becomes
    /// resumable.
    pub fn answer(&self, petition: PetitionId, answer: &str, result: &Value) -> Result<Petition> {
        let conn_tx = self.conn.unchecked_transaction()?;
        let p = petition_by_id(&conn_tx, petition)?;
        if p.answer.is_some() {
            return Err(Error::Invalid(format!("{petition} is already answered")));
        }
        conn_tx.execute(
            "UPDATE petitions SET answer = ?2, answered_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1",
            params![petition.0, answer],
        )?;
        let parked_call = conn_tx
            .query_row(
                "SELECT grade FROM journal WHERE execution_id = ?1 AND seq = ?2 AND state = 'intent'",
                params![p.execution.0, p.seq],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        if parked_call.as_deref() == Some(Grade::Park.as_str()) {
            complete(&conn_tx, p.execution, p.seq, result)?;
        }
        let n = conn_tx.execute(
            "UPDATE executions SET status = 'running' WHERE id = ?1 AND status = 'parked'",
            [p.execution.0],
        )?;
        expect_one(n, || format!("{} is not parked", p.execution))?;
        let answered = petition_by_id(&conn_tx, petition)?;
        conn_tx.commit()?;
        Ok(answered)
    }

    pub fn petition_at(&self, id: ExecutionId, seq: Seq) -> Result<Option<Petition>> {
        self.conn
            .query_row(
                "SELECT id, execution_id, seq, question, answer, answered_at FROM petitions
                 WHERE execution_id = ?1 AND seq = ?2",
                params![id.0, seq],
                petition_row,
            )
            .optional()
            .map_err(Error::from)
    }

    // ── memo ────────────────────────────────────────────────────────────────────

    pub fn memo_get(&self, key: &str) -> Result<Option<Value>> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM memo WHERE key = ?1 ORDER BY rowid DESC LIMIT 1",
                [key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(text.map(|t| serde_json::from_str(&t)).transpose()?)
    }

    /// Idempotent per `(id, seq)`: a repeated call keeps the first write.
    pub fn memo_set(&self, key: &str, value: &Value, id: ExecutionId, seq: Seq) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO memo (key, value, execution_id, seq) VALUES (?1, ?2, ?3, ?4)",
            params![key, value.to_string(), id.0, seq],
        )?;
        Ok(())
    }

    // ── logbook ─────────────────────────────────────────────────────────────────

    /// Idempotent per `(execution, seq)`: a repeated call returns the first entry's id.
    pub fn append_log(&self, e: &NewLogEntry) -> Result<EntryId> {
        let cites = serde_json::to_string(&e.cites)?;
        self.conn.execute(
            "INSERT OR IGNORE INTO logbook (watch, kind, text, cites, signer, dream, corrects, execution_id, seq)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![e.watch, e.kind, e.text, cites, e.signer, e.dream, e.corrects.map(|c| c.0), e.execution.0, e.seq],
        )?;
        let id = self.conn.query_row(
            "SELECT id FROM logbook WHERE execution_id = ?1 AND seq = ?2",
            params![e.execution.0, e.seq],
            |r| r.get(0),
        )?;
        Ok(EntryId(id))
    }

    pub fn log_entry(&self, id: EntryId) -> Result<Option<LogEntry>> {
        self.conn
            .query_row(
                "SELECT id, at, watch, kind, text, cites, signer, dream, corrects FROM logbook WHERE id = ?1",
                [id.0],
                |row| {
                    Ok((|| -> Result<LogEntry> {
                        Ok(LogEntry {
                            id: EntryId(row.get(0)?),
                            at: row.get(1)?,
                            watch: row.get(2)?,
                            kind: row.get(3)?,
                            text: row.get(4)?,
                            cites: serde_json::from_str(&row.get::<_, String>(5)?)?,
                            signer: row.get(6)?,
                            dream: row.get(7)?,
                            corrects: row.get::<_, Option<i64>>(8)?.map(EntryId),
                        })
                    })())
                },
            )
            .optional()?
            .transpose()
    }

    /// The origin of the execution a ref points into, or `None` if the ref points at nothing.
    pub fn origin_of(&self, r: &Ref) -> Result<Option<Origin>> {
        let (sql, a, b) = match *r {
            Ref::Exec(id) => (
                "SELECT origin FROM executions WHERE id = ?1 AND ?2 = 0",
                id.0,
                0,
            ),
            Ref::Call(id, seq) => (
                "SELECT e.origin FROM journal j JOIN executions e ON e.id = j.execution_id
                 WHERE j.execution_id = ?1 AND j.seq = ?2",
                id.0,
                i64::from(seq),
            ),
            Ref::Petition(id) => (
                "SELECT e.origin FROM petitions p JOIN executions e ON e.id = p.execution_id
                 WHERE p.id = ?1 AND ?2 = 0",
                id.0,
                0,
            ),
        };
        let origin: Option<String> = self
            .conn
            .query_row(sql, params![a, b], |r| r.get(0))
            .optional()?;
        origin
            .map(|o| o.parse().map_err(Error::Invalid))
            .transpose()
    }
}

fn expect_one(n: usize, err: impl FnOnce() -> String) -> Result<()> {
    if n == 1 {
        Ok(())
    } else {
        Err(Error::Invalid(err()))
    }
}

fn insert_intent(
    conn: &Connection,
    id: ExecutionId,
    seq: Seq,
    key: &CallKey,
    grade: Grade,
) -> Result<()> {
    conn.execute(
        "INSERT INTO journal (execution_id, seq, fn, args_hash, grade, state) VALUES (?1, ?2, ?3, ?4, ?5, 'intent')",
        params![id.0, seq, key.name, key.args_hash, grade.as_str()],
    )?;
    Ok(())
}

fn complete(conn: &Connection, id: ExecutionId, seq: Seq, result: &Value) -> Result<()> {
    let n = conn.execute(
        "UPDATE journal SET state = 'done', result = ?3 WHERE execution_id = ?1 AND seq = ?2",
        params![id.0, seq, result.to_string()],
    )?;
    expect_one(n, || format!("{id}#{seq} has no intent"))
}

fn petition_by_id(conn: &Connection, id: PetitionId) -> Result<Petition> {
    conn.query_row(
        "SELECT id, execution_id, seq, question, answer, answered_at FROM petitions WHERE id = ?1",
        [id.0],
        petition_row,
    )
    .optional()?
    .ok_or_else(|| Error::Invalid(format!("no {id}")))
}

fn petition_row(row: &Row) -> rusqlite::Result<Petition> {
    Ok(Petition {
        id: PetitionId(row.get(0)?),
        execution: ExecutionId(row.get(1)?),
        seq: row.get(2)?,
        question: row.get(3)?,
        answer: row.get(4)?,
        answered_at: row.get(5)?,
    })
}

fn execution_row(row: &Row) -> Result<Execution> {
    Ok(Execution {
        id: ExecutionId(row.get(0)?),
        run_id: row.get(1)?,
        code: row.get(2)?,
        code_hash: row.get(3)?,
        status: row.get::<_, String>(4)?.parse().map_err(Error::Invalid)?,
        origin: row.get::<_, String>(5)?.parse().map_err(Error::Invalid)?,
        plank_set: serde_json::from_str(&row.get::<_, String>(6)?)?,
        role: row.get(7)?,
        model: row.get(8)?,
        started_at: row.get(9)?,
        ended_at: row.get(10)?,
        outcome: row
            .get::<_, Option<String>>(11)?
            .map(|o| serde_json::from_str(&o))
            .transpose()?,
    })
}

fn journal_row(row: &Row) -> Result<JournalEntry> {
    Ok(JournalEntry {
        seq: row.get(0)?,
        key: CallKey {
            name: row.get(1)?,
            args_hash: row.get(2)?,
        },
        grade: row.get::<_, String>(3)?.parse().map_err(Error::Invalid)?,
        state: row.get::<_, String>(4)?.parse().map_err(Error::Invalid)?,
        result: row
            .get::<_, Option<String>>(5)?
            .map(|r| serde_json::from_str(&r))
            .transpose()?,
        at: row.get(6)?,
    })
}
