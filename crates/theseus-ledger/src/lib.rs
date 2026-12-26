//! The ledger: everything Theseus remembers about executions, in SQLite.
//!
//! Every method commits before it returns, so a caller that performs an effect after a write
//! knows the write is durable (WAL, `synchronous = FULL`). Append-only rules live in the schema
//! as triggers.

mod acts;
mod brief;
mod changes;
pub mod files;
mod ground;
mod hold;
mod images;
mod mode;
mod opening;
mod parts;
mod proposals;
mod rules;
mod shields;
mod spend;
mod stop;
mod talk;
mod text;
mod types;
mod verdict;
mod words;

use std::cmp::Ordering;
use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior, params,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use theseus_lang::{Lang, Phrase};

pub use brief::{Agreed, Brief, LEFT_OUT, Quoted, Spoken, agreed, is_own, pasted};
pub use changes::{Changes, FileChange, LeftOut, Look, NewChange, Rewrite, changes_in, changes_of};
pub use ground::{Refusal, be_brief, patience, try_write};
pub use hold::{Hold, answered_elsewhere, answering, held, kept};
pub use images::{
    Attachment, ImageSend, NewAttachment, Original, image_tag, newly_left_out, newly_sent_again,
    picture_bytes, picture_sends, pictures_of, pictures_offered, pictures_shown, said_again,
};
pub use mode::Start;
pub use opening::{PATIENCE, Saw, Step, bring_up, bring_up_tables, connect};
pub use parts::{picked_with, waiting_parts};
pub use proposals::*;
pub use rules::{Held, PickedPage, Rule, RulePick, RuleWords, Seen, held_to, rule_picks};
pub use shields::{ShieldTurn, Shields, shields_of};
pub use talk::{CONVERSATION, newer_offer, offered_in};
pub use text::{disguises, plain, plain_json, revealed};
pub use types::*;
pub use verdict::VERDICTS;
pub use words::{
    Answer, Hearing, MAX_WORD, MAX_WORDS, Sent, Told, Word, answer_to, takes_words, told,
    told_word, words_to,
};

/// Migrations in order; a ledger at version `n` has applied the first `n`. A fresh ledger runs
/// them all, so every migration is exercised by every new ledger.
const MIGRATIONS: [&str; 29] = [
    include_str!("schema.sql"),
    include_str!("schema_v2.sql"),
    include_str!("schema_v3.sql"),
    include_str!("schema_v4.sql"),
    include_str!("schema_v5.sql"),
    include_str!("schema_v6.sql"),
    include_str!("schema_v7.sql"),
    include_str!("schema_v8.sql"),
    include_str!("schema_v9.sql"),
    include_str!("schema_v10.sql"),
    include_str!("schema_v11.sql"),
    include_str!("schema_v12.sql"),
    include_str!("schema_v13.sql"),
    include_str!("schema_v14.sql"),
    include_str!("schema_v15.sql"),
    include_str!("schema_v16.sql"),
    include_str!("schema_v17.sql"),
    include_str!("schema_v18.sql"),
    include_str!("schema_v19.sql"),
    include_str!("schema_v20.sql"),
    include_str!("schema_v21.sql"),
    include_str!("schema_v22.sql"),
    include_str!("schema_v23.sql"),
    include_str!("schema_v24.sql"),
    include_str!("schema_v25.sql"),
    include_str!("schema_v26.sql"),
    include_str!("schema_v27.sql"),
    include_str!("schema_v28.sql"),
    include_str!("schema_v29.sql"),
];

#[derive(Debug)]
pub enum Error {
    Sqlite(rusqlite::Error),
    /// Another process was writing for longer than [`PATIENCE`]; nothing was written here. Which
    /// other process keeps the ship, when one does.
    Busy(Option<String>),
    /// There is no such record.
    Missing(String),
    /// A row the caller named is in a state that forbids the operation: for whoever reads it on
    /// the bridge, and the same for anybody else.
    Told(Phrase),
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Sqlite(e) => match self.refusal() {
                Some(why) => write!(f, "ledger: {why}"),
                None => write!(f, "ledger: {e}"),
            },
            Error::Busy(_) => write!(f, "ledger: {}", self.said(Lang::En)),
            Error::Missing(id) => write!(f, "ledger: no {id}"),
            Error::Told(m) => write!(f, "ledger: {}", m.en()),
            Error::Invalid(m) => write!(f, "ledger: {m}"),
        }
    }
}

impl Error {
    /// The ledger's file did not take a word, or give one.
    pub fn is_of_file(&self) -> bool {
        matches!(self, Error::Sqlite(_) | Error::Busy(_))
    }

