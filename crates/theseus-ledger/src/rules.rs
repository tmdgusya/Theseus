//! What a run was held to: the rules the user keeps, as its crew was told them. And what they
//! picked about a page that says something else than this ledger knows (`schema_v20.sql`).

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::proposals::has_table;
use crate::{Error, Ledger, ProposalId, Result, RulePickId, RunId, TaskId};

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

/// What a page says that a card shows as a rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleWords {
    pub said: String,
    pub means: Option<String>,
    pub when: String,
}

/// What the user picks about one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RulePick {
    /// Work is held to these words of the page from now on.
    Hold(RuleWords),
    /// The page stays as it is, and holds nothing.
    Leave,
    /// The page is to read again as they decided it.
    Restore,
    /// The rule holds no more.
    Drop,
}

/// The page a pick is about, as the card showed it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Seen {
    pub page: String,
    /// The SHA-256 of its text; empty when there was no such file.
    pub hash: String,
    /// The change that made it a rule; `None`: nobody picked it here.
    pub decided: Option<ProposalId>,
}

/// One pick about one page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickedPage {
    pub id: RulePickId,
    pub seen: Seen,
    pub pick: RulePick,
    pub at: String,
}

/// Every such pick, oldest first; none on a ledger from before.
pub fn rule_picks(conn: &Connection) -> Result<Vec<PickedPage>> {
    if !has_table(conn, "rule_picks")? {
        return Ok(Vec::new());
    }
    let mut stmt =
        conn.prepare("SELECT id, page, hash, decided, pick, rule, at FROM rule_picks ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        let seen = Seen {
            page: r.get(1)?,
            hash: r.get(2)?,
            decided: r.get::<_, Option<i64>>(3)?.map(ProposalId),
        };
        let (pick, rule): (String, Option<String>) = (r.get(4)?, r.get(5)?);
        Ok((RulePickId(r.get(0)?), seen, pick, rule, r.get(6)?))
    })?;
    rows.map(|r| {
        let (id, seen, pick, rule, at) = r?;
        let pick = match (pick.as_str(), rule) {
            ("hold", Some(rule)) => RulePick::Hold(serde_json::from_str(&rule)?),
            ("leave", _) => RulePick::Leave,
            ("restore", _) => RulePick::Restore,
            ("drop", _) => RulePick::Drop,
            (other, _) => return Err(Error::Invalid(format!("unknown pick {other:?}"))),
        };
        Ok(PickedPage { id, seen, pick, at })
    })
    .collect()
}

impl Ledger {
    /// Writes down what the user picked on one card, all of it or nothing.
    pub fn pick_rules(&self, picks: &[(Seen, RulePick)]) -> Result<Vec<RulePickId>> {
        let tx = self.write()?;
        let mut ids = Vec::new();
        for (seen, pick) in picks {
            let (word, rule) = match pick {
                RulePick::Hold(rule) => ("hold", Some(serde_json::to_string(rule)?)),
                RulePick::Leave => ("leave", None),
                RulePick::Restore => ("restore", None),
                RulePick::Drop => ("drop", None),
            };
            tx.execute(
                "INSERT INTO rule_picks (page, hash, decided, pick, rule) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![seen.page, seen.hash, seen.decided.map(|p| p.0), word, rule],
            )?;
            ids.push(RulePickId(tx.last_insert_rowid()));
        }
        tx.commit()?;
        Ok(ids)
    }

    /// [`rule_picks`].
    pub fn rule_picks(&self) -> Result<Vec<PickedPage>> {
        rule_picks(&self.conn)
    }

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
