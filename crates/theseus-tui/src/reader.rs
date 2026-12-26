//! The ledger as the TUI sees it: a read-only SQLite connection of its own, polled. The TUI
//! shares no state with the engine; it opens the file read-only and notices commits through
//! `PRAGMA data_version`. Tables a ledger may not have yet (the v2 thread: tasks, runs) read as
//! empty.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use serde_json::Value;
use theseus_lang::{Lang, Phrase};
use theseus_ledger::{
    ActOption, Budgets, Cap, EntryId, ExecutionId, Origin, Part, PetitionId, Proposal, ProposalId,
    Ref, RunId, Seq, Spend, SpendOf, Status, TEND, TaskId, TaskStatus, Tokens,
};

use crate::RECORDS;
use crate::questions::{self, Asked};
use crate::table::{Keyed, Table};
use crate::talk::{self, Conversation};
use crate::when;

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
    pub text: Phrase,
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
    /// `HH:MM` on the operator's clock.
    pub fn time(&self) -> String {
        when::clock(&self.at)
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
    /// Unix seconds of `started_at`, `ended_at`, and the newest journal write.
    pub started: Option<i64>,
    pub ended: Option<i64>,
    pub last_call: Option<i64>,
}

/// How the work went, as a crew's `report` says it.
fn status_of(report: &Value, lang: Lang) -> Option<&str> {
    let status = report["status"].as_str()?;
    let known = status.parse::<TaskStatus>();
    Some(known.map_or(status, |s| s.said(lang)))
}

impl Exec {
    /// The dispatcher's question whether a Task may start.
    pub(crate) fn is_gate(&self) -> bool {
        self.role == "dispatcher"
    }
    /// Why a failed execution failed, in a few words: the error, or the report's summary.
    pub fn cause(&self, lang: Lang) -> Option<String> {
        let o = self.outcome.as_ref()?;
        if let Some(e) = o.get("error") {
            let name = e["name"].as_str().unwrap_or("error");
            return Some(match e["message"].as_str().filter(|m| !m.is_empty()) {
                Some(m) => format!("{name}: {m}"),
                None => name.to_owned(),
            });
        }
        let r = o.pointer("/completion/report")?;
        r["summary"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| status_of(r, lang))
            .map(str::to_owned)
    }

