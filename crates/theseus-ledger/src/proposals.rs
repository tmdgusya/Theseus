//! Canon change proposals: what was asked, what was decided, and how the change reached the Canon
//! (spec/Canon.tla). The functions that read take a connection, so a reader that opened the file
//! read-only sees what the ledger sees, on a ledger older than decisions too.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;
use theseus_lang::Phrase;

use crate::{
    Decider, Error, ExecutionId, Ledger, ProposalAuthor, ProposalId, Ref, Result, Seq, Verdict,
};

/// What the logbook line of a change says, besides where it is, when its commit does not hold the
/// text that was approved.
pub const ALTERED: &str = "It is not word for word what was approved";

/// What the target read like when the change was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Base {
    /// Recorded before bases were kept.
    Unknown,
    /// There was no such file.
    Absent,
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewProposal {
    pub execution: ExecutionId,
    pub seq: Seq,
    pub target: String,
    pub change: Value,
    pub rationale: String,
    /// Charter article 1 applies: the change touches Philosophy or the Vision.
    pub sovereign: bool,
    pub author: ProposalAuthor,
    /// The target's text the change was made against; `None`: there was no such file.
    pub base: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProposalDecision {
    pub verdict: Verdict,
    pub by: Decider,
    pub reason: Option<String>,
    /// The mark its commit carries.
    pub mark: String,
    pub at: String,
}

/// How far an approved change got on its way into the Canon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inscription {
    /// These files, by the SHA-256 of what they were to hold, were about to be written. Seen from
    /// outside the pen: it is being written now, or a crash cut it off.
    Begun(BTreeMap<String, String>),
    Applied {
        commit: String,
    },
    /// The change no longer fits. The proposal has ended.
    Refused(Phrase),
    /// It could not be written this time.
    Failed(Phrase),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub id: ProposalId,
    pub execution: ExecutionId,
    pub seq: Seq,
    pub target: String,
    /// The change as the script gave it: `{op, id, text}` or `{op, id, supersededBy}`.
    pub change: Value,
    pub rationale: String,
    pub sovereign: bool,
    pub author: ProposalAuthor,
    pub base: Base,
    pub at: String,
    pub decision: Option<ProposalDecision>,
    /// The last thing known of its inscription, and when.
    pub inscription: Option<(Inscription, String)>,
}

/// The `title:` in the frontmatter of a page.
fn title_in(page: &str) -> Option<&str> {
    let title = page
        .lines()
        .skip(1)
        .take_while(|l| l.trim_end() != "---")
        .find_map(|l| l.strip_prefix("title:"))?;
    Some(title.trim().trim_matches(['"', '\''])).filter(|t| !t.is_empty())
}

