//! The conversation as the ledger holds it: what was said, what Theseus answered, the work it
//! offered and what became of it (`spec/Conversation.tla`).

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;
use theseus_ledger::{
    MessageId, ModeChangeId, PetitionId, ProposalId, Ref, TalkKind, TaskId, TaskStatus,
};

use crate::acts::{self, Act, State};
use crate::reader::{collect, has_table, json, parse};

/// Lines of the log shown: the newest. Older ones stay in the ledger.
const LINES: usize = 200;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Conversation {
    /// The Task it is kept under. `None`: nothing was ever said.
    pub id: Option<TaskId>,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Its place in the log.
    pub id: i64,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    Said {
        text: String,
        about: Option<(Ref, String)>,
        reply: Reply,
        offers: Vec<Offer>,
        /// What else Theseus offered in its answer: things the bridge can do.
        acts: Vec<Act>,
    },
    /// Work offered here ended. `report`: what its crew said about it.
    Ended {
        task: TaskId,
        title: String,
        status: TaskStatus,
        /// The sovereign stopped it.
        stopped: bool,
        report: Option<String>,
        /// It is being tried again, or was.
        again: bool,
    },
    /// The sovereign had work that ended tried again.
    Again(Offer),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// An answer before it is still being given, or no process gives this one yet.
    Waiting,
    /// Being given; the text of the turns that ended.
    Open(String),
    /// Settled. `failed`: why there is no more of it than `text`.
    Given {
        text: String,
        failed: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub task: TaskId,
    pub title: String,
    pub serves: String,
    pub role: Option<String>,
    pub status: TaskStatus,
    /// The sovereign said not yet, and has not started it since.
    pub put_off: bool,
    /// Scripts its crew has run to their end.
    pub steps: usize,
    /// One more has begun and not ended.
    pub under_way: bool,
    /// It started by itself, under the sovereign's standing order.
    pub by_order: bool,
    /// The work it follows, while that is not done: it cannot start before.
    pub follows: Option<String>,
}

impl Conversation {
    /// The work offered here, in the order it is shown.
    pub fn offers(&self) -> impl DoubleEndedIterator<Item = &Offer> {
        self.lines.iter().flat_map(|l| match &l.what {
            What::Said { offers, .. } => offers.as_slice(),
            What::Again(offer) => std::slice::from_ref(offer),
            What::Ended { .. } => &[],
        })
    }

    /// Offers the sovereign has not started, newest first.
    pub fn open_offers(&self) -> impl Iterator<Item = &Offer> {
        self.offers()
            .rev()
            .filter(|o| o.status == TaskStatus::Proposed)
    }

    /// The newest message: its line, whether its answer is settled, and what was offered in it.
    pub fn newest(&self) -> Option<(i64, bool, &[Act])> {
        self.lines.iter().rev().find_map(|l| match &l.what {
            What::Said { reply, acts, .. } => {
                Some((l.id, matches!(reply, Reply::Given { .. }), acts.as_slice()))
            }
            What::Ended { .. } | What::Again(_) => None,
        })
    }

    /// Work offered and not decided whose card the talk has moved on from: the newest, which is
    /// shown again beside the box, so that a "yes" typed there still finds its button. Not while
    /// a newer answer has something else to choose.
    pub fn brought_back(&self) -> Option<&Offer> {
        let newest = self
            .open_offers()
            .find(|o| !o.put_off && o.follows.is_none())?;
        let last = self.lines.last()?;
        let there = matches!(&last.what, What::Said { offers, .. } if offers.contains(newest));
        let (_, _, acts) = self.newest()?;
        let other = acts.iter().any(|a| !a.look && a.state == State::Open);
        (!there && !other).then_some(newest)
    }

    pub fn last(&self) -> i64 {
        self.lines.last().map_or(0, |l| l.id)
    }
}

/// The conversation opened last.
pub fn read(conn: &Connection) -> rusqlite::Result<Conversation> {
    if !has_table(conn, "conversations")? {
        return Ok(Conversation::default());
    }
    // the one opened last: begun, or gone back to
    let last = if has_table(conn, "conversation_opens")? {
        "SELECT conversation FROM conversation_opens
         WHERE id = (SELECT max(id) FROM conversation_opens)"
    } else {
        "SELECT max(task_id) FROM conversations"
    };
    let id: Option<i64> = conn.query_row(last, [], |r| r.get(0)).optional()?.flatten();
    let Some(id) = id else {
        return Ok(Conversation::default());
    };
    // a ledger older than the talk about changes
    let (change, why, changes) = match conn.prepare("SELECT proposal FROM talk LIMIT 0") {
        Ok(_) => (
            "t.proposal",
            "c.rationale",
            "LEFT JOIN proposals c ON c.id = t.proposal",
        ),
        Err(_) => ("NULL", "NULL", ""),
    };
    // a second try is shown where the sovereign asked for it
    let tried = match has_table(conn, "tries")? {
        true => "OR (t.kind = 'started' AND t.offer IN (SELECT task_id FROM tries))",
        false => "",
    };
    let rows = collect(
        conn,
        &format!(
            "SELECT t.id, t.kind, t.text, t.about, coalesce(p.question, {why}), t.offer, r.run_id, {change}
             FROM talk t LEFT JOIN petitions p ON p.id = t.about {changes}
             LEFT JOIN replies r ON r.message = t.id
             WHERE t.conversation = ?1 AND (t.kind IN ('said', 'ended') {tried})
             ORDER BY t.id DESC LIMIT {LINES}"
        ),
        [id],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                parse::<TalkKind>(1, &r.get::<_, String>(1)?)?,
                r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                r.get::<_, Option<i64>>(3)?
                    .map(|p| Ref::Petition(PetitionId(p)))
                    .or(r
                        .get::<_, Option<i64>>(7)?
                        .map(|p| Ref::Proposal(ProposalId(p))))
                    .zip(r.get::<_, Option<String>>(4)?),
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, Option<i64>>(6)?,
            ))
        },
    )?;
    let mut lines = Vec::new();
    for (id, kind, text, about, offer, run) in rows.into_iter().rev() {
        let what = match (kind, offer) {
            (TalkKind::Ended, Some(task)) => ended(conn, task, &text)?,
            (_, Some(task)) => What::Again(offer_of(conn, task)?),
            _ => {
                let (reply, offers) = match run {
                    Some(run) => (reply(conn, run)?, offers(conn, run)?),
                    None => (Reply::Waiting, Vec::new()),
                };
                What::Said {
                    text,
                    about,
                    reply,
                    offers,
                    acts: acts::read(conn, id)?,
                }
            }
        };
        lines.push(Line { id, what });
    }
    Ok(Conversation {
        id: Some(TaskId(id)),
        lines,
    })
}

