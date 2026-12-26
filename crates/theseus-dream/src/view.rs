//! What a dream reads of the ledger: a read-only connection whose queries are pinned to
//! `origin = 'waking'`. A [`Waking`] can only come from a row that is a waking execution, so a
//! phase that takes `Waking`s cannot be handed a dream's own execution (fantasy-tasks.md §1,
//! rule 2: dreams never become knowledge).

use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use theseus_host::{CallResult, Completion, ReportStatus, RunOutcome};
use theseus_ledger::{ExecutionId, Origin, PetitionId, RunId, Seq, Status, TaskId};

use crate::DreamError;

/// A finished waking execution.
#[derive(Clone, Debug, PartialEq)]
pub struct Waking {
    id: ExecutionId,
    status: Status,
    code: String,
    outcome: Option<RunOutcome>,
    ended_at: String,
    task: Option<TaskId>,
    serves: Option<String>,
}

impl Waking {
    pub fn id(&self) -> ExecutionId {
        self.id
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn outcome(&self) -> Option<&RunOutcome> {
        self.outcome.as_ref()
    }

    pub fn ended_at(&self) -> &str {
        &self.ended_at
    }

    /// The Task the execution worked on, when it ran inside a run.
    pub fn task(&self) -> Option<TaskId> {
        self.task
    }

    /// The Goal the execution's Task served, when it ran inside a run.
    pub fn serves(&self) -> Option<&str> {
        self.serves.as_deref()
    }

    /// Ended `done`, and its report (if it reported) said `done`.
    pub fn succeeded(&self) -> bool {
        match &self.outcome {
            Some(RunOutcome::Done { completion, .. }) => match completion {
                Completion::Return(_) => true,
                Completion::Report(r) => r.status == ReportStatus::Done,
            },
            _ => false,
        }
    }
}

/// A host call of a waking execution that came back as an error.
#[derive(Clone, Debug, PartialEq)]
pub struct FailedCall {
    pub execution: ExecutionId,
    pub seq: Seq,
    pub name: String,
    pub error: String,
    pub message: String,
}

/// A petition of a waking execution the sovereign answered with something other than `approve`.
#[derive(Clone, Debug, PartialEq)]
pub struct Declined {
    pub petition: PetitionId,
    pub question: String,
    pub answer: String,
}

pub struct LedgerView {
    conn: Connection,
}

const WAKING_COLUMNS: &str =
    "e.id, e.origin, e.status, e.code, e.outcome, e.ended_at, t.serves, t.id";
const WAKING_FROM: &str = "executions e
    LEFT JOIN run_calls rc ON rc.execution_id = e.id
    LEFT JOIN runs r ON r.id = rc.run_id
    LEFT JOIN tasks t ON t.id = r.task_id";
const FINISHED: &str = "e.status IN ('done', 'failed', 'diverged') AND e.ended_at IS NOT NULL";

fn waking_row(row: &Row) -> Result<Waking, DreamError> {
    let id = ExecutionId(row.get(0)?);
    let origin: String = row.get(1)?;
    if origin != Origin::Waking.as_str() {
        return Err(DreamError::NotWaking(id.to_string()));
    }
    let outcome: Option<String> = row.get(4)?;
    Ok(Waking {
        id,
        status: row
            .get::<_, String>(2)?
            .parse()
            .map_err(DreamError::Parse)?,
        code: row.get(3)?,
        // An outcome this binary cannot read is no evidence; the execution still counts.
        outcome: outcome.and_then(|o| serde_json::from_str(&o).ok()),
        ended_at: row.get(5)?,
        serves: row.get(6)?,
        task: row.get::<_, Option<i64>>(7)?.map(TaskId),
    })
}

impl LedgerView {
    /// A read-only connection to the ledger at `path`. Open the [`crate::Store`] first: the
    /// queries read which executions earlier dreams digested.
    pub fn open(path: &Path) -> Result<LedgerView, DreamError> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        theseus_ledger::files::opened(path);
        conn.busy_timeout(theseus_ledger::patience())?;
        conn.pragma_update(None, "query_only", true)?;
        Ok(LedgerView { conn })
    }