    /// The same for whoever reads it on the bridge.
    pub fn said(&self, lang: Lang) -> String {
        let t = &lang.records;
        match self {
            Error::Sqlite(e) => match self.refusal() {
                Some(why) => why.said(lang).into(),
                None => e.to_string(),
            },
            Error::Busy(keeper) => t.busy_then(&match keeper {
                Some(keeper) => t.busy_by(keeper),
                None => t.busy.into(),
            }),
            // where the others of its kind are
            Error::Missing(id) => match id.split_once('/').map(|(kind, _)| kind) {
                Some("proposal") => t.no_change(id),
                Some("petition") => t.no_question(id),
                Some("picture") => t.no_picture(id),
                Some("task") => t.no_work(id),
                _ => t.missing(id),
            },
            Error::Told(m) => m.is(lang).into(),
            Error::Invalid(m) => m.clone(),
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

/// Hash of a call's arguments, independent of object key order.
pub fn args_hash(args: &[Value]) -> String {
    fn canonical(v: &Value) -> Value {
        match v {
            Value::Object(m) => {
                let sorted: std::collections::BTreeMap<_, _> =
                    m.iter().map(|(k, v)| (k.clone(), canonical(v))).collect();
                Value::Object(sorted.into_iter().collect())
            }
            Value::Array(a) => Value::Array(a.iter().map(canonical).collect()),
            v => v.clone(),
        }
    }
    content_hash(
        canonical(&Value::Array(args.to_vec()))
            .to_string()
            .as_bytes(),
    )
}

/// A connection to the ledger file at `path` that cannot write it, for a crate whose own tables
/// are there. The file must exist.
pub fn read_only(path: &Path) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)?;
    files::opened(path);
    conn.busy_timeout(patience())?;
    Ok(conn)
}

fn version(conn: &Connection) -> Result<i64> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

/// Why a ledger at version `found` cannot be read here.
fn foreign(found: i64) -> Error {
    let ours = MIGRATIONS.len();
    Error::Told(if found > ours as i64 {
        Phrase::of(|l| l.records.newer_build(&found, &ours))
    } else {
        Phrase::of(|l| l.records.older_build(&found, &ours))
    })
}

/// [`read_only`] for a caller that can read what older builds left too. One that a newer build
/// wrote is an error: nobody here knows what its rows mean.
pub fn read_older(path: &Path) -> Result<Connection> {
    let conn = read_only(path)?;
    match version(&conn)? {
        v if v > MIGRATIONS.len() as i64 => Err(foreign(v)),
        _ => Ok(conn),
    }
}

/// [`read_only`], when `table` is there: a crate's tables join the ledger the first time it
/// writes. `None` when they have not, or there is no ledger yet.
pub fn read_only_with(path: &Path, table: &str) -> Result<Option<Connection>> {
    if !path.exists() {
        return Ok(None);
    }
    let conn = read_only(path)?;
    let there = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    Ok(there.then_some(conn))
}

pub struct Ledger {
    conn: Connection,
    /// The budgets a reader is told of, in place of those on record.
    supposed: Option<Budgets>,
}

impl Ledger {
    /// Opens the ledger at `path`, new or not, and migrates it when it is an older one. One that
    /// is up to date opens without the write lock, whatever other processes do meanwhile.
    pub fn open(path: &Path) -> Result<Ledger> {
        let ours = MIGRATIONS.len();
        let conn = connect(path)?;
        let look = |conn: &Connection| {
            Ok(match version(conn)?.cmp(&(ours as i64)) {
                Ordering::Less => Saw::Behind,
                Ordering::Equal => Saw::Settled,
                Ordering::Greater => Saw::Ahead,
            })
        };
        // A newer ledger is left as it is, its journal mode too.
        if look(&conn)? != Saw::Ahead {
            opening::use_wal(&conn)?;
        }
        // A migration may make a table anew that others refer to, and SQLite takes the change of
        // this setting only outside a transaction.
        conn.pragma_update(None, "foreign_keys", false)?;
        let saw = bring_up(&conn, look, |tx| {
            let found = version(tx)?;
            let applied = usize::try_from(found).map_err(|_| foreign(found))?;
            for sql in &MIGRATIONS[applied..] {
                tx.execute_batch(sql)?;
            }
            Ok(tx.pragma_update(None, "user_version", ours as i64)?)
        })?;
        if saw == Saw::Ahead {
            return Err(foreign(version(&conn)?));
        }
        conn.pragma_update(None, "foreign_keys", true)?;
        Ok(Ledger {
            conn,
            supposed: None,
        })
    }

    /// The ledger at `path` for a caller that only reads: nothing is created or migrated. `None`
    /// when there is none; one that an older build left is an error.
    pub fn open_existing(path: &Path) -> Result<Option<Ledger>> {
        if !path.exists() {
            return Ok(None);
        }
        let conn = read_only(path)?;
        match version(&conn)? {
            0 => Ok(None),
            v if v == MIGRATIONS.len() as i64 => Ok(Some(Ledger {
                conn,
                supposed: None,
            })),
            v => Err(foreign(v)),
        }
    }

    /// Its connection, for a function elsewhere that only reads.
    pub fn reading(&self) -> &Connection {
        &self.conn
    }

