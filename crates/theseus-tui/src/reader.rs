//! The ledger as the TUI sees it: a read-only SQLite connection of its own, polled. The TUI
//! shares no state with the engine; it opens the file read-only and notices commits through
//! `PRAGMA data_version`. Tables a ledger may not have yet (the v2 thread: tasks, runs) read as
//! empty.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use serde_json::Value;
use theseus_ledger::{
    EntryId, ExecutionId, Origin, PetitionId, Ref, Seq, Status, TaskId, TaskStatus,
};

/// What a logbook entry cites. The ledger writes [`Ref`]s; anything else is shown as written and
/// leads nowhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cite {
    Ref(Ref),
    Task(TaskId),
    Other(String),
}

impl Cite {
    pub fn parse(s: &str) -> Cite {
        if let Ok(r) = s.parse() {
            return Cite::Ref(r);
        }
        match s.strip_prefix("task/").and_then(|n| n.parse().ok()) {
            Some(n) => Cite::Task(TaskId(n)),
            None => Cite::Other(s.to_owned()),
        }
    }
}

impl std::fmt::Display for Cite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Cite::Ref(r) => write!(f, "{r}"),
            Cite::Task(t) => write!(f, "{t}"),
            Cite::Other(s) => f.write_str(s),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Watch {
    Day,
    Night,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signer {
    /// The sovereign's decision, carried over by the engine. Never forged.
    Captain,
    /// `role (model)`, as the engine stamped it.
    Crew(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: EntryId,
    pub at: String,
    pub watch: Watch,
    pub kind: String,
    pub text: String,
    pub cites: Vec<Cite>,
    pub signer: Signer,
    pub dream: bool,
    pub corrects: Option<EntryId>,
}

impl Entry {
    /// `YYYY-MM-DD`, UTC.
    pub fn day(&self) -> &str {
        self.at.get(..10).unwrap_or(&self.at)
    }
    pub fn time(&self) -> &str {
        self.at.get(11..16).unwrap_or("??:??")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Exec {
    pub id: ExecutionId,
    pub status: Status,
    pub origin: Origin,
    pub role: String,
    pub model: Option<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub plank_set: BTreeMap<String, String>,
    pub outcome: Option<Value>,
}

impl Exec {
    /// `role (model)`, the way a signature reads.
    pub fn crew(&self) -> String {
        match &self.model {
            Some(m) => format!("{} ({m})", self.role),
            None => self.role.clone(),
        }
    }

    /// How a finished execution ended, in one line.
    pub fn summary(&self) -> Option<String> {
        let o = self.outcome.as_ref()?;
        if let Some(r) = o.pointer("/completion/report") {
            let status = r["status"].as_str().unwrap_or("?");
            return Some(format!(
                "report {status} — {}",
                r["summary"].as_str().unwrap_or("")
            ));
        }
        if let Some(v) = o.pointer("/completion/return") {
            return Some(format!("returned {}", short(&v.to_string(), 60)));
        }
        if let Some(e) = o.get("error") {
            let name = e["name"].as_str().unwrap_or("?");
            return Some(format!("{name}: {}", e["message"].as_str().unwrap_or("")));
        }
        Some(short(&o.to_string(), 60))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Petition {
    pub id: PetitionId,
    pub execution: ExecutionId,
    pub seq: Seq,
    pub question: String,
    pub answer: Option<String>,
    pub answered_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: TaskId,
    pub title: String,
    /// The Canon concept the Task serves.
    pub serves: String,
    pub status: TaskStatus,
    pub parent: Option<TaskId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub id: i64,
    pub task: TaskId,
    pub model: String,
    pub world: Option<String>,
    pub ended: bool,
    pub stop: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub seq: Seq,
    pub name: String,
    pub grade: String,
    pub state: String,
    pub result: Option<Value>,
}

/// Everything the views show from the ledger, read in one pass.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// Newest first, at most [`EXEC_LIMIT`].
    pub execs: Vec<Exec>,
    /// Every petition, oldest first.
    pub petitions: Vec<Petition>,
    /// Every logbook entry, in the order written.
    pub log: Vec<Entry>,
    pub tasks: Vec<Task>,
    /// The Task each execution of a run served, by execution.
    pub exec_task: BTreeMap<ExecutionId, TaskId>,
}

impl Snapshot {
    pub fn open_petitions(&self) -> impl Iterator<Item = &Petition> {
        self.petitions.iter().filter(|p| p.answer.is_none())
    }
    pub fn task(&self, id: TaskId) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }
}

pub const EXEC_LIMIT: usize = 400;

/// Where the ledger stands, for the header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    Ok,
    /// No ledger file yet: the engine has not run.
    Missing,
    Error(String),
}

pub struct Reader {
    path: PathBuf,
    conn: Option<Connection>,
    seen: Option<i64>,
    pub health: Health,
}

impl Reader {
    pub fn new(path: &Path) -> Reader {
        Reader {
            path: path.to_path_buf(),
            conn: None,
            seen: None,
            health: Health::Missing,
        }
    }

    /// A fresh snapshot when the ledger changed since the last call (or on the first), `None`
    /// when nothing was committed in between.
    pub fn poll(&mut self) -> Option<Snapshot> {
        match self.try_poll() {
            Ok(snap) => snap,
            Err(e) => {
                self.conn = None;
                self.seen = None;
                self.health = if self.path.exists() {
                    Health::Error(e.to_string())
                } else {
                    Health::Missing
                };
                (self.health == Health::Missing).then_some(Snapshot::default())
            }
        }
    }

    fn try_poll(&mut self) -> rusqlite::Result<Option<Snapshot>> {
        if self.conn.is_none() {
            if !self.path.exists() {
                return Err(rusqlite::Error::InvalidPath(self.path.clone()));
            }
            let conn = Connection::open_with_flags(
                &self.path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            conn.busy_timeout(Duration::from_millis(250))?;
            self.conn = Some(conn);
            self.seen = None;
        }
        let conn = self.conn.as_ref().expect("opened above");
        let version: i64 = conn.pragma_query_value(None, "data_version", |r| r.get(0))?;
        if self.seen == Some(version) {
            return Ok(None);
        }
        let snap = snapshot(conn)?;
        self.seen = Some(version);
        self.health = Health::Ok;
        Ok(Some(snap))
    }

    pub fn conn(&self) -> Option<&Connection> {
        self.conn.as_ref()
    }
}

fn has_table(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [name],
        |_| Ok(()),
    )
    .optional()
    .map(|o| o.is_some())
}

fn snapshot(conn: &Connection) -> rusqlite::Result<Snapshot> {
    let tx = conn.unchecked_transaction()?;
    let mut snap = Snapshot {
        execs: collect(
            &tx,
            &format!("SELECT {EXEC_COLUMNS} FROM executions ORDER BY id DESC LIMIT {EXEC_LIMIT}"),
            [],
            exec_row,
        )?,
        petitions: collect(
            &tx,
            "SELECT id, execution_id, seq, question, answer, answered_at FROM petitions ORDER BY id",
            [],
            petition_row,
        )?,
        log: collect(
            &tx,
            &format!("SELECT {LOG_COLUMNS} FROM logbook ORDER BY id"),
            [],
            entry_row,
        )?,
        ..Snapshot::default()
    };
    if has_table(&tx, "tasks")? {
        snap.tasks = collect(
            &tx,
            "SELECT id, title, serves, status, parent FROM tasks ORDER BY id",
            [],
            task_row,
        )?;
    }
    if has_table(&tx, "run_calls")? {
        let pairs = collect(
            &tx,
            "SELECT rc.execution_id, r.task_id FROM run_calls rc JOIN runs r ON r.id = rc.run_id",
            [],
            |r| Ok((ExecutionId(r.get(0)?), TaskId(r.get(1)?))),
        )?;
        snap.exec_task = pairs.into_iter().collect();
    }
    tx.finish()?;
    Ok(snap)
}

fn collect<T, P: rusqlite::Params>(
    conn: &Connection,
    sql: &str,
    params: P,
    f: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    let mut stmt = conn.prepare(sql)?;
    stmt.query_map(params, f)?.collect()
}

fn parse<T: std::str::FromStr<Err = String>>(i: usize, s: &str) -> rusqlite::Result<T> {
    s.parse().map_err(|e: String| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, e.into())
    })
}

fn json(i: usize, s: Option<String>) -> rusqlite::Result<Option<Value>> {
    s.map(|s| {
        serde_json::from_str(&s).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
        })
    })
    .transpose()
}

