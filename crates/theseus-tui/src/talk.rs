//! The conversation as the ledger holds it: what was said, what Theseus answered, the work it
//! offered and what became of it (`spec/Conversation.tla`).

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;
use theseus_lang::{Lang, Phrase};
use theseus_ledger::{
    Attachment, Brief, MessageId, ModeChangeId, PetitionId, ProposalId, Ref, RunId, TalkKind,
    TaskId, TaskStatus, agreed, newer_offer, newly_left_out, newly_sent_again, pictures_of,
    pictures_offered, pictures_shown,
};

use theseus_pictures::LATER;

use crate::acts::{self, Act};
use crate::reader::{collect, has_table, json, parse, short};
use crate::{record, story};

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
        about: Option<(Ref, Phrase)>,
        /// It was said to the crew of the work it is about, which ended without an answer.
        passed: bool,
        reply: Reply,
        offers: Vec<Offer>,
        /// What else Theseus offered in its answer: things the bridge can do.
        acts: Vec<Act>,
        /// The changes to the World it proposed.
        changes: Vec<ProposalId>,
        /// The pictures that went with it.
        pictures: Vec<Attachment>,
        /// What is news about the pictures sent before it: that they go along, or no longer do.
        earlier: Vec<Phrase>,
    },
    /// Work the sovereign ordered outright, without an offer (Conversation.tla `Order`).
    Ordered(Offer),
    /// Work offered or ordered here ended. `report`: what its crew said about it.
    Ended {
        task: TaskId,
        title: String,
        status: TaskStatus,
        /// The sovereign stopped it.
        stopped: bool,
        report: Option<Phrase>,
        /// It is being tried again, or was.
        again: bool,
        /// A limit ended it: tried again, it goes on from there.
        cut_short: bool,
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
    /// Settled. `failed`: why there is no more of it than `text`. `stopped`: because the
    /// sovereign stopped it there.
    Given {
        text: String,
        failed: Option<Phrase>,
        stopped: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub task: TaskId,
    pub title: String,
    pub serves: String,
    pub status: TaskStatus,
    /// The sovereign said not yet, and has not started it since.
    pub put_off: bool,
    /// Scripts of its crew that did what they were to do; not those that failed or were cut off.
    pub steps: usize,
    /// One more has begun and not ended.
    pub under_way: bool,
    /// It started by itself, under the sovereign's standing order.
    pub by_order: bool,
    /// The work it follows, while that is not done: it cannot start before.
    pub follows: Option<String>,
    /// A newer offer took its place, so it never starts: that one's title, and whether its card
    /// stands further down in the same talk.
    pub replaced: Option<(String, bool)>,
    /// While it is not done: what its crew said when it came back.
    pub said: Option<Phrase>,
    /// What was agreed about it. Its crew is told these lines.
    pub brief: Brief,
    /// The pictures its crew is shown, and those it is not, a line each.
    pub pictures: Vec<Phrase>,
    /// Where the World stood when its crew was last told what it is for.
    pub told_at: Option<String>,
}

impl Conversation {
    /// The work offered here, in the order it is shown.
    pub fn offers(&self) -> impl DoubleEndedIterator<Item = &Offer> {
        self.lines.iter().flat_map(|l| match &l.what {
            What::Said { offers, .. } => offers.as_slice(),
            What::Ordered(offer) | What::Again(offer) => std::slice::from_ref(offer),
            What::Ended { .. } => &[],
        })
    }

    /// Offers the sovereign has not started, newest first.
    pub fn open_offers(&self) -> impl Iterator<Item = &Offer> {
        self.offers()
            .rev()
            .filter(|o| o.status == TaskStatus::Proposed)
    }

    /// The newest message, when its answer never finished: what can be sent again as it was.
    pub fn unanswered(&self) -> Option<(MessageId, &str, Option<Ref>)> {
        let newest = self.lines.iter().rev().find_map(|l| match &l.what {
            What::Said {
                text, about, reply, ..
            } => Some((l.id, text, about, reply)),
            _ => None,
        });
        match newest? {
            (
                id,
                text,
                about,
                Reply::Given {
                    failed, stopped, ..
                },
            ) if failed.is_some() || *stopped => {
                Some((MessageId(id), text, about.as_ref().map(|(of, _)| *of)))
            }
            _ => None,
        }
    }

    /// The newest message that was said to a crew first and that nobody answers yet.
    pub fn left(&self) -> Option<i64> {
        self.lines.iter().rev().find_map(|l| match &l.what {
            What::Said {
                passed: true,
                reply: Reply::Waiting,
                ..
            } => Some(l.id),
            _ => None,
        })
    }

    /// The newest message: its line, whether its answer is settled, and what was offered in it.
    pub fn newest(&self) -> Option<(i64, bool, &[Act])> {
        self.lines.iter().rev().find_map(|l| match &l.what {
            What::Said { reply, acts, .. } => {
                Some((l.id, matches!(reply, Reply::Given { .. }), acts.as_slice()))
            }
            What::Ordered(_) | What::Again(_) | What::Ended { .. } => None,
        })
    }

    /// The changes to the World that the newest message brought up: those its answer proposed,
    /// the last first, then the one it is about.
    pub fn changes(&self) -> Vec<ProposalId> {
        let newest = self.lines.iter().rev().find_map(|l| match &l.what {
            What::Said { about, changes, .. } => Some((about, changes)),
            _ => None,
        });
        let Some((about, changes)) = newest else {
            return Vec::new();
        };
        let about = match about {
            Some((Ref::Proposal(p), _)) => Some(*p),
            _ => None,
        };
        changes.iter().rev().copied().chain(about).collect()
    }

    /// The work whose card is shown again beside the box, so that a "yes" typed there still finds
    /// its button: the newest that the answer before offered, once the newest answer is there and
    /// offered nothing itself. What was offered before that stays where it is in the talk, and under
    /// Work: a card that nobody picked does not come back after everything they say or start.
    pub fn brought_back(&self) -> Option<&Offer> {
        let mut said = self.lines.iter().rev().filter_map(|l| match &l.what {
            What::Said {
                reply,
                offers,
                acts,
                changes,
                ..
            } => Some((reply, offers, acts, changes)),
            _ => None,
        });
        let (reply, offers, acts, changes) = said.next()?;
        let own = !offers.is_empty() || !changes.is_empty() || acts.iter().any(|a| !a.look);
        if own || !matches!(reply, Reply::Given { .. }) {
            return None;
        }
        // nor when something came back since: that is what they look at now
        if !matches!(self.lines.last()?.what, What::Said { .. }) {
            return None;
        }
        let (_, before, ..) = said.next()?;
        let waits =
            |o: &&Offer| o.status == TaskStatus::Proposed && !o.put_off && o.follows.is_none();
        before.iter().rev().find(waits)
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
    // a ledger older than the talk about changes, or about work
    let (change, why, changes) = match conn.prepare("SELECT proposal FROM talk LIMIT 0") {
        Ok(_) => (
            "t.proposal",
            "c.rationale",
            "LEFT JOIN proposals c ON c.id = t.proposal",
        ),
        Err(_) => ("NULL", "NULL", ""),
    };
    let (work, title, works) = match talks_of_work(conn) {
        true => ("t.work", "w.title", "LEFT JOIN tasks w ON w.id = t.work"),
        false => ("NULL", "NULL", ""),
    };
    let word = was_word(conn)?;
    let words = theseus_ledger::words_column(conn, "petitions")?;
    let rows = collect(
        conn,
        &format!(
            "SELECT t.id, t.kind, t.text, t.about, coalesce(p.question, {why}, {title}), t.offer, r.run_id, {change}, {work}, {word}, {words}
             FROM talk t LEFT JOIN petitions p ON p.id = t.about {changes} {works}
             LEFT JOIN replies r ON r.message = t.id
             LEFT JOIN tasks k ON k.id = t.offer
             WHERE t.conversation = ?1 AND (t.kind IN ('said', 'ended')
               OR t.kind = 'started' AND k.created_by_execution IS NULL)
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
                    .or(r.get::<_, Option<i64>>(8)?.map(|t| Ref::Task(TaskId(t))))
                    .zip(r.get::<_, Option<String>>(4)?),
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, bool>(9)?,
                r.get::<_, Option<String>>(10)?,
            ))
        },
    )?;
    let retried = "SELECT DISTINCT retry_of FROM runs WHERE retry_of IS NOT NULL";
    let retried: BTreeSet<i64> = collect(conn, retried, [], |r| r.get(0))?
        .into_iter()
        .collect();
    let mut lines = Vec::new();
    for (id, kind, text, about, offer, run, passed, words) in rows.into_iter().rev() {
        // Nothing leads from a run to its retries, so whoever asks for them walks through all runs.
        // Few have any.
        let runs = match run.is_some_and(|run| retried.contains(&run)) {
            true => RUNS,
            false => ONE,
        };
        let what = match (kind, offer) {
            (TalkKind::Ended, Some(task)) => ended(conn, task, &text)?,
            (_, Some(task)) if tries(conn, task)? => What::Again(offer_of(conn, task)?),
            (_, Some(task)) => What::Ordered(offer_of(conn, task)?),
            _ => {
                let about = about.map(|(of, text)| {
                    let told = match of {
                        Ref::Proposal(_) => {
                            Phrase::with(|lang| record::reason(&text, lang).into_owned())
                        }
                        _ => Phrase::recorded(text, words.as_deref()),
                    };
                    (of, told)
                });
                said(conn, id, text, about, passed, run.map(|run| (runs, run)))?
            }
        };
        lines.push(Line { id, what });
    }
    Ok(Conversation {
        id: Some(TaskId(id)),
        lines,
    })
}