    /// Reads as if `budgets` were in force: those of a configuration that no work has put on
    /// record yet.
    pub fn supposing(mut self, budgets: Budgets) -> Ledger {
        self.supposed = Some(budgets);
        self
    }

    /// A transaction that holds the write lock from its first statement. Crew runs write one
    /// ledger from several threads and processes; a deferred transaction that reads before it
    /// writes could fail to upgrade its lock, where this one waits its turn (`busy_timeout`).
    fn write(&self) -> Result<Transaction<'_>> {
        Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate).map_err(|e| {
            match opening::is_busy(&e) {
                true => opening::busy(&self.conn),
                false => e.into(),
            }
        })
    }

    // ── executions ──────────────────────────────────────────────────────────────

    pub fn create_execution(&self, new: &NewExecution) -> Result<ExecutionId> {
        Ledger::create_execution_in(&self.conn, new)
    }

    /// [`Ledger::create_execution`] in the caller's transaction on the ledger file, for a crate
    /// whose own tables there own the execution: the execution and its owner commit together.
    pub fn create_execution_in(conn: &Connection, new: &NewExecution) -> Result<ExecutionId> {
        conn.execute(
            "INSERT INTO executions (run_id, code, code_hash, status, origin, plank_set, role, model, dir)
             VALUES (?1, ?2, ?3, 'running', ?4, ?5, ?6, ?7, ?8)",
            params![
                new.run_id,
                new.code,
                content_hash(new.code.as_bytes()),
                new.origin.as_str(),
                serde_json::to_string(&new.plank_set)?,
                new.role,
                new.model,
                here().filter(|_| new.run_id.is_none()),
            ],
        )?;
        Ok(ExecutionId(conn.last_insert_rowid()))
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
            .ok_or_else(|| Error::Missing(id.to_string()))?
    }

    /// The folder an execution's work began in: its run's, when a run asked for it.
    pub fn execution_dir(&self, id: ExecutionId) -> Result<Option<PathBuf>> {
        let dir: Option<String> = self.conn.query_row(
            "SELECT CASE WHEN r.id IS NULL THEN e.dir ELSE r.dir END
             FROM executions e LEFT JOIN run_calls c ON c.execution_id = e.id
             LEFT JOIN runs r ON r.id = c.run_id WHERE e.id = ?1",
            [id.0],
            |r| r.get(0),
        )?;
        Ok(dir.map(PathBuf::from))
    }

    /// The folder `run` began in.
    pub fn run_dir(&self, run: RunId) -> Result<Option<PathBuf>> {
        let dir: Option<String> =
            self.conn
                .query_row("SELECT dir FROM runs WHERE id = ?1", [run.0], |r| r.get(0))?;
        Ok(dir.map(PathBuf::from))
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

    /// The last execution of `role` whose script begins with `opening`.
    pub fn begun_with(&self, role: &str, opening: &str) -> Result<Option<ExecutionId>> {
        let sql = "SELECT max(id) FROM executions
                   WHERE role = ?1 AND substr(code, 1, length(?2)) = ?2";
        let id: Option<i64> = (self.conn).query_row(sql, [role, opening], |r| r.get(0))?;
        Ok(id.map(ExecutionId))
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
    /// `options`: the answers it offers; none, or at least two.
    pub fn park(
        &self,
        id: ExecutionId,
        seq: Seq,
        question: impl Into<Phrase>,
        intent: Option<(&CallKey, Grade)>,
        options: &[String],
    ) -> Result<PetitionId> {
        let options_json = match options {
            [] => None,
            some => Some(serde_json::to_string(some)?),
        };
        let question = question.into();
        let tx = self.write()?;
        if let Some((key, grade)) = intent {
            insert_intent(&tx, id, seq, key, grade)?;
        }
        tx.execute(
            "INSERT INTO petitions (execution_id, seq, question, options, words)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id.0, seq, question.en(), options_json, question.record()],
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
    /// resumable. A yes or no that a program reads takes only a verdict ([`Verdict::said`]).
    pub fn answer(&self, petition: PetitionId, answer: &str, result: &Value) -> Result<Petition> {
        let conn_tx = self.write()?;
        let p = petition_by_id(&conn_tx, petition)?;
        if p.answer.is_some() {
            return Err(Error::Told(Phrase::of(|l| l.records.answered(&petition))));
        }
        let parked_call = conn_tx
            .query_row(
                "SELECT grade FROM journal WHERE execution_id = ?1 AND seq = ?2 AND state = 'intent'",
                params![p.execution.0, p.seq],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        // a policy asks about a call that is not in the journal yet, and reads a verdict, also
        // where the petition is from before it offered any
        let judges = p.asks_verdict() || (p.options.is_empty() && parked_call.is_none());
        let answer = &match (judges, Verdict::said(answer)) {
            (true, Some((verdict, words))) => verdict.with(words),
            (true, None) => {
                return Err(Error::Told(Phrase::of(|l| l.records.yes_or_no(&petition))));
            }
            (false, _) => answer.to_owned(),
        };
        conn_tx.execute(
            "UPDATE petitions SET answer = ?2, answered_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1",
            params![petition.0, answer],
        )?;
        if parked_call.as_deref() == Some(Grade::Park.as_str()) {
            complete(&conn_tx, p.execution, p.seq, result)?;
        }
        let n = conn_tx.execute(
            "UPDATE executions SET status = 'running' WHERE id = ?1 AND status = 'parked'",
            [p.execution.0],
        )?;
        expect_one(n, || format!("{} is not parked", p.execution))?;
        let text = format!(
            "Captain's decision on {petition} ({:?}): {answer}",
            p.question.en()
        );
        self.log_captain(&conn_tx, Ref::Petition(petition), &text)?;
        let answered = petition_by_id(&conn_tx, petition)?;
        conn_tx.commit()?;
        Ok(answered)
    }

    /// Logbook.tla `LogCaptain`: what the sovereign decided reaches the logbook in the transaction
    /// that records it, signed by the captain. No other path writes a captain entry. Its dream mark
    /// comes from what it cites, as every entry's does.
    fn log_captain(&self, tx: &Transaction, decided: Ref, text: &str) -> Result<()> {
        let dream = self.origin_of(&decided)? == Some(Origin::Dream);
        tx.execute(
            "INSERT INTO logbook (watch, kind, text, cites, signer, dream)
             VALUES ('day', 'decision', ?1, ?2, ?3, ?4)",
            params![text, serde_json::to_string(&[decided])?, CAPTAIN, dream],
        )?;
        Ok(())
    }

    /// Petitions still waiting for the sovereign, oldest first. One whose execution was stopped
    /// waits for nobody.
    pub fn open_petitions(&self) -> Result<Vec<Petition>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.execution_id, p.seq, p.question, p.answer, p.answered_at, p.options, p.words
             FROM petitions p JOIN executions e ON e.id = p.execution_id
             WHERE p.answer IS NULL AND e.status = 'parked' ORDER BY p.id",
        )?;
        let rows = stmt.query_map([], petition_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The verdicts given during `id` that came with words, oldest first.
    pub fn verdicts_with_words(
        &self,
        id: ExecutionId,
    ) -> Result<Vec<(PetitionId, Verdict, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, execution_id, seq, question, answer, answered_at, options, words FROM petitions
             WHERE execution_id = ?1 AND answer IS NOT NULL ORDER BY id",
        )?;
        let all = stmt.query_map([id.0], petition_row)?;
        let all = all.collect::<rusqlite::Result<Vec<_>>>()?;
        let given = all
            .into_iter()
            .filter(Petition::asks_verdict)
            .filter_map(|p| {
                let (verdict, words) = Verdict::said(p.answer.as_deref()?)?;
                Some((p.id, verdict, words?.to_owned()))
            });
        Ok(given.collect())
    }

    pub fn petition(&self, id: PetitionId) -> Result<Petition> {
        petition_by_id(&self.conn, id)
    }

    pub fn petition_at(&self, id: ExecutionId, seq: Seq) -> Result<Option<Petition>> {
        self.conn
            .query_row(
                "SELECT id, execution_id, seq, question, answer, answered_at, options, words FROM petitions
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
            "INSERT OR IGNORE INTO logbook (watch, kind, text, template, cites, signer, dream, corrects, execution_id, seq, words)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![e.watch, e.kind, e.text.en(), e.template, cites, e.signer, e.dream, e.corrects.map(|c| c.0), e.execution.0, e.seq, e.text.record()],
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

    /// The origin of the record a ref points at, or `None` if the ref points at nothing. An
    /// execution's calls have its origin. A petition has its asker's origin while it is an open
    /// question; once the sovereign answers, it is the Captain's decision, `Waking` whoever asked
    /// (Logbook.tla `DreamMarked`: a dream's question does not mark the answer as a dream). A
    /// proposal is the same: a dream's until it is decided, then the decision's. A log
    /// entry has the origin its dream mark says.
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
                "SELECT CASE WHEN p.answer IS NULL THEN e.origin ELSE 'waking' END
                 FROM petitions p JOIN executions e ON e.id = p.execution_id
                 WHERE p.id = ?1 AND ?2 = 0",
                id.0,
                0,
            ),
            Ref::Proposal(id) => (
                "SELECT CASE WHEN d.proposal IS NULL THEN e.origin ELSE 'waking' END
                 FROM proposals p JOIN executions e ON e.id = p.execution_id
                 LEFT JOIN proposal_decisions d ON d.proposal = p.id
                 WHERE p.id = ?1 AND ?2 = 0",
                id.0,
                0,
            ),
            // the sovereign's own
            Ref::Word(id) => (
                "SELECT 'waking' FROM words WHERE id = ?1 AND ?2 = 0",
                id.0,
                0,
            ),
            // not a record one cites
            Ref::Task(_) => return Ok(None),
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
                    .ok_or_else(|| Error::Missing(r.to_string()))?;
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
                    "question": p.question.en(),
                    "answer": p.answer,
                    "answered_at": p.answered_at,
                })
            }
            Ref::Proposal(id) => {
                let p = self.proposal(id)?;
                let d = p.decision.as_ref();
                json!({
                    "id": id.to_string(),
                    "execution": p.execution.to_string(),
                    "seq": p.seq,
                    "op": p.op(),
                    "target": p.target,
                    "rationale": p.rationale,
                    "author": p.author.as_str(),
                    "sovereign": p.sovereign,
                    "verdict": d.map(|d| d.verdict.as_str()),
                    "decided_by": d.map(|d| d.by.as_str()),
                    "reason": d.and_then(|d| d.reason.clone()),
                    "commit": match &p.inscription {
                        Some((Inscription::Applied { commit }, _)) => Some(commit),
                        _ => None,
                    },
                    "error": match &p.inscription {
                        Some((Inscription::Refused(why) | Inscription::Failed(why), _)) => {
                            Some(why.en())
                        }
                        _ => None,
                    },
                })
            }
            Ref::Word(id) => {
                let told = self
                    .told_word(id)?
                    .ok_or_else(|| Error::Missing(r.to_string()))?;
                json!({
                    "id": id.to_string(),
                    "task": told.word.task.to_string(),
                    "text": told.word.text,
                    "card": told.word.sent.as_ref().map(|s| s.card.to_string()),
                    "at": told.word.at,
                    "heard_by": told.heard.iter().map(|h| h.run.to_string()).collect::<Vec<_>>(),
                    "answered": told.answered,
                    "passed_to_theseus": told.passed.is_some(),
                })
            }
            Ref::Task(_) => return Ok(None),
            Ref::Log(id) => {
                let e = self
                    .log_entry(id)?
                    .ok_or_else(|| Error::Missing(r.to_string()))?;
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
        self.create_task_with(t, &Orders::default())
    }

    /// Records a Task with what it asks of the crew, in one transaction: a Task is never seen
    /// without the Tasks it waits for.
    pub fn create_task_with(&self, t: &NewTask, orders: &Orders) -> Result<TaskId> {
        let tx = self.write()?;
        let id = insert_task(&tx, t, orders)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn task(&self, id: TaskId) -> Result<Task> {
        let task = self
            .conn
            .query_row(
                &format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id = ?1"),
                [id.0],
                |row| Ok(task_row(row)),
            )
            .optional()?
            .ok_or_else(|| Error::Missing(id.to_string()))??;
        self.with_deps(task)
    }

    /// Tasks in `status`, oldest first.
    pub fn tasks(&self, status: TaskStatus) -> Result<Vec<Task>> {
        self.task_list(
            &format!("SELECT {TASK_COLUMNS} FROM tasks WHERE {TASK_STATUS} = ?1 ORDER BY id"),
            status.as_str(),
        )
    }

    /// The Tasks split from `parent`, oldest first.
    pub fn children(&self, parent: TaskId) -> Result<Vec<Task>> {
        self.task_list(
            &format!("SELECT {TASK_COLUMNS} FROM tasks WHERE parent = ?1 ORDER BY id"),
            parent.0,
        )
    }

    fn task_list(&self, sql: &str, param: impl rusqlite::ToSql) -> Result<Vec<Task>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([param], |row| Ok(task_row(row)))?;
        let tasks: Vec<Task> = rows.map(|r| r?).collect::<Result<_>>()?;
        tasks.into_iter().map(|t| self.with_deps(t)).collect()
    }

    fn with_deps(&self, mut task: Task) -> Result<Task> {
        let mut stmt = self
            .conn
            .prepare("SELECT after FROM task_waits WHERE task_id = ?1 ORDER BY after")?;
        task.after = stmt
            .query_map([task.id.0], |r| r.get(0).map(TaskId))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(task)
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
        self.create_run_with(r, &Attempt::default())
    }

    /// The run that a limit ended `task` at ([`cut_short`]).
    pub fn cut_short(&self, task: TaskId) -> Result<Option<RunId>> {
        cut_short(&self.conn, task)
    }

    /// The run whose work `task` can go on with ([`Attempt::goes_on`]).
    pub fn goes_on(&self, task: TaskId) -> Result<Option<RunId>> {
        goes_on(&self.conn, task)
    }

    /// Records a run as one attempt at its Task. A retry branches from the last message of the
    /// run it retries: its transcript is that run's, minus its end, plus its own entries. So does
    /// one that goes on with work that a limit ended.
    pub fn create_run_with(&self, r: &NewRun, attempt: &Attempt) -> Result<RunId> {
        let tx = self.write()?;
        let id = insert_run(&tx, r, attempt)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn run(&self, id: RunId) -> Result<Run> {
        self.conn
            .query_row(
                &format!("SELECT {RUN_COLUMNS} FROM runs WHERE id = ?1"),
                [id.0],
                |row| Ok(run_row(row)),
            )
            .optional()?
            .ok_or_else(|| Error::Missing(id.to_string()))?
    }

    /// The runs that served `task`, oldest first: its attempts.
    pub fn runs_of(&self, task: TaskId) -> Result<Vec<Run>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {RUN_COLUMNS} FROM runs WHERE task_id = ?1 ORDER BY id"
        ))?;
        let rows = stmt.query_map([task.0], |row| Ok(run_row(row)))?;
        rows.map(|r| r?).collect()
    }

    /// The last of [`Ledger::runs_of`], without reading those before it: a conversation has a run
    /// for each answer.
    pub fn last_run_of(&self, task: TaskId) -> Result<Option<Run>> {
        self.conn
            .query_row(
                &format!(
                    "SELECT {RUN_COLUMNS} FROM runs WHERE task_id = ?1 ORDER BY id DESC LIMIT 1"
                ),
                [task.0],
                |row| Ok(run_row(row)),
            )
            .optional()?
            .transpose()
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
        let tx = self.write()?;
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

    /// A run's transcript, oldest entry first: the chain of parents from its last entry, which
    /// for one that goes on from another run goes back through the transcript of that one.
    pub fn session(&self, run: RunId) -> Result<Vec<SessionEntry>> {
        let mut stmt = self.conn.prepare(
            "WITH RECURSIVE chain(id) AS (
               SELECT coalesce((SELECT max(id) FROM session_entries WHERE run_id = ?1),
                               (SELECT branch_from FROM runs WHERE id = ?1))
               UNION ALL
               SELECT s.parent FROM session_entries s JOIN chain c ON s.id = c.id
               WHERE s.parent IS NOT NULL
             )
             SELECT e.id, e.run_id, e.parent, e.kind, e.body, e.at
             FROM session_entries e JOIN chain c ON e.id = c.id ORDER BY e.id",
        )?;
        let rows = stmt.query_map([run.0], |row| {
            Ok((|| -> Result<SessionEntry> {
                Ok(SessionEntry {
                    id: row.get(0)?,
                    run: RunId(row.get(1)?),
                    parent: row.get(2)?,
                    kind: row.get::<_, String>(3)?.parse().map_err(Error::Invalid)?,
                    body: serde_json::from_str(&row.get::<_, String>(4)?)?,
                    at: row.get(5)?,
                })
            })())
        })?;
        rows.map(|r| r?).collect()
    }

    /// Appends entries to a run's transcript in one transaction, each after the last. An `end`
    /// entry ends the run row in the same transaction; nothing may follow it.
    pub fn append_session(&self, run: RunId, entries: &[(EntryKind, Value)]) -> Result<()> {
        let tx = self.write()?;
        append(&tx, run, entries)?;
        tx.commit()?;
        Ok(())
    }

    // ── dispatches ──────────────────────────────────────────────────────────────

    /// Records a dispatcher decision and moves its Task in the same transaction: `dispatched`
    /// makes it active, `declined` and `held` block it, `asked` leaves it proposed.
    pub fn record_dispatch(&self, d: &NewDispatch) -> Result<DispatchId> {
        let tx = self.write()?;
        let id = insert_dispatch(&tx, d)?;
        tx.commit()?;
        Ok(id)
    }

    /// Records a dispatcher decision together with the gate that carries it out, in one
    /// transaction: `gate` is created and the decision names it (`d.gate` is ignored). No gate
    /// exists without the decision that owns it, so a dispatcher that dies before its gate asks
    /// or proposes leaves the next one that gate to run, never a second.
    pub fn record_gated_dispatch(
        &self,
        gate: &NewExecution,
        d: &NewDispatch,
    ) -> Result<ExecutionId> {
        let tx = self.write()?;
        let id = self.create_execution(gate)?;
        insert_dispatch(
            &tx,
            &NewDispatch {
                gate: Some(id),
                ..d.clone()
            },
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// The dispatcher's decisions about `task`, oldest first.
    pub fn dispatches(&self, task: TaskId) -> Result<Vec<Dispatch>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {DISPATCH_COLUMNS} FROM dispatches WHERE task_id = ?1 ORDER BY id"
        ))?;
        let rows = stmt.query_map([task.0], |row| Ok(dispatch_row(row)))?;
        rows.map(|r| r?).collect()
    }

    /// The decision whose gate `execution` is, if it is one.
    pub fn dispatch_by_gate(&self, execution: ExecutionId) -> Result<Option<Dispatch>> {
        self.conn
            .query_row(
                &format!(
                    "SELECT {DISPATCH_COLUMNS} FROM dispatches WHERE gate = ?1 ORDER BY id LIMIT 1"
                ),
                [execution.0],
                |row| Ok(dispatch_row(row)),
            )
            .optional()?
            .transpose()
    }
}