    /// How a finished execution ended, in one line.
    pub fn summary(&self, lang: Lang) -> Option<String> {
        let o = self.outcome.as_ref()?;
        if let Some(r) = o.pointer("/completion/report") {
            let status = status_of(r, lang).unwrap_or("?");
            let summary = r["summary"].as_str().unwrap_or("");
            return Some(lang.why.report(&status, &summary));
        }
        if let Some(v) = o.pointer("/completion/return") {
            return Some(lang.why.returned(&short(&v.to_string(), 60)));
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
    pub question: Phrase,
    pub answer: Option<String>,
    pub answered_at: Option<String>,
    /// It waits for an answer: it has none, and what asked was not stopped.
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: TaskId,
    pub title: String,
    /// The Canon concept the Task serves.
    pub serves: String,
    pub status: TaskStatus,
    pub parent: Option<TaskId>,
    pub created_at: String,
    /// The sovereign stopped it. Its status follows once its crew is back.
    pub stopped: bool,
    /// It is a conversation, which has its own name on the screen.
    pub talk: bool,
}

impl Task {
    /// The name people know it by.
    pub fn called(&self, lang: Lang) -> &str {
        match self.talk {
            true => lang.talk.yours,
            false if self.title == TEND && self.parent.is_none() => lang.talk.tending,
            false => &self.title,
        }
    }

    /// It ended undone because the sovereign stopped it.
    pub fn was_stopped(&self) -> bool {
        self.stopped && matches!(self.status, TaskStatus::Failed | TaskStatus::Blocked)
    }

    /// Where it stands, in a word.
    pub fn stands(&self, lang: Lang) -> &'static str {
        match self.status {
            TaskStatus::Active if self.stopped => lang.stand.stopping,
            _ if self.was_stopped() => lang.stand.stopped,
            status => status.said(lang),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub id: i64,
    pub task: TaskId,
    pub model: String,
    pub world: Option<String>,
    pub ended: bool,
    /// How the loop ended, as it wrote it: `{"reason": "budget", "turns": 3, "spend": …}`.
    pub stop: Option<Value>,
}

/// Today's spend (UTC) against the daily cap: everything, and the dreams' part of it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Today {
    pub cap: Cap,
    pub spent: Spend,
    pub dream: Spend,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub seq: Seq,
    pub name: String,
    pub grade: String,
    pub state: String,
    pub result: Option<Value>,
}

/// A crew's try at a Task.
#[derive(Debug, Clone, PartialEq)]
pub struct Try {
    pub id: RunId,
    pub task: TaskId,
    pub role: String,
    pub started_at: String,
    pub started: Option<i64>,
    pub ended_at: Option<String>,
    /// What it reported at its end, or what ended it.
    pub said: Option<Phrase>,
}

/// Work that is over, however it ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Ended {
    pub task: TaskId,
    pub at: String,
    /// What it reported at its end, or what ended it.
    pub said: Option<Phrase>,
}

impl Ended {
    /// `YYYY-MM-DD`, UTC.
    pub fn day(&self) -> &str {
        self.at.get(..10).unwrap_or(&self.at)
    }
}

/// Everything the views show from the ledger, read in one pass.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    /// Newest first, at most [`EXEC_LIMIT`].
    pub execs: Vec<Exec>,
    /// Those by which the bridge wrote down a decision of the sovereign: the log shows what they
    /// wrote, and they are no work.
    pub records: BTreeSet<ExecutionId>,
    /// Work that was started and that no crew has taken up yet.
    pub unbegun: BTreeSet<TaskId>,
    /// Work offered in any talk that waits for the sovereign to start it, the newest first.
    pub offered: Vec<talk::Offer>,
    /// Every petition, oldest first.
    pub petitions: Table<Petition>,
    /// Those that wait for an answer, oldest first, and the Tasks they are about.
    pub open: Vec<PetitionId>,
    pub asking: BTreeSet<TaskId>,
    /// What else is known about each: its options, the work it is about.
    pub asked: BTreeMap<PetitionId, Asked>,
    /// Those answered since the first line of the talk that is shown: the line each was answered
    /// after, in that order.
    pub answered: Vec<(i64, PetitionId)>,
    /// Every logbook entry, in the order written.
    pub log: Vec<Entry>,
    pub tasks: Table<Task>,
    /// The work under way, oldest first.
    pub active: Vec<TaskId>,
    /// The Tasks that are conversations: what they offered hangs under what it serves.
    pub talks: BTreeSet<TaskId>,
    /// The Task each execution of a run served, by execution.
    pub exec_task: BTreeMap<ExecutionId, TaskId>,
    /// The runs of the waking crew, newest first, at most [`EXEC_LIMIT`].
    pub runs: Vec<Try>,
    /// The run each execution belongs to, by execution.
    pub exec_run: BTreeMap<ExecutionId, RunId>,
    /// The changes to the World that wait for the sovereign, oldest first.
    pub proposals: Vec<Proposal>,
    /// Work begun whose last run has not ended, and work sent out whose crew never began.
    pub open_runs: BTreeSet<TaskId>,
    /// Work whose own run has ended while Tasks it was split into have not.
    pub split: BTreeSet<TaskId>,
    /// The parts of started work that nobody has decided and no card has started yet.
    pub parts: Vec<Part>,
    /// Work that a new try has taken the place of.
    pub tried: BTreeSet<TaskId>,
    /// The Tasks that one which has not started comes after.
    pub after: BTreeMap<TaskId, Vec<TaskId>>,
    /// The conversation opened last.
    pub talk: Conversation,
    /// When the sovereign last wrote something in a talk, whichever it was.
    pub wrote: Option<String>,
    /// `None`: the ledger predates metering.
    pub today: Option<Today>,
    /// Entries of the log that others correct, and by which.
    pub fixes: BTreeMap<EntryId, Vec<EntryId>>,
    /// Work that ended, oldest first, at most [`EXEC_LIMIT`].
    pub ended: Vec<Ended>,
    /// What each change to the World is about: its page, and the title it gives that page.
    pub titles: BTreeMap<ProposalId, (String, Option<String>)>,
    /// When Theseus slept: from, and until, `None` while it still does.
    pub nights: Vec<(String, Option<String>)>,
}