/// A message, and what came of it. `run`: the first run of its answer, and how to find its retries
/// ([`RUNS`] or [`ONE`]).
fn said(
    conn: &Connection,
    id: i64,
    text: String,
    about: Option<(Ref, Phrase)>,
    passed: bool,
    run: Option<(&str, i64)>,
) -> rusqlite::Result<What> {
    let (reply, offers, changes) = match run {
        Some((runs, run)) => (
            reply(conn, runs, run)?,
            offers(conn, runs, run)?,
            proposed(conn, runs, run)?,
        ),
        None => (Reply::Waiting, Vec::new(), Vec::new()),
    };
    Ok(What::Said {
        text,
        about,
        passed,
        reply,
        offers,
        acts: acts::read(conn, id)?,
        changes,
        pictures: pictures_of(conn, MessageId(id)).unwrap_or_default(),
        earlier: run.map_or_else(Vec::new, |(runs, run)| earlier_pictures(conn, runs, run)),
    })
}

/// The message `id`, as the conversation it is in tells it.
pub(crate) fn message(conn: &Connection, id: i64) -> rusqlite::Result<What> {
    let word = was_word(conn)?;
    let sql = format!(
        "SELECT t.text, r.run_id, {word} FROM talk t LEFT JOIN replies r ON r.message = t.id
         WHERE t.id = ?1"
    );
    let (text, run, passed) = conn.query_row(&sql, [id], |r| {
        Ok((
            r.get::<_, Option<String>>(0)?,
            r.get::<_, Option<i64>>(1)?,
            r.get(2)?,
        ))
    })?;
    let run = run.map(|run| (RUNS, run));
    said(conn, id, text.unwrap_or_default(), None, passed, run)
}