/// The folder this process works in: where work begins, unless it carries on what was asked or
/// begun somewhere else.
fn here() -> Option<String> {
    let dir = std::env::current_dir().ok()?;
    Some(dir.to_string_lossy().into_owned())
}

/// [`Ledger::create_task_with`] in the caller's transaction.
fn insert_task(tx: &Connection, t: &NewTask, orders: &Orders) -> Result<TaskId> {
    if let Some((e, s)) = t.created_by {
        let first: Option<i64> = tx
            .query_row(
                "SELECT id FROM tasks WHERE created_by_execution = ?1 AND created_by_seq = ?2",
                params![e.0, s],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = first {
            return Ok(TaskId(id));
        }
    }
    let (by, seq) = t
        .created_by
        .map_or((None, None), |(e, s)| (Some(e.0), Some(s)));
    tx.execute(
        "INSERT INTO tasks (title, serves, status, parent, created_by_execution, created_by_seq, role)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![t.title, t.serves, t.status.as_str(), t.parent.map(|p| p.0), by, seq, orders.role],
    )?;
    let id = TaskId(tx.last_insert_rowid());
    for after in &orders.after {
        if tx
            .query_row("SELECT 1 FROM tasks WHERE id = ?1", [after.0], |_| Ok(()))
            .optional()?
            .is_none()
        {
            return Err(Error::Invalid(format!(
                "{id} cannot wait for {after}: no such Task"
            )));
        }
        tx.execute(
            "INSERT OR IGNORE INTO task_deps (task_id, after) VALUES (?1, ?2)",
            params![id.0, after.0],
        )?;
    }
    brief::write_brief(tx, id, &orders.brief)?;
    talk::replace_offers(tx, id, t, &orders.replaces)?;
    Ok(id)
}

/// [`Ledger::create_run_with`] in the caller's transaction.
fn insert_run(tx: &Connection, r: &NewRun, attempt: &Attempt) -> Result<RunId> {
    if let Some(of) = attempt.retry_of {
        let (task, status): (i64, String) = tx
            .query_row(
                "SELECT task_id, status FROM runs WHERE id = ?1",
                [of.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("no {of} to retry")))?;
        if task != r.task.0 || status != RunStatus::Ended.as_str() {
            return Err(Error::Invalid(format!(
                "{of} is not an ended run of {}; only that can be retried",
                r.task
            )));
        }
    } else if attempt.goes_on.is_some() && attempt.goes_on != goes_on(tx, r.task)? {
        return Err(Error::Invalid(format!(
            "{} does not go on with a run that a limit ended",
            r.task
        )));
    }
    let after = attempt.retry_of.or(attempt.goes_on);
    let branch_from: Option<i64> = match after {
        None => None,
        Some(of) => {
            let end: Option<i64> = tx.query_row(
                "SELECT max(id) FROM session_entries WHERE run_id = ?1 AND kind = 'end'",
                [of.0],
                |r| r.get(0),
            )?;
            // The end entry's parent: the last message of that run's transcript.
            tx.query_row(
                "SELECT parent FROM session_entries WHERE id = ?1",
                [end],
                |r| r.get(0),
            )
            .optional()?
            .flatten()
        }
    };
    tx.execute(
        "INSERT INTO runs (task_id, origin, role, model, plank_set, world, status, chain, retry_of, branch_from, dir)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running', ?7, ?8, ?9,
                 coalesce((SELECT dir FROM runs WHERE id = ?11),
                          (SELECT r.dir FROM tasks t
                           JOIN run_calls c ON c.execution_id = t.created_by_execution
                           JOIN runs r ON r.id = c.run_id WHERE t.id = ?1),
                          ?10))",
        params![
            r.task.0,
            r.origin.as_str(),
            r.role,
            r.model,
            serde_json::to_string(&r.plank_set)?,
            r.world,
            serde_json::to_string(&attempt.chain)?,
            attempt.retry_of.map(|of| of.0),
            branch_from,
            here(),
            after.map(|of| of.0),
        ],
    )?;
    Ok(RunId(tx.last_insert_rowid()))
}