impl Keyed for Task {
    type Id = TaskId;
    fn id(&self) -> TaskId {
        self.id
    }
}

impl Keyed for Petition {
    type Id = PetitionId;
    fn id(&self) -> PetitionId {
        self.id
    }
}

impl Snapshot {
    pub fn open_petitions(&self) -> impl Iterator<Item = &Petition> {
        self.open.iter().filter_map(|id| self.petitions.get(*id))
    }
    /// How many things wait for the sovereign: questions, and changes to the World.
    pub fn needs_you(&self) -> usize {
        self.open.len() + self.proposals.len()
    }
    pub fn task(&self, id: TaskId) -> Option<&Task> {
        self.tasks.get(id)
    }
    /// The sovereign stopped `task`.
    pub fn stopped(&self, task: TaskId) -> bool {
        self.task(task).is_some_and(|t| t.stopped)
    }
    /// The open petition an execution is parked on, if any.
    pub fn asks(&self, exec: ExecutionId) -> Option<&Petition> {
        self.open_petitions().find(|p| p.execution == exec)
    }
}

pub const EXEC_LIMIT: usize = 400;

/// Where the ledger stands, for the header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    Ok,
    /// No ledger file yet: the engine has not run.
    Missing,
    Error(Phrase),
}

pub struct Reader {
    path: PathBuf,
    conn: Option<Connection>,
    /// The `data_version` and the UTC day of the last snapshot: a new day is news, since
    /// today's spend starts over.
    seen: Option<(i64, String)>,
    /// Which file is open: another one may come to lie at the path.
    file: Option<(u64, u64)>,
    pub health: Health,
}

/// The file at `path`, whatever it is called; `None`: there is none.
fn identity(path: &Path) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = path.metadata().ok()?;
        Some((m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    path.exists().then_some((0, 0))
}

impl Reader {
    /// Another process is answering the sovereign now.
    pub fn answered_elsewhere(&self) -> bool {
        theseus_ledger::answered_elsewhere(&self.path)
    }

    pub fn new(path: &Path) -> Reader {
        Reader {
            path: path.to_path_buf(),
            conn: None,
            seen: None,
            file: None,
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
                    Health::Error(e.to_string().into())
                } else {
                    Health::Missing
                };
                (self.health == Health::Missing).then_some(Snapshot::default())
            }
        }
    }

    /// Opens the ledger to be asked, unless it is open. While there is none, what was read last
    /// stays on the screen.
    pub fn open(&mut self) -> rusqlite::Result<()> {
        let there = identity(&self.path);
        if there.is_some() && there != self.file {
            self.conn = None;
            self.file = there;
        }
        if self.conn.is_none() {
            if !self.path.exists() {
                return Err(rusqlite::Error::InvalidPath(self.path.clone()));
            }
            let conn = Connection::open_with_flags(
                &self.path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            theseus_ledger::files::opened(&self.path);
            conn.busy_timeout(Duration::from_millis(250))?;
            self.conn = Some(conn);
            self.seen = None;
        }
        Ok(())
    }

    /// Takes over what another reader of the same ledger found.
    pub fn as_found(&mut self, health: Health) {
        self.health = match health {
            Health::Ok => match self.open() {
                Ok(()) => health,
                Err(e) => Health::Error(e.to_string().into()),
            },
            _ => {
                self.conn = None;
                health
            }
        };
    }

    /// Something was committed since the last poll. This takes no longer the more there is.
    pub fn changed(&self) -> bool {
        let (Some(conn), Some((seen, _))) = (&self.conn, &self.seen) else {
            return false;
        };
        version(conn) != Ok(*seen)
    }

    fn try_poll(&mut self) -> rusqlite::Result<Option<Snapshot>> {
        self.open()?;
        let conn = self.conn.as_ref().expect("opened above");
        let version = version(conn)?;
        let day: String = conn.query_row("SELECT date('now')", [], |r| r.get(0))?;
        let seen = Some((version, day));
        if self.seen == seen {
            return Ok(None);
        }
        let snap = snapshot(conn)?;
        self.seen = seen;
        self.health = Health::Ok;
        Ok(Some(snap))
    }

    /// What the sovereign wrote in this project, the last `most` of it, oldest first.
    pub fn written(&self, most: usize) -> Vec<String> {
        let read = |conn: &Connection| -> rusqlite::Result<Vec<String>> {
            let crews = match has_table(conn, "words")? {
                true => "UNION ALL SELECT text, at FROM words",
                false => "",
            };
            let mut all: Vec<String> = collect(
                conn,
                &format!(
                    "SELECT text, at FROM talk WHERE kind = 'said' {crews}
                     ORDER BY at DESC LIMIT ?1"
                ),
                [most as i64],
                |r| r.get(0),
            )?;
            all.reverse();
            Ok(all)
        };
        self.conn().and_then(|c| read(c).ok()).unwrap_or_default()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn conn(&self) -> Option<&Connection> {
        self.conn.as_ref()
    }
}

/// Another number after every commit of another connection.
fn version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.pragma_query_value(None, "data_version", |r| r.get(0))
}

