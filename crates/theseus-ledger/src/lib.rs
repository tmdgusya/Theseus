//! The ledger: everything Theseus remembers about executions, in SQLite.
//!
//! Every method commits before it returns, so a caller that performs an effect after a write
//! knows the write is durable (WAL, `synchronous = FULL`). Append-only rules live in the schema
//! as triggers.

mod types;

use std::fmt;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub use types::*;

/// Migrations in order; a ledger at version `n` has applied the first `n`. A fresh ledger runs
/// them all, so every migration is exercised by every new ledger.
const MIGRATIONS: [&str; 2] = [include_str!("schema.sql"), include_str!("schema_v2.sql")];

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
        let applied = usize::try_from(version)
            .ok()
            .filter(|&v| v <= MIGRATIONS.len())
            .ok_or_else(|| Error::Invalid(format!("unknown schema version {version}")))?;
        if applied < MIGRATIONS.len() {
            let tx = conn.unchecked_transaction()?;
            for sql in &MIGRATIONS[applied..] {
                tx.execute_batch(sql)?;
            }
            tx.pragma_update(None, "user_version", MIGRATIONS.len() as i64)?;
            tx.commit()?;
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
        // Logbook.tla CaptainLogged: the decision reaches the logbook in the same transaction,
        // signed by the captain. No other path writes a captain entry.
        conn_tx.execute(
            "INSERT INTO logbook (watch, kind, text, cites, signer, dream)
             VALUES ('day', 'decision', ?1, ?2, ?3, 0)",
            params![
                format!(
                    "Captain's decision on {petition} ({:?}): {answer}",
                    p.question
                ),
                serde_json::to_string(&[Ref::Petition(petition)])?,
                CAPTAIN,
            ],
        )?;
        let answered = petition_by_id(&conn_tx, petition)?;
        conn_tx.commit()?;
        Ok(answered)
    }

    /// Petitions still waiting for the sovereign, oldest first.
    pub fn open_petitions(&self) -> Result<Vec<Petition>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, execution_id, seq, question, answer, answered_at FROM petitions
             WHERE answer IS NULL ORDER BY id",
        )?;
        let rows = stmt.query_map([], petition_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn petition(&self, id: PetitionId) -> Result<Petition> {
        petition_by_id(&self.conn, id)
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
            "INSERT OR IGNORE INTO logbook (watch, kind, text, template, cites, signer, dream, corrects, execution_id, seq)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![e.watch, e.kind, e.text, e.template, cites, e.signer, e.dream, e.corrects.map(|c| c.0), e.execution.0, e.seq],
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
                &format!("SELECT {LOG_COLUMNS} FROM logbook WHERE id = ?1"),
                [id.0],
                |row| Ok(log_row(row)),
            )
            .optional()?
            .transpose()
    }

    /// Logbook entries in the order they were written; with `date` (`YYYY-MM-DD`, UTC), only
    /// that day's.
    pub fn logbook(&self, date: Option<&str>) -> Result<Vec<LogEntry>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {LOG_COLUMNS} FROM logbook WHERE ?1 IS NULL OR substr(at, 1, 10) = ?1 ORDER BY id"
        ))?;
        let rows = stmt.query_map([date], |row| Ok(log_row(row)))?;
        rows.map(|r| r?).collect()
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
            // An entry carries its own dream mark, which already covers everything it cites.
            Ref::Log(id) => (
                "SELECT CASE dream WHEN 1 THEN 'dream' ELSE 'waking' END FROM logbook
                 WHERE id = ?1 AND ?2 = 0",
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

    /// The record a ref points at, as the fields a `{ref.field}` placeholder may name.
    /// `None` if the ref points at nothing.
    pub fn record(&self, r: &Ref) -> Result<Option<Value>> {
        if self.origin_of(r)?.is_none() {
            return Ok(None);
        }
        let view = match *r {
            Ref::Exec(id) => {
                let e = self.execution(id)?;
                let report = e
                    .outcome
                    .as_ref()
                    .and_then(|o| o.pointer("/completion/report"))
                    .cloned();
                json!({
                    "id": id.to_string(),
                    "status": e.status.as_str(),
                    "origin": e.origin.as_str(),
                    "role": e.role,
                    "model": e.model,
                    "run": e.run_id,
                    "started_at": e.started_at,
                    "ended_at": e.ended_at,
                    "code_hash": e.code_hash,
                    "plank_set": e.plank_set,
                    "calls": self.journal(id)?.len(),
                    "report": report,
                    "outcome": e.outcome,
                })
            }
            Ref::Call(id, seq) => {
                let j = self
                    .journal_entry(id, seq)?
                    .ok_or_else(|| Error::Invalid(format!("no {r}")))?;
                json!({
                    "execution": id.to_string(),
                    "seq": j.seq,
                    "fn": j.key.name,
                    "grade": j.grade.as_str(),
                    "state": j.state.as_str(),
                    "result": j.result,
                    "at": j.at,
                })
            }
            Ref::Petition(id) => {
                let p = self.petition(id)?;
                json!({
                    "id": id.to_string(),
                    "execution": p.execution.to_string(),
                    "seq": p.seq,
                    "question": p.question,
                    "answer": p.answer,
                    "answered_at": p.answered_at,
                })
            }
            Ref::Log(id) => {
                let e = self
                    .log_entry(id)?
                    .ok_or_else(|| Error::Invalid(format!("no {r}")))?;
                json!({
                    "id": id.to_string(),
                    "at": e.at,
                    "watch": e.watch,
                    "kind": e.kind,
                    "text": e.text,
                    "signer": e.signer,
                    "dream": e.dream,
                    "corrects": e.corrects.map(|c| c.to_string()),
                })
            }
        };
        Ok(Some(view))
    }

    // ── tasks ───────────────────────────────────────────────────────────────────

    /// Records a Task. One proposed by a host call is idempotent per that call: proposing again
    /// returns the first Task.
    pub fn create_task(&self, t: &NewTask) -> Result<TaskId> {
        let (by, seq) = t
            .created_by
            .map_or((None, None), |(e, s)| (Some(e.0), Some(s)));
        self.conn.execute(
            "INSERT OR IGNORE INTO tasks (title, serves, status, parent, created_by_execution, created_by_seq)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![t.title, t.serves, t.status.as_str(), t.parent.map(|p| p.0), by, seq],
        )?;
        let id = match t.created_by {
            None => self.conn.last_insert_rowid(),
            Some((e, s)) => self.conn.query_row(
                "SELECT id FROM tasks WHERE created_by_execution = ?1 AND created_by_seq = ?2",
                params![e.0, s],
                |r| r.get(0),
            )?,
        };
        Ok(TaskId(id))
    }

    pub fn task(&self, id: TaskId) -> Result<Task> {
        self.conn
            .query_row(
                "SELECT id, title, serves, status, parent, created_by_execution, created_by_seq, created_at
                 FROM tasks WHERE id = ?1",
                [id.0],
                |row| Ok(task_row(row)),
            )
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("no {id}")))?
    }

    pub fn set_task_status(&self, id: TaskId, status: TaskStatus) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE tasks SET status = ?2 WHERE id = ?1",
            params![id.0, status.as_str()],
        )?;
        expect_one(n, || format!("no {id}"))
    }

    // ── runs ────────────────────────────────────────────────────────────────────

    pub fn create_run(&self, r: &NewRun) -> Result<RunId> {
        self.conn.execute(
            "INSERT INTO runs (task_id, origin, role, model, plank_set, world, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running')",
            params![
                r.task.0,
                r.origin.as_str(),
                r.role,
                r.model,
                serde_json::to_string(&r.plank_set)?,
                r.world,
            ],
        )?;
        Ok(RunId(self.conn.last_insert_rowid()))
    }

    pub fn run(&self, id: RunId) -> Result<Run> {
        self.conn
            .query_row(
                "SELECT id, task_id, origin, role, model, plank_set, world, status, stop, started_at, ended_at
                 FROM runs WHERE id = ?1",
                [id.0],
                |row| Ok(run_row(row)),
            )
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("no {id}")))?
    }

    /// Runs whose transcript has not ended, oldest first.
    pub fn open_runs(&self) -> Result<Vec<RunId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM runs WHERE status = 'running' ORDER BY id")?;
        let ids = stmt
            .query_map([], |r| r.get(0).map(RunId))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    /// The run whose tool call an execution answers, if any.
    pub fn run_of(&self, id: ExecutionId) -> Result<Option<RunId>> {
        Ok(self.call_of(id)?.map(|(run, _)| run))
    }

    /// The run and the tool call id an execution answers, if any.
    pub fn call_of(&self, id: ExecutionId) -> Result<Option<(RunId, String)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT run_id, call_id FROM run_calls WHERE execution_id = ?1",
                [id.0],
                |r| Ok((RunId(r.get(0)?), r.get(1)?)),
            )
            .optional()?)
    }

    pub fn call_execution(&self, run: RunId, call_id: &str) -> Result<Option<ExecutionId>> {
        Ok(self
            .conn
            .query_row(
                "SELECT execution_id FROM run_calls WHERE run_id = ?1 AND call_id = ?2",
                params![run.0, call_id],
                |r| r.get(0).map(ExecutionId),
            )
            .optional()?)
    }

    /// The execution that answers tool call `call_id` of `run`, created with `new` (its `run_id`
    /// set to the run) if there is none yet. The execution and its binding commit together.
    pub fn create_call_execution(
        &self,
        run: RunId,
        call_id: &str,
        new: &NewExecution,
    ) -> Result<ExecutionId> {
        let tx = self.conn.unchecked_transaction()?;
        if let Some(id) = self.call_execution(run, call_id)? {
            return Ok(id);
        }
        let id = self.create_execution(&NewExecution {
            run_id: Some(run.to_string()),
            ..new.clone()
        })?;
        tx.execute(
            "INSERT INTO run_calls (run_id, call_id, execution_id) VALUES (?1, ?2, ?3)",
            params![run.0, call_id, id.0],
        )?;
        tx.commit()?;
        Ok(id)
    }

    // ── transcript ──────────────────────────────────────────────────────────────

    /// A run's transcript, oldest entry first.
    pub fn session(&self, run: RunId) -> Result<Vec<SessionEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, parent, kind, body, at FROM session_entries WHERE run_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map([run.0], |row| {
            Ok((|| -> Result<SessionEntry> {
                Ok(SessionEntry {
                    id: row.get(0)?,
                    parent: row.get(1)?,
                    kind: row.get::<_, String>(2)?.parse().map_err(Error::Invalid)?,
                    body: serde_json::from_str(&row.get::<_, String>(3)?)?,
                    at: row.get(4)?,
                })
            })())
        })?;
        rows.map(|r| r?).collect()
    }

    /// Appends entries to a run's transcript in one transaction, each after the last. An `end`
    /// entry ends the run row in the same transaction; nothing may follow it.
    pub fn append_session(&self, run: RunId, entries: &[(EntryKind, Value)]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let mut parent: Option<i64> = tx.query_row(
            "SELECT max(id) FROM session_entries WHERE run_id = ?1",
            [run.0],
            |r| r.get(0),
        )?;
        for (kind, body) in entries {
            tx.execute(
                "INSERT INTO session_entries (run_id, parent, kind, body) VALUES (?1, ?2, ?3, ?4)",
                params![run.0, parent, kind.as_str(), body.to_string()],
            )?;
            parent = Some(tx.last_insert_rowid());
        }
        tx.commit()?;
        Ok(())
    }

    // ── proposals ───────────────────────────────────────────────────────────────

    /// Idempotent per `(execution, seq)`: a repeated call returns the first proposal's id.
    pub fn record_proposal(&self, p: &NewProposal) -> Result<ProposalId> {
        self.conn.execute(
            "INSERT OR IGNORE INTO proposals (execution_id, seq, target, change, rationale, sovereign)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                p.execution.0,
                p.seq,
                p.target,
                p.change.to_string(),
                p.rationale,
                p.sovereign
            ],
        )?;
        let id = self.conn.query_row(
            "SELECT id FROM proposals WHERE execution_id = ?1 AND seq = ?2",
            params![p.execution.0, p.seq],
            |r| r.get(0),
        )?;
        Ok(ProposalId(id))
    }
}