/// The page every proposal is about, and its title at that time: as the change writes it, or as the
/// page had it when the change writes none.
pub fn titles(conn: &Connection) -> Result<BTreeMap<ProposalId, (String, Option<String>)>> {
    if !has_table(conn, "proposals")? {
        return Ok(BTreeMap::new());
    }
    // a title stands at the head of a page: the rest of a long one is not read
    let text = match has_table(conn, "inscriptions")? {
        true => "coalesce(change ->> '$.text', base ->> '$')",
        false => "change ->> '$.text'", // from before the page of then was kept
    };
    let sql = format!("SELECT id, target, substr({text}, 1, 4000) FROM proposals");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |r| {
        let text: Option<String> = r.get(2)?;
        let title = text.as_deref().and_then(title_in).map(str::to_owned);
        Ok((ProposalId(r.get(0)?), (r.get(1)?, title)))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

impl Proposal {
    /// `create`, `update` or `deprecate`.
    pub fn op(&self) -> &str {
        self.change["op"].as_str().unwrap_or("change")
    }

    /// The `title:` in the frontmatter of the text it would write.
    pub fn title(&self) -> Option<&str> {
        title_in(self.change["text"].as_str()?)
    }

    pub fn approved(&self) -> bool {
        self.decision
            .as_ref()
            .is_some_and(|d| d.verdict == Verdict::Approved)
    }

    /// Approved, and neither in the Canon nor refused yet (Canon.tla `told[p] = "none"`).
    pub fn unfinished(&self) -> bool {
        let ended = matches!(
            self.inscription,
            Some((Inscription::Applied { .. } | Inscription::Refused(_), _))
        );
        self.approved() && !ended
    }

    /// The sovereign has something to do about it: decide it, or see why it is not in the Canon.
    /// Their own change they do not decide.
    pub fn waits(&self) -> bool {
        self.unfinished() || (self.decision.is_none() && self.author != ProposalAuthor::Human)
    }

    /// Nobody can tell whether the target changed since, so it cannot be approved. A creation's
    /// base needs no record: it was accepted because there was no such file.
    pub fn baseless(&self) -> bool {
        self.base == Base::Unknown && self.op() != "create"
    }

    /// Where the proposal stands now, and since when; `None` while it is open.
    pub fn settled_at(&self) -> Option<&str> {
        let decision = self.decision.as_ref()?;
        match &self.inscription {
            Some((Inscription::Applied { .. } | Inscription::Refused(_), at)) => Some(at),
            _ => Some(&decision.at),
        }
    }
}

/// A page as the sovereign last decided it.
#[derive(Debug, Clone, PartialEq)]
pub struct Decided {
    pub proposal: ProposalId,
    pub page: String,
    pub change: Value,
    /// When they approved it.
    pub at: String,
}

/// The last change to each page that the sovereign decided, the newest first. A change that was not
/// theirs to decide does not count, whatever it did to the page.
pub fn decided(conn: &Connection) -> Result<Vec<Decided>> {
    if !has_table(conn, "inscriptions")? {
        return Ok(Vec::new());
    }
    // in the order they were begun, each with the pen: a crash may delay when the end of one is told
    let mut stmt = conn.prepare(
        "WITH known AS (
           SELECT p.id, p.target, p.change, d.at, max(b.id) AS place
           FROM proposals p JOIN proposal_decisions d ON d.proposal = p.id
           JOIN inscriptions b ON b.proposal = p.id AND b.state = 'begun'
           WHERE d.decided_by = 'human'
             AND EXISTS (SELECT 1 FROM inscriptions WHERE proposal = p.id AND state = 'applied')
           GROUP BY p.id)
         SELECT id, target, change, at FROM known k
         WHERE place = (SELECT max(place) FROM known WHERE target = k.target)
         ORDER BY place DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        let row = (r.get(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?);
        Ok(row)
    })?;
    rows.map(|r| {
        let (id, page, change, at) = r?;
        Ok(Decided {
            proposal: ProposalId(id),
            page,
            change: serde_json::from_str(&change)?,
            at,
        })
    })
    .collect()
}

const COLUMNS: &str =
    "p.id, p.execution_id, p.seq, p.target, p.change, p.rationale, p.sovereign, p.at,
     p.author, p.base, d.verdict, d.decided_by, d.reason, d.mark, d.at,
     i.state, i.files, i.commit_id, i.error, i.at, i.words
     FROM proposals p
     LEFT JOIN proposal_decisions d ON d.proposal = p.id
     LEFT JOIN inscriptions i ON i.id = (SELECT max(id) FROM inscriptions WHERE proposal = p.id)";

/// The same columns on a ledger from before decisions were kept.
const OLD_COLUMNS: &str =
    "p.id, p.execution_id, p.seq, p.target, p.change, p.rationale, p.sovereign, p.at,
     'crew', NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL
     FROM proposals p";

/// The column of `table` that has its text in every language of the bridge, or `NULL` in a ledger
/// from before there was one.
pub fn words_column(conn: &Connection, table: &str) -> rusqlite::Result<&'static str> {
    let sql = "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = 'words')";
    let has: bool = conn.query_row(sql, [table], |r| r.get(0))?;
    Ok(if has { "words" } else { "NULL" })
}