pub(crate) fn has_table(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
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
        petitions: Table::new(collect(
            &tx,
            &format!(
                "SELECT {} FROM petitions ORDER BY id",
                petition_columns(&tx)?
            ),
            [],
            petition_row,
        )?),
        log: collect(
            &tx,
            &format!("SELECT {} FROM logbook ORDER BY id", log_columns(&tx)?),
            [],
            entry_row,
        )?,
        ..Snapshot::default()
    };
    for begins in RECORDS {
        let ids = collect(
            &tx,
            "SELECT id FROM executions WHERE role = 'operator' AND status = 'done'
               AND substr(code, 1, length(?1)) = ?1",
            [begins],
            |r| r.get(0).map(ExecutionId),
        )?;
        snap.records.extend(ids);
    }
    if has_table(&tx, "tasks")? {
        let tasks = collect(
            &tx,
            &format!(
                "SELECT id, title, serves, {}, parent, created_at FROM tasks ORDER BY id",
                talk::status_of(&tx, "tasks")?
            ),
            [],
            task_row,
        )?;
        snap.tasks = Table::new(called(&tx, tasks)?);
    }
    if has_table(&tx, "conversations")? {
        let ids = collect(&tx, "SELECT task_id FROM conversations", [], |r| {
            Ok(TaskId(r.get(0)?))
        })?;
        snap.talks = ids.into_iter().collect();
        for t in snap.tasks.iter_mut() {
            if snap.talks.contains(&t.id) {
                t.talk = true;
            }
        }
    }
    if has_table(&tx, "run_calls")? {
        let steps = collect(
            &tx,
            "SELECT rc.execution_id, r.task_id, r.id
             FROM run_calls rc JOIN runs r ON r.id = rc.run_id",
            [],
            |r| {
                let id = ExecutionId(r.get(0)?);
                Ok((id, TaskId(r.get(1)?), RunId(r.get(2)?)))
            },
        )?;
        snap.exec_run = steps.iter().map(|(e, _, run)| (*e, *run)).collect();
        snap.exec_task = steps.into_iter().map(|(e, task, _)| (e, task)).collect();
        snap.runs = collect(
            &tx,
            &format!(
                "SELECT id, task_id, role, started_at, CAST(strftime('%s', started_at) AS INTEGER),
                        ended_at, stop
                 FROM runs WHERE origin = 'waking' ORDER BY id DESC LIMIT {EXEC_LIMIT}"
            ),
            [],
            |r| {
                Ok(Try {
                    id: RunId(r.get(0)?),
                    task: TaskId(r.get(1)?),
                    role: r.get(2)?,
                    started_at: r.get(3)?,
                    started: r.get(4)?,
                    ended_at: r.get(5)?,
                    said: match json(6, r.get(6)?)? {
                        Some(stop) => talk::told(&tx, r.get(0)?, &stop)?,
                        None => None,
                    },
                })
            },
        )?;
    }
    let tasks = |sql: &str| -> rusqlite::Result<BTreeSet<TaskId>> {
        Ok(collect(&tx, sql, [], |r| r.get(0).map(TaskId))?
            .into_iter()
            .collect())
    };
    if has_table(&tx, "conversations")? {
        snap.talks = tasks("SELECT task_id FROM conversations")?;
        snap.offered = talk::waiting(&tx)?;
        let last = "SELECT t.id FROM tasks t
             JOIN runs r ON r.id = (SELECT max(id) FROM runs WHERE task_id = t.id)
             WHERE t.status = 'active' AND r.origin = 'waking'
               AND t.id NOT IN (SELECT task_id FROM conversations)";
        snap.open_runs = tasks(&format!("{last} AND r.status = 'running'"))?;
        if has_table(&tx, "dispatches")? {
            snap.open_runs.extend(tasks(
                "SELECT t.id FROM tasks t WHERE t.status = 'active'
                   AND NOT EXISTS (SELECT 1 FROM runs WHERE task_id = t.id)
                   AND EXISTS (SELECT 1 FROM dispatches WHERE task_id = t.id AND decision = 'dispatched')",
            )?);
        }
        snap.split = tasks(&format!(
            "{last} AND r.status = 'ended' AND json_extract(r.stop, '$.reason') <> 'error'
               AND EXISTS (SELECT 1 FROM tasks c WHERE c.parent = t.id
                           AND c.status IN ('proposed', 'active'))"
        ))?;
    }
    if has_table(&tx, "tries")? {
        snap.tried = tasks("SELECT of FROM tries")?;
    }
    if has_table(&tx, "task_deps")? {
        // what waited for an offer waits for the one that took its place
        let waits = match has_table(&tx, "replaced_offers")? {
            true => "task_waits",
            false => "task_deps",
        };
        let after = collect(
            &tx,
            &format!(
                "SELECT d.task_id, d.after FROM {waits} d JOIN tasks t ON t.id = d.task_id
             WHERE t.status = 'proposed' ORDER BY d.after"
            ),
            [],
            |r| Ok((TaskId(r.get(0)?), TaskId(r.get(1)?))),
        )?;
        for (task, before) in after {
            snap.after.entry(task).or_default().push(before);
        }
    }
    if has_table(&tx, "runs")? {
        snap.unbegun = tasks(
            "SELECT id FROM tasks WHERE status = 'active'
               AND NOT EXISTS (SELECT 1 FROM runs WHERE task_id = tasks.id)",
        )?;
    }
    if has_table(&tx, "spend")? {
        snap.today = Some(Today {
            cap: budgets(&tx).daily,
            spent: sum(&tx, SpendOf::Day(None), "")?,
            dream: sum(&tx, SpendOf::Day(None), " AND origin = 'dream'")?,
        });
    }
    let sqlite = |e| match e {
        theseus_ledger::Error::Sqlite(e) => e,
        e => rusqlite::Error::ToSqlConversionFailure(Box::new(e)),
    };
    snap.proposals = theseus_ledger::waiting(&tx).map_err(sqlite)?;
    snap.parts = theseus_ledger::waiting_parts(&tx).map_err(sqlite)?;
    if has_table(&tx, "dream_records")? {
        snap.nights = collect(
            &tx,
            "SELECT record ->> '$.fell_asleep_at', woke_at FROM dream_records
             UNION ALL
             SELECT current ->> '$.fell_asleep_at', NULL FROM dream_state WHERE current IS NOT NULL",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
    }
    snap.titles = theseus_ledger::titles(&tx).map_err(sqlite)?;
    snap.ended = ended(&tx, &snap)?;
    snap.fixes = crate::model::corrections(&snap.log);
    snap.talk = talk::read(&tx)?;
    if snap.talk.id.is_some() {
        let last = "SELECT at FROM talk WHERE kind = 'said' ORDER BY id DESC LIMIT 1";
        snap.wrote = tx.query_row(last, [], |r| r.get(0)).optional()?;
    }
    snap.asked = questions::read(&tx, snap.talk.id)?;
    let first = snap.talk.lines.first().map_or(i64::MAX, |l| l.id);
    let answered = snap.petitions.iter().filter_map(|p| {
        let after = snap.asked.get(&p.id)?.after?;
        (after >= first).then_some((after, p.id))
    });
    snap.answered = answered.collect();
    snap.answered.sort_by_key(|(after, _)| *after);
    let active = |t: &&Task| t.status == TaskStatus::Active && !snap.talks.contains(&t.id);
    snap.active = snap.tasks.iter().filter(active).map(|t| t.id).collect();
    let open = snap.petitions.iter().filter(|p| p.open);
    snap.open = open.map(|p| p.id).collect();
    let about = snap.open.iter().filter_map(|p| snap.asked.get(p)?.work);
    snap.asking = about.collect();
    tx.finish()?;
    Ok(snap)
}