const LOG_COLUMNS: &str =
    "id, at, watch, kind, text, template, cites, signer, dream, corrects, execution_id, seq";

fn log_row(row: &Row) -> Result<LogEntry> {
    let execution: Option<i64> = row.get(10)?;
    let seq: Option<Seq> = row.get(11)?;
    Ok(LogEntry {
        id: EntryId(row.get(0)?),
        at: row.get(1)?,
        watch: row.get(2)?,
        kind: row.get(3)?,
        text: row.get(4)?,
        template: row.get(5)?,
        cites: serde_json::from_str(&row.get::<_, String>(6)?)?,
        signer: row.get(7)?,
        dream: row.get(8)?,
        corrects: row.get::<_, Option<i64>>(9)?.map(EntryId),
        call: execution.zip(seq).map(|(e, s)| (ExecutionId(e), s)),
    })
}

fn task_row(row: &Row) -> Result<Task> {
    let by: Option<i64> = row.get(5)?;
    let seq: Option<Seq> = row.get(6)?;
    Ok(Task {
        id: TaskId(row.get(0)?),
        title: row.get(1)?,
        serves: row.get(2)?,
        status: row.get::<_, String>(3)?.parse().map_err(Error::Invalid)?,
        parent: row.get::<_, Option<i64>>(4)?.map(TaskId),
        created_by: by.zip(seq).map(|(e, s)| (ExecutionId(e), s)),
        created_at: row.get(7)?,
    })
}

fn run_row(row: &Row) -> Result<Run> {
    Ok(Run {
        id: RunId(row.get(0)?),
        task: TaskId(row.get(1)?),
        origin: row.get::<_, String>(2)?.parse().map_err(Error::Invalid)?,
        role: row.get(3)?,
        model: row.get(4)?,
        plank_set: serde_json::from_str(&row.get::<_, String>(5)?)?,
        world: row.get(6)?,
        status: row.get::<_, String>(7)?.parse().map_err(Error::Invalid)?,
        stop: row
            .get::<_, Option<String>>(8)?
            .map(|s| serde_json::from_str(&s))
            .transpose()?,
        started_at: row.get(9)?,
        ended_at: row.get(10)?,
    })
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