const EXEC_COLUMNS: &str =
    "id, status, origin, role, model, started_at, ended_at, plank_set, outcome";

fn exec_row(r: &Row) -> rusqlite::Result<Exec> {
    let planks: Option<Value> = json(7, r.get(7)?)?;
    Ok(Exec {
        id: ExecutionId(r.get(0)?),
        status: parse(1, &r.get::<_, String>(1)?)?,
        origin: parse(2, &r.get::<_, String>(2)?)?,
        role: r.get(3)?,
        model: r.get(4)?,
        started_at: r.get(5)?,
        ended_at: r.get(6)?,
        plank_set: planks
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
            .into_iter()
            .map(|(k, v)| (k, v.as_str().map_or_else(|| v.to_string(), str::to_owned)))
            .collect(),
        outcome: json(8, r.get(8)?)?,
    })
}

fn petition_row(r: &Row) -> rusqlite::Result<Petition> {
    Ok(Petition {
        id: PetitionId(r.get(0)?),
        execution: ExecutionId(r.get(1)?),
        seq: r.get(2)?,
        question: r.get(3)?,
        answer: r.get(4)?,
        answered_at: r.get(5)?,
    })
}

const LOG_COLUMNS: &str = "id, at, watch, kind, text, cites, signer, dream, corrects";