pub(crate) fn has_table(conn: &Connection, name: &str) -> Result<bool> {
    let found = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |_| Ok(()),
        )
        .optional()?;
    Ok(found.is_some())
}

/// [`Proposal::waits`], for the query.
const WAITS: &str = "(d.proposal IS NULL AND p.author <> 'human')
     OR (d.verdict = 'approved' AND coalesce(i.state, 'begun') IN ('begun', 'failed'))";

/// The proposals that wait for the sovereign, oldest first; none on a ledger older than proposals.
pub fn waiting(conn: &Connection) -> Result<Vec<Proposal>> {
    read(conn, None, true)
}

pub fn proposal(conn: &Connection, id: ProposalId) -> Result<Option<Proposal>> {
    Ok(read(conn, Some(id), false)?.pop())
}

fn read(conn: &Connection, id: Option<ProposalId>, waiting: bool) -> Result<Vec<Proposal>> {
    if !has_table(conn, "proposals")? {
        return Ok(Vec::new());
    }
    let decided = has_table(conn, "proposal_decisions")?;
    let columns = match (decided, words_column(conn, "inscriptions")?) {
        (true, "NULL") => COLUMNS.replace("i.words", "NULL"),
        (true, _) => COLUMNS.to_owned(),
        (false, _) => OLD_COLUMNS.to_owned(),
    };
    // nothing was ever decided on the older ledger
    let filter = if waiting && decided { WAITS } else { "true" };
    let mut stmt = conn.prepare(&format!(
        "SELECT {columns} WHERE (?1 IS NULL OR p.id = ?1) AND ({filter}) ORDER BY p.id"
    ))?;
    let rows = stmt.query_map([id.map(|p| p.0)], |row| Ok(proposal_row(row)))?;
    rows.map(|r| r?).collect()
}

fn proposal_row(row: &Row) -> Result<Proposal> {
    let base = match row.get::<_, Option<String>>(9)? {
        None => Base::Unknown,
        Some(json) => match serde_json::from_str(&json)? {
            Some(text) => Base::Text(text),
            None => Base::Absent,
        },
    };
    let decision = match row.get::<_, Option<String>>(10)? {
        None => None,
        Some(verdict) => Some(ProposalDecision {
            verdict: verdict.parse().map_err(Error::Invalid)?,
            by: row.get::<_, String>(11)?.parse().map_err(Error::Invalid)?,
            reason: row.get(12)?,
            mark: row.get(13)?,
            at: row.get(14)?,
        }),
    };
    let inscription = match row.get::<_, Option<String>>(15)?.as_deref() {
        None => None,
        Some("begun") => Some(Inscription::Begun(serde_json::from_str(
            &row.get::<_, String>(16)?,
        )?)),
        Some("applied") => Some(Inscription::Applied {
            commit: row.get(17)?,
        }),
        Some(refused) => {
            let words: Option<String> = row.get(20)?;
            let why = Phrase::recorded(row.get(18)?, words.as_deref());
            Some(match refused == "refused" {
                true => Inscription::Refused(why),
                false => Inscription::Failed(why),
            })
        }
    };
    Ok(Proposal {
        id: ProposalId(row.get(0)?),
        execution: ExecutionId(row.get(1)?),
        seq: row.get(2)?,
        target: row.get(3)?,
        change: serde_json::from_str(&row.get::<_, String>(4)?)?,
        rationale: row.get(5)?,
        sovereign: row.get(6)?,
        at: row.get(7)?,
        author: row.get::<_, String>(8)?.parse().map_err(Error::Invalid)?,
        base,
        decision,
        inscription: inscription
            .map(|i| Ok::<_, Error>((i, row.get(19)?)))
            .transpose()?,
    })
}