/// The work that is over, and when it was: nothing writes that down for itself. Work ends with the
/// last run of its own and of what it was split into, or when the sovereign stopped it.
fn ended(conn: &Connection, snap: &Snapshot) -> rusqlite::Result<Vec<Ended>> {
    if !has_table(conn, "runs")? {
        return Ok(Vec::new());
    }
    let mut at: BTreeMap<TaskId, String> = BTreeMap::new();
    let mut later = |task: TaskId, when: String| {
        let last = at.entry(task).or_default();
        if *last < when {
            *last = when;
        }
    };
    let row = |r: &Row| Ok((TaskId(r.get(0)?), r.get::<_, String>(1)?));
    let runs = "SELECT task_id, max(ended_at) FROM runs
                WHERE origin = 'waking' AND ended_at IS NOT NULL GROUP BY task_id";
    for (task, when) in collect(conn, runs, [], row)? {
        later(task, when);
    }
    if has_table(conn, "stops")? {
        for (task, when) in collect(conn, "SELECT task_id, at FROM stops", [], row)? {
            later(task, when);
        }
    }
    // a part is written down after what it was split from
    for t in snap.tasks.iter().rev() {
        if let (Some(whole), Some(when)) = (t.parent, at.get(&t.id).cloned())
            && let Some(last) = at.get_mut(&whole)
            && *last < when
        {
            *last = when;
        }
    }
    let over = |t: &&Task| {
        let ended = [
            TaskStatus::Done,
            TaskStatus::Partial,
            TaskStatus::Blocked,
            TaskStatus::Failed,
        ];
        ended.contains(&t.status) && !snap.talks.contains(&t.id)
    };
    let mut out: Vec<Ended> = (snap.tasks.iter().filter(over))
        .filter_map(|t| {
            Some(Ended {
                task: t.id,
                at: at.remove(&t.id)?,
                said: None,
            })
        })
        .collect();
    out.sort_by(|a, b| a.at.cmp(&b.at));
    out.drain(..out.len().saturating_sub(EXEC_LIMIT));
    for e in &mut out {
        if !snap.task(e.task).is_some_and(Task::was_stopped) {
            e.said = talk::report(conn, e.task.0)?;
        }
    }
    Ok(out)
}