/// The SQL that tells whether the message `t` was said to a crew first.
fn was_word(conn: &Connection) -> rusqlite::Result<&'static str> {
    Ok(match has_table(conn, "words")? {
        true => "t.word IS NOT NULL",
        false => "0",
    })
}

/// Whether messages about a piece of work are on record as such.
pub(crate) fn talks_of_work(conn: &Connection) -> bool {
    conn.prepare_cached("SELECT work FROM talk LIMIT 0").is_ok()
}

/// What is news about the pictures sent before a message, from the attempts at its answer, `first`
/// and its retries: that they go along, which is paid for again, or that they no longer do.
fn earlier_pictures(conn: &Connection, runs: &str, first: i64) -> Vec<Phrase> {
    let last = format!("{runs} SELECT id FROM line ORDER BY id");
    let runs = collect(conn, &last, [first], |r| r.get(0).map(RunId)).unwrap_or_default();
    let again = runs
        .iter()
        .flat_map(|run| newly_sent_again(conn, *run).unwrap_or_default());
    let again: Vec<String> = again.map(|picture| picture.tag()).collect();
    let news = runs
        .iter()
        .flat_map(|run| newly_left_out(conn, *run).unwrap_or_default());
    // one line for each reason
    let mut by_reason: Vec<(Phrase, Vec<String>)> = Vec::new();
    for (picture, why) in news {
        match by_reason.iter_mut().find(|(w, _)| *w == why) {
            Some((_, tags)) => tags.push(picture.tag()),
            None => by_reason.push((why, vec![picture.tag()])),
        }
    }
    let mut out = Vec::new();
    if !again.is_empty() {
        out.push(Phrase::of(|l| match again.as_slice() {
            [tag] => l.picture.again_one(tag, LATER),
            tags => l.picture.again_many(tags.len(), LATER),
        }));
    }
    let gone = |(why, tags): (Phrase, Vec<String>)| {
        Phrase::with(|lang| match tags.as_slice() {
            [tag] => lang.picture.gone_one(tag, &why.is(lang)),
            tags => lang.picture.gone_many(tags.len(), &why.is(lang)),
        })
    };
    out.extend(by_reason.into_iter().map(gone));
    out
}