fn entry_row(r: &Row) -> rusqlite::Result<Entry> {
    let cites: Vec<String> = json(5, Some(r.get(5)?))?
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
        .collect();
    let signer: String = r.get(6)?;
    Ok(Entry {
        id: EntryId(r.get(0)?),
        at: r.get(1)?,
        watch: if r.get::<_, String>(2)? == "night" {
            Watch::Night
        } else {
            Watch::Day
        },
        kind: r.get(3)?,
        text: r.get(4)?,
        cites: cites.iter().map(|c| Cite::parse(c)).collect(),
        signer: if signer == theseus_ledger::CAPTAIN {
            Signer::Captain
        } else {
            Signer::Crew(signer)
        },
        dream: r.get(7)?,
        corrects: r.get::<_, Option<i64>>(8)?.map(EntryId),
    })
}

fn task_row(r: &Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: TaskId(r.get(0)?),
        title: r.get(1)?,
        serves: r.get(2)?,
        status: parse(3, &r.get::<_, String>(3)?)?,
        parent: r.get::<_, Option<i64>>(4)?.map(TaskId),
    })
}

fn run_row(r: &Row) -> rusqlite::Result<Run> {
    let stop = json(5, r.get(5)?)?;
    Ok(Run {
        id: r.get(0)?,
        task: TaskId(r.get(1)?),
        model: r.get(2)?,
        world: r.get(3)?,
        ended: r.get::<_, String>(4)? == "ended",
        stop: stop.map(|s| {
            s["reason"]
                .as_str()
                .map_or_else(|| s.to_string(), str::to_owned)
        }),
    })
}

// ── on demand, for the why chain ────────────────────────────────────────────────

pub fn execution(conn: &Connection, id: ExecutionId) -> Option<Exec> {
    conn.query_row(
        &format!("SELECT {EXEC_COLUMNS} FROM executions WHERE id = ?1"),
        [id.0],
        exec_row,
    )
    .optional()
    .ok()
    .flatten()
}

pub fn call(conn: &Connection, id: ExecutionId, seq: Seq) -> Option<Call> {
    conn.query_row(
        "SELECT seq, fn, grade, state, result FROM journal WHERE execution_id = ?1 AND seq = ?2",
        params![id.0, seq],
        |r| {
            Ok(Call {
                seq: r.get(0)?,
                name: r.get(1)?,
                grade: r.get(2)?,
                state: r.get(3)?,
                result: json(4, r.get(4)?)?,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

pub fn calls(conn: &Connection, id: ExecutionId) -> Vec<Call> {
    collect(
        conn,
        "SELECT seq, fn, grade, state, result FROM journal WHERE execution_id = ?1 ORDER BY seq",
        [id.0],
        |r| {
            Ok(Call {
                seq: r.get(0)?,
                name: r.get(1)?,
                grade: r.get(2)?,
                state: r.get(3)?,
                result: json(4, r.get(4)?)?,
            })
        },
    )
    .unwrap_or_default()
}

pub fn petition(conn: &Connection, id: PetitionId) -> Option<Petition> {
    conn.query_row(
        "SELECT id, execution_id, seq, question, answer, answered_at FROM petitions WHERE id = ?1",
        [id.0],
        petition_row,
    )
    .optional()
    .ok()
    .flatten()
}

pub fn entry(conn: &Connection, id: EntryId) -> Option<Entry> {
    conn.query_row(
        &format!("SELECT {LOG_COLUMNS} FROM logbook WHERE id = ?1"),
        [id.0],
        entry_row,
    )
    .optional()
    .ok()
    .flatten()
}

/// The run an execution answered a tool call of, and the Task that run served.
pub fn run_of(conn: &Connection, id: ExecutionId) -> Option<(Run, Task)> {
    if !has_table(conn, "run_calls").unwrap_or(false) {
        return None;
    }
    let run = conn
        .query_row(
            "SELECT r.id, r.task_id, r.model, r.world, r.status, r.stop FROM run_calls rc
             JOIN runs r ON r.id = rc.run_id WHERE rc.execution_id = ?1",
            [id.0],
            run_row,
        )
        .optional()
        .ok()??;
    let task = task(conn, run.task)?;
    Some((run, task))
}

pub fn task(conn: &Connection, id: TaskId) -> Option<Task> {
    if !has_table(conn, "tasks").unwrap_or(false) {
        return None;
    }
    conn.query_row(
        "SELECT id, title, serves, status, parent FROM tasks WHERE id = ?1",
        [id.0],
        task_row,
    )
    .optional()
    .ok()
    .flatten()
}

pub fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        format!("{}…", text.chars().take(max).collect::<String>())
    }
}