impl Ledger {
    /// Idempotent per `(execution, seq)`: a repeated call returns the first proposal's id.
    pub fn record_proposal(&self, p: &NewProposal) -> Result<ProposalId> {
        self.conn.execute(
            "INSERT OR IGNORE INTO proposals (execution_id, seq, target, change, rationale, sovereign, author, base)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                p.execution.0,
                p.seq,
                p.target,
                p.change.to_string(),
                p.rationale,
                p.sovereign,
                p.author.as_str(),
                Value::from(p.base.clone()).to_string(),
            ],
        )?;
        let id = self.conn.query_row(
            "SELECT id FROM proposals WHERE execution_id = ?1 AND seq = ?2",
            params![p.execution.0, p.seq],
            |r| r.get(0),
        )?;
        Ok(ProposalId(id))
    }

    /// [`decided`].
    pub fn decided(&self) -> Result<Vec<Decided>> {
        decided(&self.conn)
    }

    /// Every proposal, oldest first.
    pub fn proposals(&self) -> Result<Vec<Proposal>> {
        read(&self.conn, None, false)
    }

    pub fn proposal(&self, id: ProposalId) -> Result<Proposal> {
        proposal(&self.conn, id)?.ok_or_else(|| Error::Missing(id.to_string()))
    }

    /// Records the decision on an open proposal: Canon.tla `Approve` or `Reject`. It is final, and
    /// the sovereign's own goes into the logbook with it.
    pub fn decide_proposal(
        &self,
        id: ProposalId,
        verdict: Verdict,
        by: Decider,
        reason: Option<&str>,
    ) -> Result<()> {
        let tx = self.write()?;
        let p = proposal(&tx, id)?.ok_or_else(|| Error::Missing(id.to_string()))?;
        if let Some(d) = p.decision {
            return Err(Error::Told(Phrase::of(|l| match d.verdict {
                Verdict::Approved => l.records.approved(&id),
                Verdict::Rejected => l.records.rejected(&id),
            })));
        }
        tx.execute(
            "INSERT INTO proposal_decisions (proposal, verdict, decided_by, reason) VALUES (?1, ?2, ?3, ?4)",
            params![id.0, verdict.as_str(), by.as_str(), reason],
        )?;
        if by == Decider::Human {
            let why = reason.map(|r| format!(": {r}")).unwrap_or_default();
            let text = format!(
                "Captain's decision on {id} (to {} {}): {verdict}{why}",
                p.op(),
                p.target
            );
            self.log_captain(&tx, Ref::Proposal(id), &text)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Records a step of an approved proposal's way into the Canon.
    pub fn record_inscription(&self, id: ProposalId, step: &Inscription) -> Result<()> {
        let (state, files, commit, error) = match step {
            Inscription::Begun(files) => ("begun", Some(serde_json::to_string(files)?), None, None),
            Inscription::Applied { commit } => ("applied", None, Some(commit), None),
            Inscription::Refused(why) => ("refused", None, None, Some(why)),
            Inscription::Failed(why) => ("failed", None, None, Some(why)),
        };
        self.conn.execute(
            "INSERT INTO inscriptions (proposal, state, files, commit_id, error, words)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                id.0,
                state,
                files,
                commit,
                error.map(Phrase::en),
                error.and_then(Phrase::record)
            ],
        )?;
        Ok(())
    }

    /// Every set of files an attempt at `id` was about to write: what a crash may have left.
    pub fn begun(&self, id: ProposalId) -> Result<Vec<BTreeMap<String, String>>> {
        let mut stmt = self.conn.prepare(
            "SELECT files FROM inscriptions WHERE proposal = ?1 AND state = 'begun' ORDER BY id",
        )?;
        let rows = stmt.query_map([id.0], |r| r.get::<_, String>(0))?;
        rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
    }

    /// When the logbook last heard of `id` from a line `signer` signed, if it has.
    pub fn told_of(&self, id: ProposalId, signer: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row(
            "SELECT max(at) FROM logbook
             WHERE signer = ?2 AND EXISTS (SELECT 1 FROM json_each(cites) WHERE value = ?1)",
            params![id.to_string(), signer],
            |r| r.get(0),
        )?)
    }
}