    fn waking(&self, filter: &str, args: impl rusqlite::Params) -> Result<Vec<Waking>, DreamError> {
        let sql = format!(
            "SELECT {WAKING_COLUMNS} FROM {WAKING_FROM}
             WHERE e.origin = 'waking' AND {FINISHED} AND {filter} ORDER BY e.id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(args, |row| Ok(waking_row(row)))?;
        rows.map(|r| r?).collect()
    }

    /// Waking executions that ended by `until` and that no dream has digested, plus those `run`
    /// itself digested: a dream that yields and resumes reads the same experience again.
    pub fn to_digest(&self, until: &str, run: RunId) -> Result<Vec<Waking>, DreamError> {
        self.waking(
            "e.ended_at <= ?1 AND (e.id NOT IN (SELECT execution_id FROM dream_digested)
                OR e.id IN (SELECT execution_id FROM dream_digested WHERE run_id = ?2))",
            params![until, run.0],
        )
    }

    /// Every waking execution that ended by `until`, digested or not.
    pub fn finished_by(&self, until: &str) -> Result<Vec<Waking>, DreamError> {
        self.waking("e.ended_at <= ?1", [until])
    }

    /// Every waking execution that ended by `until` and succeeded: the scripts habits form from.
    pub fn successes(&self, until: &str) -> Result<Vec<Waking>, DreamError> {
        Ok(self
            .waking("e.status = 'done' AND e.ended_at <= ?1", [until])?
            .into_iter()
            .filter(Waking::succeeded)
            .collect())
    }

    /// How many waking executions finished after `after` (all of them, with `None`).
    pub fn finished_after(&self, after: Option<&str>) -> Result<u64, DreamError> {
        Ok(self.conn.query_row(
            &format!(
                "SELECT count(*) FROM executions e
                 WHERE e.origin = 'waking' AND {FINISHED} AND (?1 IS NULL OR e.ended_at > ?1)"
            ),
            [after],
            |r| r.get(0),
        )?)
    }

    /// The host calls of `execution` that returned an error, in call order.
    pub fn failed_calls(&self, execution: &Waking) -> Result<Vec<FailedCall>, DreamError> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, fn, result FROM journal
             WHERE execution_id = ?1 AND state = 'done' ORDER BY seq",
        )?;
        let rows = stmt.query_map([execution.id.0], |r| {
            Ok((
                r.get::<_, Seq>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (seq, name, result) = row?;
            if let Ok(CallResult::Err(e)) = serde_json::from_str::<CallResult>(&result) {
                out.push(FailedCall {
                    execution: execution.id,
                    seq,
                    name,
                    error: e.name,
                    message: e.message,
                });
            }
        }
        Ok(out)
    }

    /// The petitions of `execution` the sovereign answered with anything but `approve`.
    pub fn declined(&self, execution: &Waking) -> Result<Vec<Declined>, DreamError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, question, answer FROM petitions
             WHERE execution_id = ?1 AND answer IS NOT NULL AND answer <> 'approve'
               AND answer NOT LIKE 'approve:%' ORDER BY id",
        )?;
        let rows = stmt.query_map([execution.id.0], |r| {
            Ok(Declined {
                petition: PetitionId(r.get(0)?),
                question: r.get(1)?,
                answer: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The standing Task titled `title`: the oldest top-level Task no script proposed.
    pub fn standing_task(&self, title: &str) -> Result<Option<TaskId>, DreamError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM tasks
                 WHERE title = ?1 AND parent IS NULL AND created_by_execution IS NULL
                 ORDER BY id LIMIT 1",
                [title],
                |r| r.get(0).map(TaskId),
            )
            .optional()?)
    }

    /// A dream run of `task` still open and not yet on record: one this keeper started and left
    /// behind before it could note it. Only one dream runs at a time, so it is this dream's.
    pub fn open_dream_run(&self, task: TaskId) -> Result<Option<RunId>, DreamError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM runs
                 WHERE task_id = ?1 AND origin = 'dream' AND status = 'running'
                   AND id NOT IN (SELECT run_id FROM dream_records)
                 ORDER BY id DESC LIMIT 1",
                [task.0],
                |r| r.get(0).map(RunId),
            )
            .optional()?)
    }
}