/// What the card of `task` says about pictures: those its crew gets, or is given without.
fn pictures_with(conn: &Connection, task: TaskId) -> Vec<Phrase> {
    let along = pictures_offered(conn, task).unwrap_or_default();
    if along.is_empty() {
        return Vec::new();
    }
    let last = conn
        .query_row(
            "SELECT max(id) FROM runs WHERE task_id = ?1",
            [task.0],
            |r| r.get::<_, Option<i64>>(0),
        )
        .ok()
        .flatten();
    let sends = last.map_or_else(Vec::new, |run| {
        pictures_shown(conn, RunId(run)).unwrap_or_default()
    });
    let mut out = Vec::new();
    let mut with = Vec::new();
    for p in &along {
        let send = sends.iter().find(|s| s.attachment == p.id);
        match send.and_then(|s| s.left_out.as_ref()) {
            Some(why) => out.push(Phrase::with(|lang| {
                lang.picture.without(&p.tag(), &why.is(lang))
            })),
            None => with.push(p.tag()),
        }
    }
    if !with.is_empty() {
        let tags = with.join(" ");
        // which model its crew will have is not settled before it sails
        out.insert(
            0,
            Phrase::of(|l| match last {
                Some(_) => l.picture.with(&tags),
                None => l.picture.with_if(&tags),
            }),
        );
    }
    out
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
pub fn by_order(conn: &Connection, task: TaskId, lang: Lang) -> Option<String> {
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
            Ok(lang.why.standing(
                &r.get::<_, String>(1)?,
                &crate::when::clock(&r.get::<_, String>(3)?),
                &r.get::<_, String>(2)?,
                &ModeChangeId(r.get(0)?),
            ))
        },
    )
    .ok()
}

/// The pick that a part of started work was sent out under, and when. `None`: it was not.
pub fn by_pick(conn: &Connection, task: TaskId, lang: Lang) -> Option<String> {
    if !has_table(conn, "part_picks").ok()? {
        return None;
    }
    conn.query_row(
        "SELECT p.part IS NOT NULL, p.work, p.at FROM dispatches d JOIN part_picks p ON p.id = d.pick
         WHERE d.task_id = ?1 LIMIT 1",
        [task.0],
        |r| {
            let (work, at) = (TaskId(r.get(1)?), crate::when::clock(&r.get::<_, String>(2)?));
            Ok(match r.get(0)? {
                true => lang.why.started_part(&work, &at),
                false => lang.why.started_plan(&work, &at),
            })
        },
    )
    .ok()
}