/// The message `run` answers, itself or as a retry of the run that first took it up.
pub fn message_of(conn: &Connection, run: i64) -> Option<(MessageId, String)> {
    if !has_table(conn, "replies").ok()? {
        return None;
    }
    conn.query_row(
        "WITH RECURSIVE line(id) AS (
           SELECT ?1 UNION ALL SELECT r.retry_of FROM runs r JOIN line l ON r.id = l.id
           WHERE r.retry_of IS NOT NULL)
         SELECT t.id, t.text FROM talk t JOIN replies p ON p.message = t.id
         WHERE p.run_id IN (SELECT id FROM line)",
        [run],
        |r| Ok((MessageId(r.get(0)?), r.get(1)?)),
    )
    .ok()
}

/// How `task` came to start without a word from the sovereign: the standing order it was started
/// or sent out under, and how they gave it. `None`: they started it themselves, or nobody did.
pub fn by_order(conn: &Connection, task: TaskId) -> Option<String> {
    if !has_table(conn, "mode_changes").ok()? {
        return None;
    }
    conn.query_row(
        "SELECT m.id, m.mode, m.how, m.at FROM mode_changes m WHERE m.id IN (
           SELECT standing FROM talk WHERE offer = ?1
           UNION ALL SELECT standing FROM dispatches WHERE task_id = ?1)
         ORDER BY m.id LIMIT 1",
        [task.0],
        |r| {
            Ok(format!(
                "you set {} at {} UTC with {} ({})",
                r.get::<_, String>(1)?,
                r.get::<_, String>(3)?.get(11..16).unwrap_or("?"),
                r.get::<_, String>(2)?,
                ModeChangeId(r.get(0)?),
            ))
        },
    )
    .ok()
}

/// `how`: a Task's status, or `stopped`.
fn ended(conn: &Connection, task: i64, how: &str) -> rusqlite::Result<What> {
    let stopped = how == "stopped";
    let status = match stopped {
        true => TaskStatus::Blocked,
        false => parse(2, how)?,
    };
    let again = has_table(conn, "tries")?
        && conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM tries WHERE of = ?1)",
            [task],
            |r| r.get(0),
        )?;
    let title = conn.query_row("SELECT title FROM tasks WHERE id = ?1", [task], |r| {
        r.get(0)
    })?;
    Ok(What::Ended {
        task: TaskId(task),
        title,
        status,
        stopped,
        again,
        report: match stopped {
            true => None,
            false => report(conn, task)?,
        },
    })
}

/// What the crew that worked on `task` last said about it, or why it stopped without a word.
pub(crate) fn report(conn: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    let stop: Option<Option<String>> = conn
        .query_row(
            "SELECT stop FROM runs WHERE task_id = ?1 ORDER BY id DESC LIMIT 1",
            [task],
            |r| r.get(0),
        )
        .optional()?;
    let stop = json(0, stop.flatten())?;
    Ok(stop.and_then(|s| {
        s.pointer("/value/report/summary")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| failure(&s))
    }))
}