pub(crate) fn collect<T, P: rusqlite::Params>(
    conn: &Connection,
    sql: &str,
    params: P,
    f: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    let mut stmt = conn.prepare(sql)?;
    stmt.query_map(params, f)?.collect()
}

pub(crate) fn parse<T: std::str::FromStr<Err = String>>(i: usize, s: &str) -> rusqlite::Result<T> {
    s.parse().map_err(|e: String| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, e.into())
    })
}

pub(crate) fn json(i: usize, s: Option<String>) -> rusqlite::Result<Option<Value>> {
    s.map(|s| {
        serde_json::from_str(&s).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
        })
    })
    .transpose()
}

pub(crate) fn parse_options(i: usize, s: &str) -> rusqlite::Result<Vec<ActOption>> {
    serde_json::from_str(s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    })
}

const EXEC_COLUMNS: &str =
    "id, status, origin, role, model, started_at, ended_at, plank_set, outcome,
     CAST(strftime('%s', started_at) AS INTEGER), CAST(strftime('%s', ended_at) AS INTEGER),
     (SELECT CAST(strftime('%s', MAX(j.at)) AS INTEGER) FROM journal j
      WHERE j.execution_id = executions.id)";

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
        started: r.get(9)?,
        ended: r.get(10)?,
        last_call: r.get(11)?,
    })
}