/// The run that a limit ended `task` at, on its turns or on what may be spent: whatever goes on
/// with that work goes on from there.
pub fn cut_short(conn: &Connection, task: TaskId) -> Result<Option<RunId>> {
    let sql = "SELECT id FROM runs r WHERE task_id = ?1 AND origin = 'waking'
                 AND json_extract(stop, '$.reason') = 'budget'
                 AND id = (SELECT max(id) FROM runs WHERE task_id = ?1)
                 AND NOT EXISTS (SELECT 1 FROM conversations c WHERE c.task_id = r.task_id)";
    Ok(conn
        .query_row(sql, [task.0], |r| r.get(0).map(RunId))
        .optional()?)
}

/// The run whose work `task` goes on with: the work it tries again was [`cut_short`].
fn goes_on(conn: &Connection, task: TaskId) -> Result<Option<RunId>> {
    let of = conn
        .query_row("SELECT of FROM tries WHERE task_id = ?1", [task.0], |r| {
            r.get(0).map(TaskId)
        })
        .optional()?;
    of.map_or(Ok(None), |of| cut_short(conn, of))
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

/// Appends entries to a run's transcript, each after the last. Returns the id of its last entry.
fn append(tx: &Connection, run: RunId, entries: &[(EntryKind, Value)]) -> Result<Option<i64>> {
    let mut last: Option<i64> = tx.query_row(
        "SELECT coalesce((SELECT max(id) FROM session_entries WHERE run_id = ?1),
                         (SELECT branch_from FROM runs WHERE id = ?1))",
        [run.0],
        |r| r.get(0),
    )?;
    for (kind, body) in entries {
        tx.execute(
            "INSERT INTO session_entries (run_id, parent, kind, body) VALUES (?1, ?2, ?3, ?4)",
            params![run.0, last, kind.as_str(), body.to_string()],
        )?;
        last = Some(tx.last_insert_rowid());
    }
    Ok(last)
}