/// The runs of a reply: the first, and its retries down the model chain.
const RUNS: &str = "WITH RECURSIVE line(id) AS (
    SELECT ?1 UNION ALL SELECT r.id FROM runs r JOIN line l ON r.retry_of = l.id)";

fn reply(conn: &Connection, first: i64) -> rusqlite::Result<Reply> {
    let (stop, left): (Option<String>, bool) = conn.query_row(
        &format!(
            "{RUNS} SELECT stop, coalesce(json_array_length(chain), 0) > (SELECT count(*) FROM line)
             FROM runs WHERE id = (SELECT max(id) FROM line)"
        ),
        [first],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let said: Vec<String> = collect(
        conn,
        &format!(
            "{RUNS} SELECT body FROM session_entries
             WHERE run_id IN (SELECT id FROM line) AND kind = 'message' ORDER BY id"
        ),
        [first],
        |r| Ok(assistant_text(&json(0, r.get(0)?)?.unwrap_or_default())),
    )?;
    let mut text = said
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let Some(stop) = json(0, stop)? else {
        return Ok(Reply::Open(text));
    };
    if stop["reason"] == "error" && left {
        return Ok(Reply::Open(text));
    }
    if text.is_empty()
        && let Some(s) = stop
            .pointer("/value/report/summary")
            .and_then(Value::as_str)
    {
        s.clone_into(&mut text);
    }
    Ok(Reply::Given {
        text,
        failed: failure(&stop),
    })
}

fn assistant_text(message: &Value) -> String {
    if message["role"] != "assistant" {
        return String::new();
    }
    let blocks = message["content"].as_array().map_or(&[][..], Vec::as_slice);
    let text: String = blocks
        .iter()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect();
    text.trim().to_owned()
}

/// Why a run ended without what was asked of it, in words.
fn failure(stop: &Value) -> Option<String> {
    match stop["reason"].as_str()? {
        "error" => {
            let e = &stop["error"];
            let said = serde_json::from_value::<theseus_ai::AiError>(e.clone())
                .map_or_else(|_| e.to_string(), |e| e.to_string());
            Some(said)
        }
        "budget" if stop.get("spend").is_some_and(|s| !s.is_null()) => Some(
            serde_json::from_value::<theseus_ledger::Overrun>(stop["spend"].clone())
                .map_or_else(|_| "a budget ran out".into(), |o| o.to_string()),
        ),
        "budget" => Some(format!("it took all {} turns it may take", stop["turns"])),
        "aborted" => Some("stopped".into()),
        _ => None,
    }
}

/// What an [`Offer`] is read from.
const OFFER: &str = "t.id, t.title, t.serves, t.role, t.status,
    EXISTS (SELECT 1 FROM talk WHERE offer = t.id AND kind = 'not_yet'),
    (SELECT count(*) FROM run_calls c JOIN runs r ON r.id = c.run_id
     JOIN executions e ON e.id = c.execution_id
     WHERE r.task_id = t.id AND e.status NOT IN ('running', 'parked')),
    EXISTS (SELECT 1 FROM run_calls c JOIN runs r ON r.id = c.run_id
     JOIN executions e ON e.id = c.execution_id
     WHERE r.task_id = t.id AND e.status = 'running'),
    EXISTS (SELECT 1 FROM talk WHERE offer = t.id AND standing IS NOT NULL),
    (SELECT d.title FROM task_deps e JOIN tasks d ON d.id = e.after
     WHERE e.task_id = t.id AND d.status <> 'done' ORDER BY d.id LIMIT 1)";

fn offer_row(r: &Row) -> rusqlite::Result<Offer> {
    let status: TaskStatus = parse(4, &r.get::<_, String>(4)?)?;
    Ok(Offer {
        task: TaskId(r.get(0)?),
        title: r.get(1)?,
        serves: r.get(2)?,
        role: r.get(3)?,
        put_off: status == TaskStatus::Proposed && r.get::<_, bool>(5)?,
        status,
        steps: r.get::<_, i64>(6)?.max(0) as usize,
        under_way: r.get(7)?,
        by_order: r.get(8)?,
        follows: r.get(9)?,
    })
}

fn offer_of(conn: &Connection, task: i64) -> rusqlite::Result<Offer> {
    let sql = format!("SELECT {OFFER} FROM tasks t WHERE t.id = ?1");
    conn.query_row(&sql, [task], offer_row)
}

fn offers(conn: &Connection, first: i64) -> rusqlite::Result<Vec<Offer>> {
    collect(
        conn,
        &format!(
            "{RUNS} SELECT {OFFER} FROM tasks t WHERE t.created_by_execution IN (
               SELECT execution_id FROM run_calls WHERE run_id IN (SELECT id FROM line))
             ORDER BY t.id"
        ),
        params![first],
        offer_row,
    )
}