/// `how`: a Task's status, or `stopped`, which older ledgers call `failed`.
fn ended(conn: &Connection, task: i64, how: &str) -> rusqlite::Result<What> {
    let (status, stopped) = match how {
        "stopped" => (TaskStatus::Failed, true),
        "failed" => (
            TaskStatus::Failed,
            story::stopped(conn, TaskId(task)).is_some(),
        ),
        how => (parse(2, how)?, false),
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
        cut_short: theseus_ledger::cut_short(conn, TaskId(task)).is_ok_and(|run| run.is_some()),
        report: match stopped {
            true => None,
            false => report(conn, task)?,
        },
    })
}

/// What the crew that worked on `task` last said about it, or how it ended without saying it.
pub(crate) fn report(conn: &Connection, task: i64) -> rusqlite::Result<Option<Phrase>> {
    let last: Option<(i64, Option<String>)> = conn
        .query_row(
            "SELECT id, stop FROM runs WHERE task_id = ?1 ORDER BY id DESC LIMIT 1",
            [task],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((run, stop)) = last else {
        return Ok(None);
    };
    match json(0, stop)? {
        Some(stop) => told(conn, run, &stop),
        None => Ok(None),
    }
}

/// What `run` said when it ended, what ended it, or its last words when it just stopped.
pub(crate) fn told(conn: &Connection, run: i64, stop: &Value) -> rusqlite::Result<Option<Phrase>> {
    if let Some(report) = stop.pointer("/value/report") {
        let summary = report["summary"].as_str().unwrap_or_default().trim();
        return Ok(match summary {
            "" if report["status"] == "done" => None,
            "" => Some(Phrase::of(|l| l.ended.no_reason)),
            said => Some(said.into()),
        });
    }
    if stop["reason"] != "stop" {
        return Ok(failure(stop));
    }
    let said = collect(
        conn,
        "SELECT body FROM session_entries WHERE run_id = ?1 AND kind = 'message' ORDER BY id DESC",
        [run],
        |r| Ok(assistant_text(&json(0, r.get(0)?)?.unwrap_or_default())),
    )?;
    if let Some(last) = said.iter().find(|t| !t.is_empty()) {
        let last = short(last, LAST_WORDS);
        return Ok(Some(Phrase::of(|l| l.ended.last_words(&last))));
    }
    let outcome: Option<Option<String>> = conn
        .query_row(
            "SELECT e.outcome FROM run_calls c JOIN executions e ON e.id = c.execution_id
             WHERE c.run_id = ?1 ORDER BY e.id DESC LIMIT 1",
            [run],
            |r| r.get(0),
        )
        .optional()?;
    let error = json(0, outcome.flatten())?.and_then(|o| {
        let said = o.pointer("/error/message")?.as_str()?;
        Some(short(said, LAST_WORDS))
    });
    Ok(Some(match error {
        Some(error) => Phrase::of(|l| l.ended.last_step(&error)),
        None => Phrase::of(|l| l.ended.without_a_word),
    }))
}

/// How much of the last words of work that made no report is shown, in characters.
const LAST_WORDS: usize = 600;

/// The runs of a reply: the first, and its retries down the model chain.
const RUNS: &str = "WITH RECURSIVE line(id) AS (
    SELECT ?1 UNION ALL SELECT r.id FROM runs r JOIN line l ON r.retry_of = l.id)";
/// The same for a run without retries.
const ONE: &str = "WITH line(id) AS (SELECT ?1)";