/// The last says whether it still waits: it has no answer, and what asked was not stopped.
fn petition_columns(conn: &Connection) -> rusqlite::Result<String> {
    let words = theseus_ledger::words_column(conn, "petitions")?;
    Ok(format!(
        "id, execution_id, seq, question, answer, answered_at,
         answer IS NULL AND EXISTS (
           SELECT 1 FROM executions e WHERE e.id = execution_id AND e.status = 'parked'), {words}"
    ))
}

fn petition_row(r: &Row) -> rusqlite::Result<Petition> {
    Ok(Petition {
        id: PetitionId(r.get(0)?),
        execution: ExecutionId(r.get(1)?),
        seq: r.get(2)?,
        question: Phrase::recorded(r.get(3)?, r.get::<_, Option<String>>(7)?.as_deref()),
        answer: r.get(4)?,
        answered_at: r.get(5)?,
        open: r.get(6)?,
    })
}

fn log_columns(conn: &Connection) -> rusqlite::Result<String> {
    let words = theseus_ledger::words_column(conn, "logbook")?;
    Ok(format!(
        "id, at, watch, kind, text, cites, signer, dream, corrects, {words}"
    ))
}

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
        text: Phrase::recorded(r.get(4)?, r.get::<_, Option<String>>(9)?.as_deref()),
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

/// `tasks`, each with what other tables know of it.
fn called(conn: &Connection, mut tasks: Vec<Task>) -> rusqlite::Result<Vec<Task>> {
    let named_in = |table: &str| -> rusqlite::Result<BTreeSet<i64>> {
        if !has_table(conn, table)? {
            return Ok(BTreeSet::new());
        }
        let all = collect(conn, &format!("SELECT task_id FROM {table}"), [], |r| {
            r.get(0)
        })?;
        Ok(all.into_iter().collect())
    };
    let (talks, stops) = (named_in("conversations")?, named_in("stops")?);
    for t in &mut tasks {
        t.stopped = stops.contains(&t.id.0);
        if talks.contains(&t.id.0) {
            t.talk = true;
        }
    }
    Ok(tasks)
}

fn task_row(r: &Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: TaskId(r.get(0)?),
        title: r.get(1)?,
        serves: r.get(2)?,
        status: parse(3, &r.get::<_, String>(3)?)?,
        parent: r.get::<_, Option<i64>>(4)?.map(TaskId),
        created_at: r.get(5)?,
        stopped: false,
        talk: false,
    })
}

fn run_row(r: &Row) -> rusqlite::Result<Run> {
    Ok(Run {
        id: r.get(0)?,
        task: TaskId(r.get(1)?),
        model: r.get(2)?,
        world: r.get(3)?,
        ended: r.get::<_, String>(4)? == "ended",
        stop: json(5, r.get(5)?)?,
    })
}

// ── spend and budgets, as theseus-ledger's `spend.rs` reads them ─────────────────