/// How a Task stands: an offer whose place a newer one took has a row for that (schema_v22).
macro_rules! task_status {
    () => {
        "iif(tasks.id IN (SELECT task_id FROM replaced_offers), 'replaced', tasks.status)"
    };
}
const TASK_STATUS: &str = task_status!();
const TASK_COLUMNS: &str = concat!(
    "id, title, serves, ",
    task_status!(),
    ", parent, created_by_execution, created_by_seq, created_at, role"
);

/// A Task row; its `after` is filled by [`Ledger::with_deps`].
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
        role: row.get(8)?,
        after: Vec::new(),
    })
}

const RUN_COLUMNS: &str = "id, task_id, origin, role, model, plank_set, world, status, stop, started_at, ended_at, chain, retry_of, branch_from";

const DISPATCH_COLUMNS: &str =
    "id, task_id, autonomy, role, rule, decision, reason, gate, at, standing, pick, word, words";

fn dispatch_row(row: &Row) -> Result<Dispatch> {
    Ok(Dispatch {
        id: DispatchId(row.get(0)?),
        task: TaskId(row.get(1)?),
        autonomy: row.get::<_, String>(2)?.parse().map_err(Error::Invalid)?,
        role: row.get(3)?,
        rule: row.get(4)?,
        decision: row.get::<_, String>(5)?.parse().map_err(Error::Invalid)?,
        reason: Phrase::recorded(row.get(6)?, row.get::<_, Option<String>>(12)?.as_deref()),
        gate: row.get::<_, Option<i64>>(7)?.map(ExecutionId),
        at: row.get(8)?,
        standing: row.get::<_, Option<i64>>(9)?.map(ModeChangeId),
        pick: row.get::<_, Option<i64>>(10)?.map(PickId),
        word: row.get(11)?,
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
        chain: row
            .get::<_, Option<String>>(11)?
            .map(|c| serde_json::from_str(&c))
            .transpose()?
            .unwrap_or_default(),
        retry_of: row.get::<_, Option<i64>>(12)?.map(RunId),
        branch_from: row.get(13)?,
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

/// `record_dispatch`'s writes, inside the caller's transaction.
fn insert_dispatch(conn: &Connection, d: &NewDispatch) -> Result<DispatchId> {
    conn.execute(
        "INSERT INTO dispatches (task_id, autonomy, role, rule, decision, reason, gate, standing, pick, word, words)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            d.task.0,
            d.autonomy.as_str(),
            d.role,
            d.rule,
            d.decision.as_str(),
            d.reason.en(),
            d.gate.map(|g| g.0),
            d.standing.map(|o| o.0),
            d.pick.map(|p| p.0),
            d.word,
            d.reason.record()
        ],
    )?;
    let id = DispatchId(conn.last_insert_rowid());
    let status = match d.decision {
        DispatchDecision::Dispatched => Some(TaskStatus::Active),
        DispatchDecision::Declined | DispatchDecision::Held => Some(TaskStatus::Blocked),
        DispatchDecision::Asked => None,
    };
    if let Some(status) = status {
        let n = conn.execute(
            "UPDATE tasks SET status = ?2 WHERE id = ?1",
            params![d.task.0, status.as_str()],
        )?;
        expect_one(n, || format!("no {}", d.task))?;
    }
    Ok(id)
}

fn petition_by_id(conn: &Connection, id: PetitionId) -> Result<Petition> {
    conn.query_row(
        "SELECT id, execution_id, seq, question, answer, answered_at, options, words FROM petitions WHERE id = ?1",
        [id.0],
        petition_row,
    )
    .optional()?
    .ok_or_else(|| Error::Missing(id.to_string()))
}

fn petition_row(row: &Row) -> rusqlite::Result<Petition> {
    Ok(Petition {
        id: PetitionId(row.get(0)?),
        execution: ExecutionId(row.get(1)?),
        seq: row.get(2)?,
        question: Phrase::recorded(row.get(3)?, row.get::<_, Option<String>>(7)?.as_deref()),
        answer: row.get(4)?,
        answered_at: row.get(5)?,
        options: match row.get::<_, Option<String>>(6)? {
            Some(json) => serde_json::from_str(&json).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    6,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?,
            None => Vec::new(),
        },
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
