//! What a run was held to: the rules the user keeps, as its crew was told them.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::proposals::has_table;
use crate::{Ledger, Result, RunId, TaskId};

/// A rule as a crew was told it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// Its page in the World.
    pub id: String,
    /// The whole of it, on one line.
    pub line: String,
    /// What the work has to be for it to hold.
    pub when: String,
    /// The message the user said it in.
    pub said_in: Option<String>,
}

impl Rule {
    /// The rule and the message that taught it, for the reason behind a piece of work. `all`: what
    /// `when` is of a rule for every piece of work.
    pub fn reason(&self, all: &str) -> String {
        let when = Some(&self.when).filter(|w| *w != all);
        let when = when.map_or_else(String::new, |w| format!("when {w}: "));
        let from = self.said_in.as_ref();
        let from = from.map_or_else(String::new, |m| format!(" · you said it in {m}"));
        format!("{when}{}{from}", self.line)
    }
}

/// What a run was told that its work is held to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Held {
    /// The commit the World stood at, if it is in git.
    pub commit: Option<String>,
    pub rules: Vec<Rule>,
}

/// What the crew of `task` was told that its work is held to, the last time one was told; nothing
/// for work from before that was kept.
pub fn held_to(conn: &Connection, task: TaskId) -> Result<Option<Held>> {
    if !has_table(conn, "run_worlds")? {
        return Ok(None);
    }
    let row = conn
        .query_row(
            "SELECT w.commit_id, w.rules FROM run_worlds w JOIN runs r ON r.id = w.run_id
             WHERE r.task_id = ?1 ORDER BY r.id DESC LIMIT 1",
            [task.0],
            |r| Ok((r.get(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    row.map(|(commit, rules)| {
        Ok(Held {
            commit,
            rules: serde_json::from_str(&rules)?,
        })
    })
    .transpose()
}

impl Ledger {
    /// Writes down what `run` is held to. What it was told first stands.
    pub fn hold_to(&self, run: RunId, held: &Held) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO run_worlds (run_id, commit_id, rules) VALUES (?1, ?2, ?3)",
            params![run.0, held.commit, serde_json::to_string(&held.rules)?],
        )?;
        Ok(())
    }

    /// [`held_to`].
    pub fn held_to(&self, task: TaskId) -> Result<Option<Held>> {
        held_to(&self.conn, task)
    }
}