fn reply(conn: &Connection, runs: &str, first: i64) -> rusqlite::Result<Reply> {
    let (stop, left): (Option<String>, bool) = conn.query_row(
        &format!(
            "{runs} SELECT stop, coalesce(json_array_length(chain), 0) > (SELECT count(*) FROM line)
             FROM runs WHERE id = (SELECT max(id) FROM line)"
        ),
        [first],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let said: Vec<String> = collect(
        conn,
        &format!(
            "{runs} SELECT body FROM session_entries
             WHERE run_id IN (SELECT id FROM line) AND kind = 'message' ORDER BY id"
        ),
        [first],
        |r| Ok(assistant_text(&json(0, r.get(0)?)?.unwrap_or_default())),
    )?;
    let stop = json(0, stop)?;
    let going_on = match &stop {
        Some(stop) => stop["reason"] == "error" && left,
        None => true,
    };
    // the words of an answer that never finished are kept with its end (AgentLoop.tla `cut`)
    let cut = stop.as_ref().and_then(|s| s["said"].as_str());
    let mut text = said
        .iter()
        .map(String::as_str)
        .chain(cut.filter(|_| !going_on))
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let Some(stop) = stop.filter(|_| !going_on) else {
        return Ok(Reply::Open(text));
    };
    if text.is_empty()
        && let Some(s) = stop
            .pointer("/value/report/summary")
            .and_then(Value::as_str)
    {
        s.clone_into(&mut text);
    }
    let stopped = stop["reason"] == "aborted";
    Ok(Reply::Given {
        text,
        failed: failure(&stop).filter(|_| !stopped),
        stopped,
    })
}

pub(crate) fn assistant_text(message: &Value) -> String {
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

/// How `stop`, which a limit on turns made, is told.
pub(crate) fn out_of_turns(stop: &Value) -> Phrase {
    let turns = stop["turns"].as_u64().unwrap_or_default();
    let set_by = serde_json::from_value::<Phrase>(stop["set_by"].clone()).ok();
    theseus_ledger::out_of_turns(turns, set_by.as_ref())
}

/// Why a run ended without what was asked of it, in words.
pub(crate) fn failure(stop: &Value) -> Option<Phrase> {
    match stop["reason"].as_str()? {
        "error" => {
            let e = &stop["error"];
            let said = serde_json::from_value::<theseus_ai::AiError>(e.clone()).map_or_else(
                |_| e.to_string().into(),
                |e| Phrase::with(|lang| e.said(lang)),
            );
            Some(said)
        }
        "budget" if stop.get("spend").is_some_and(|s| !s.is_null()) => Some(
            serde_json::from_value::<theseus_ledger::Overrun>(stop["spend"].clone()).map_or_else(
                |_| Phrase::of(|l| l.ended.budget_out),
                |o| Phrase::with(|lang| o.said(lang)),
            ),
        ),
        "budget" => Some(out_of_turns(stop)),
        "aborted" => Some(Phrase::of(|l| l.stand.stopped)),
        _ => None,
    }
}

/// The status of Task `t`; an offer whose place a newer one took keeps `proposed` in its own row.
pub(crate) fn status_of(conn: &Connection, t: &str) -> rusqlite::Result<String> {
    Ok(match has_table(conn, "replaced_offers")? {
        true => {
            format!("iif({t}.id IN (SELECT task_id FROM replaced_offers), 'replaced', {t}.status)")
        }
        false => format!("{t}.status"),
    })
}

/// What an [`Offer`] is read from, after its status.
const OFFER: &str = "t.id, t.title, t.serves,
    EXISTS (SELECT 1 FROM talk WHERE offer = t.id AND kind = 'not_yet'),
    (SELECT count(*) FROM runs r CROSS JOIN run_calls c ON c.run_id = r.id
     JOIN executions e ON e.id = c.execution_id
     WHERE r.task_id = t.id AND e.status = 'done'),
    EXISTS (SELECT 1 FROM runs r CROSS JOIN run_calls c ON c.run_id = r.id
     JOIN executions e ON e.id = c.execution_id
     WHERE r.task_id = t.id AND e.status = 'running'),
    EXISTS (SELECT 1 FROM talk WHERE offer = t.id AND standing IS NOT NULL),
    (SELECT d.title FROM task_waits e JOIN tasks d ON d.id = e.after
     WHERE e.task_id = t.id AND d.status <> 'done' ORDER BY d.id LIMIT 1)";

fn offer_row(r: &Row) -> rusqlite::Result<Offer> {
    let status: TaskStatus = parse(8, &r.get::<_, String>(8)?)?;
    Ok(Offer {
        task: TaskId(r.get(0)?),
        title: r.get(1)?,
        serves: r.get(2)?,
        put_off: status == TaskStatus::Proposed && r.get::<_, bool>(3)?,
        status,
        steps: r.get::<_, i64>(4)?.max(0) as usize,
        under_way: r.get(5)?,
        by_order: r.get(6)?,
        follows: r.get(7)?,
        replaced: None,
        said: None,
        brief: Brief::default(),
        pictures: Vec::new(),
        told_at: None,
    })
}

/// The Tasks that `which` picks, for `of`.
fn works(conn: &Connection, with: &str, which: &str, of: i64) -> rusqlite::Result<Vec<Offer>> {
    // a ledger older than offers that replace each other
    let waits = has_table(conn, "replaced_offers")?;
    let offer = match waits {
        true => OFFER.to_owned(),
        false => OFFER.replace("task_waits", "task_deps"),
    };
    let status = status_of(conn, "t")?;
    let sql = format!("{with} SELECT {offer}, {status} FROM tasks t WHERE {which} ORDER BY t.id");
    let mut works = collect(conn, &sql, params![of], offer_row)?;
    for work in &mut works {
        if work.status == TaskStatus::Replaced {
            work.replaced = replaced(conn, work.task)?;
        }
        work.pictures = pictures_with(conn, work.task);
        let held = theseus_ledger::held_to(conn, work.task).ok().flatten();
        work.told_at = held.and_then(|h| h.commit);
        work.brief = agreed(conn, work.task).map(|a| a.brief).unwrap_or_default();
        if work.status == TaskStatus::Active {
            work.said = report(conn, work.task.0)?;
        }
    }
    Ok(works)
}

/// The offer that took the place of `task` in the end, for [`Offer::replaced`].
fn replaced(conn: &Connection, task: TaskId) -> rusqlite::Result<Option<(String, bool)>> {
    let Some(newer) = newer_offer(conn, task).ok().flatten() else {
        return Ok(None);
    };
    let sql =
        "SELECT n.title, n.parent = o.parent FROM tasks n, tasks o WHERE n.id = ?1 AND o.id = ?2";
    let row = conn.query_row(sql, [newer.0, task.0], |r| Ok((r.get(0)?, r.get(1)?)));
    row.optional()
}

/// Every offer that waits to be started, of any talk, the newest first.
pub(crate) fn waiting(conn: &Connection) -> rusqlite::Result<Vec<Offer>> {
    let which = "t.id > ?1 AND t.status = 'proposed'
        AND t.parent IN (SELECT task_id FROM conversations)";
    let mut all = works(conn, "", which, 0)?;
    all.retain(|o| o.status == TaskStatus::Proposed);
    all.reverse();
    Ok(all)
}

/// The role whose crew does the work, where one was named.
pub fn role(conn: &Connection, task: TaskId) -> Option<String> {
    let sql = "SELECT role FROM tasks WHERE id = ?1";
    conn.query_row(sql, [task.0], |r| r.get(0)).ok()?
}

fn offer_of(conn: &Connection, task: i64) -> rusqlite::Result<Offer> {
    let work = works(conn, "", "t.id = ?1", task)?.pop();
    work.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

/// Whether `task` tries once more what ended before it.
fn tries(conn: &Connection, task: i64) -> rusqlite::Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM tries WHERE task_id = ?1)";
    Ok(has_table(conn, "tries")? && conn.query_row(sql, [task], |r| r.get(0))?)
}

/// The changes to the World proposed in the reply that began with run `first`.
fn proposed(conn: &Connection, runs: &str, first: i64) -> rusqlite::Result<Vec<ProposalId>> {
    if !has_table(conn, "proposals")? {
        return Ok(Vec::new());
    }
    let sql = format!(
        "{runs} SELECT id FROM proposals WHERE execution_id IN (
            SELECT execution_id FROM run_calls WHERE run_id IN (SELECT id FROM line)) ORDER BY id"
    );
    collect(conn, &sql, params![first], |r| Ok(ProposalId(r.get(0)?)))
}

fn offers(conn: &Connection, runs: &str, first: i64) -> rusqlite::Result<Vec<Offer>> {
    let offered = "t.created_by_execution IN (
        SELECT execution_id FROM run_calls WHERE run_id IN (SELECT id FROM line))";
    works(conn, runs, offered, first)
}