/// What the requests of `of` spent together, `and` narrowing them further.
fn sum(conn: &Connection, of: SpendOf<'_>, and: &str) -> rusqlite::Result<Spend> {
    use rusqlite::types::Value::{Integer, Text};
    let (filter, key) = match of {
        SpendOf::Day(day) => (
            "at >= date(?1) AND at < date(?1, '+1 day')",
            Text(day.unwrap_or("now").to_owned()),
        ),
        SpendOf::Task(TaskId(id)) => (
            "run_id IN (SELECT id FROM runs WHERE task_id = ?1)",
            Integer(id),
        ),
        SpendOf::Run(RunId(id)) => ("run_id = ?1", Integer(id)),
        SpendOf::Execution(ExecutionId(id)) => ("execution_id = ?1", Integer(id)),
    };
    conn.query_row(
        &format!(
            "SELECT count(*), coalesce(sum(input), 0), coalesce(sum(output), 0),
                    coalesce(sum(cache_read), 0), coalesce(sum(cache_write), 0),
                    coalesce(sum(cost), 0.0), count(*) - count(cost)
             FROM spend WHERE {filter}{and}"
        ),
        [key],
        |r| {
            Ok(Spend {
                requests: r.get(0)?,
                tokens: Tokens {
                    input: r.get(1)?,
                    output: r.get(2)?,
                    cache_read: r.get(3)?,
                    cache_write: r.get(4)?,
                },
                cost: r.get(5)?,
                unpriced: r.get(6)?,
            })
        },
    )
}

/// What `of` spent; nothing on a ledger that predates metering.
pub fn spend(conn: &Connection, of: SpendOf<'_>) -> Spend {
    if !has_table(conn, "spend").unwrap_or(false) {
        return Spend::default();
    }
    sum(conn, of, "").unwrap_or_default()
}

/// The budgets in force: the newest set. Nothing is capped when none were ever set.
pub fn budgets(conn: &Connection) -> Budgets {
    conn.query_row(
        "SELECT limits FROM budgets ORDER BY id DESC LIMIT 1",
        [],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .and_then(|limits| serde_json::from_str(&limits).ok())
    .unwrap_or_default()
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

/// Whether execution `id` is parked on a petition nobody has answered yet.
pub fn waits(conn: &Connection, id: ExecutionId) -> bool {
    conn.query_row(
        "SELECT 1 FROM petitions p JOIN executions e ON e.id = p.execution_id
         WHERE e.id = ?1 AND e.status = 'parked' AND p.answer IS NULL",
        [id.0],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

/// The petition asked at call `seq` of execution `id`, if one was.
pub fn petition_at(conn: &Connection, id: ExecutionId, seq: Seq) -> Option<Petition> {
    let columns = petition_columns(conn).ok()?;
    conn.query_row(
        &format!("SELECT {columns} FROM petitions WHERE execution_id = ?1 AND seq = ?2"),
        params![id.0, seq],
        petition_row,
    )
    .optional()
    .ok()
    .flatten()
}

pub fn petition(conn: &Connection, id: PetitionId) -> Option<Petition> {
    let columns = petition_columns(conn).ok()?;
    conn.query_row(
        &format!("SELECT {columns} FROM petitions WHERE id = ?1"),
        [id.0],
        petition_row,
    )
    .optional()
    .ok()
    .flatten()
}

pub fn entry(conn: &Connection, id: EntryId) -> Option<Entry> {
    let columns = log_columns(conn).ok()?;
    conn.query_row(
        &format!("SELECT {columns} FROM logbook WHERE id = ?1"),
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
    let status = talk::status_of(conn, "tasks").ok()?;
    conn.query_row(
        &format!("SELECT id, title, serves, {status}, parent, created_at FROM tasks WHERE id = ?1"),
        [id.0],
        task_row,
    )
    .and_then(|t| called(conn, vec![t]))
    .ok()?
    .pop()
}

pub fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        format!("{}…", text.chars().take(max).collect::<String>())
    }
}
