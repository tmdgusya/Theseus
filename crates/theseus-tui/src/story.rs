//! Why, told first in plain words: what you asked, what Theseus offered, that you started it,
//! what you were asked and answered, what changed, what came of it, and what it serves. The
//! records it is told from follow it (`why.rs`), with their ids. Told only from the ledger:
//! where a part is not on record the story says so, or leaves it out.

use rusqlite::{Connection, OptionalExtension};
use std::path::Path;
use theseus_canon::{Bundle, ThreadEnd};
use theseus_genesis::Line;

use theseus_ledger::{
    ExecutionId, Origin, Ref, Status, TaskId, TaskStatus, WordId, answering, held, kept,
    newer_offer,
};

use crate::genesis::{CARD, label, line};
use crate::reader::{self, Cite, Exec, Task, collect, has_table, short};
use crate::when::moment;
use crate::worlds::{Past, Stood, Worlds, since};
use crate::{flat, talk, why};

/// One thing that happened: the mark the conversation gives it, and the sentence.
pub(crate) type Told = (&'static str, String);

const YOU: &str = "● ";
const THESEUS: &str = "│ ";
const WORK: &str = "◇ ";
const ENDED: &str = "░ ";
const FAILED: &str = "✗ ";
const GOING: &str = "█ ";
const CUT: &str = "▒ ";
const CHANGED: &str = "± ";
const SERVES: &str = "◀ ";

const UNFINISHED: &str = "The work is not finished";
const WAITS: &str = "It waits for your answer";

/// Longest a quote gets.
const QUOTE: usize = 160;
/// The same on the page of a piece of work, which begins with it.
const WHOLE: usize = 4_000;
/// Most questions told; the records have the rest.
const QUESTIONS: usize = 6;

/// How a piece of offered work was decided about.
pub(crate) struct Decided {
    pub message: i64,
    pub started: bool,
    /// Under a standing order of yours, not by a press of yours.
    pub standing: bool,
    pub at: String,
}

/// The story of `cite`; empty when it is not about work, or not on record.
pub(crate) fn story(conn: &Connection, worlds: Worlds<'_>, cite: &Cite) -> Vec<Told> {
    match cite {
        Cite::Task(id) => reader::task(conn, *id).map(|t| of_task(conn, worlds, &t, None)),
        Cite::Ref(Ref::Exec(id) | Ref::Call(id, _)) => of_execution(conn, worlds, *id),
        Cite::Ref(Ref::Petition(id)) => {
            reader::petition(conn, *id).and_then(|p| of_execution(conn, worlds, p.execution))
        }
        Cite::Ref(Ref::Proposal(id)) => theseus_ledger::proposal(conn, *id)
            .ok()
            .flatten()
            .and_then(|p| of_execution(conn, worlds, p.execution)),
        Cite::Ref(Ref::Word(id)) => of_word(conn, worlds, *id),
        _ => None,
    }
    .unwrap_or_default()
}

/// What `cite` is called on a page about it.
pub(crate) fn subject(conn: Option<&Connection>, cite: &Cite) -> String {
    let named = conn.and_then(|conn| match cite {
        Cite::Task(id) => reader::task(conn, *id).map(|t| t.title),
        Cite::Ref(Ref::Exec(id) | Ref::Call(id, _)) => {
            reader::run_of(conn, *id).map(|(_, t)| t.title)
        }
        Cite::Ref(Ref::Petition(id)) => reader::petition(conn, *id).map(|p| p.question),
        Cite::Ref(Ref::Proposal(id)) => theseus_ledger::proposal(conn, *id)
            .ok()
            .flatten()
            .map(|p| p.rationale),
        Cite::Ref(Ref::Word(id)) => theseus_ledger::told_word(conn, *id)
            .ok()
            .flatten()
            .map(|t| t.word.line()),
        _ => None,
    });
    named.unwrap_or_else(|| cite.to_string())
}

fn of_execution(conn: &Connection, worlds: Worlds<'_>, id: ExecutionId) -> Option<Vec<Told>> {
    let (_, task) = reader::run_of(conn, id)?;
    let exec = reader::execution(conn, id)?;
    Some(of_task(conn, worlds, &task, Some(&exec)))
}

/// The story of something you said to work under way: to which work, and what its crew did after it.
fn of_word(conn: &Connection, worlds: Worlds<'_>, id: WordId) -> Option<Vec<Told>> {
    let told = theseus_ledger::told_word(conn, id).ok().flatten()?;
    let task = reader::task(conn, told.word.task)?;
    let mut out = vec![(
        WORK,
        format!("“{}” was under way", short(&task.title, QUOTE)),
    )];
    out.extend(said_to_it(conn, &told));
    let answer = theseus_ledger::answer_to(conn, id).unwrap_or_default();
    if !told.heard.is_empty() {
        let steps = match answer.did.len() {
            0 => "It took no step after that".to_owned(),
            1 => "It took one more step after that".to_owned(),
            n => format!("It took {n} more steps after that"),
        };
        out.push((CHANGED, steps));
    }
    out.extend(ending(conn, &task));
    out.push((SERVES, serves(conn, worlds, &task)));
    Some(out)
}

/// What you said to work under way, and who answered.
fn said_to_it(conn: &Connection, told: &theseus_ledger::Told) -> Vec<Told> {
    let when = moment(&told.word.at);
    let said = match &told.word.sent {
        Some(sent) => {
            let words = short(&sent.brief.line(), QUOTE);
            format!("You had this passed on to it from the talk: {words} · {when}")
        }
        None => {
            let words = short(&told.word.text, QUOTE);
            format!("You said to it: “{words}” · {when}")
        }
    };
    let mut out = vec![(YOU, said)];
    let answer = theseus_ledger::answer_to(conn, told.word.id).unwrap_or_default();
    out.push(match (told.heard.first(), answer.said, told.passed) {
        (Some(_), Some(said), _) => (WORK, format!("It answered: “{}”", short(&said, QUOTE))),
        (_, _, Some(_)) => (
            THESEUS,
            "The work ended before that was answered, so Theseus took it".into(),
        ),
        (Some(_), None, None) => (WORK, "It has heard that".into()),
        (None, ..) => (WORK, "It hears that after the step it is on".into()),
    });
    out
}

/// The story of `task`, or of one step of it.
fn of_task(conn: &Connection, worlds: Worlds<'_>, task: &Task, step: Option<&Exec>) -> Vec<Told> {
    let mut out = Vec::new();
    if is_conversation(conn, task.id) {
        // a step of an answer: what was said is its whole beginning
        if let Some(e) = step {
            asked(conn, e.id, QUOTE, &mut out);
            for title in offered_by(conn, e.id) {
                out.push((WORK, format!("Theseus offered: “{}”", short(&title, QUOTE))));
            }
        }
    } else {
        beginning(conn, task, QUOTE, &mut out);
        questions(conn, task.id, &mut out);
        let words = theseus_ledger::told(conn, task.id).unwrap_or_default();
        let earlier = words.len().saturating_sub(QUESTIONS);
        if earlier > 0 {
            out.push((YOU, format!("You said {earlier} more to it before")));
        }
        for told in &words[earlier..] {
            out.extend(said_to_it(conn, told));
        }
        if let Some(at) = stopped(conn, task.id) {
            out.push((YOU, format!("You stopped it · {}", moment(&at))));
        }
    }
    changes(conn, task.id, step, &mut out);
    // while it waits for you, that is how it stands: said once, with the question
    let waits = out.iter().any(|(_, t)| t == WAITS);
    let end = (!is_conversation(conn, task.id))
        .then(|| ending(conn, task))
        .flatten()
        .filter(|(_, text)| !(waits && text == UNFINISHED));
    if let Some(e) = step
        && !(waits && reader::waits(conn, e.id))
    {
        let (glyph, mut text) = this_step(conn, task.id, e);
        // the step that ended the work gave the work's own report: once is enough
        if let Some((head, report)) = text.split_once(": ")
            && end.as_ref().is_some_and(|(_, t)| t.ends_with(report))
        {
            text = head.to_owned();
        }
        out.push((glyph, text));
    }
    out.extend(end);
    out.push((SERVES, serves(conn, worlds, task)));
    out
}

fn asked(conn: &Connection, exec: ExecutionId, quote: usize, out: &mut Vec<Told>) -> bool {
    let said = reader::run_of(conn, exec).and_then(|(run, _)| talk::message_of(conn, run.id));
    if let Some((_, text)) = &said {
        out.push((YOU, format!("You said: “{}”", short(text, quote))));
    }
    said.is_some()
}

/// How `task` came to be, with what was said about it whole.
pub(crate) fn begun(conn: &Connection, task: &Task) -> Vec<Told> {
    let mut out = Vec::new();
    beginning(conn, task, WHOLE, &mut out);
    out
}

/// How the work came to be: from the words that asked for it down to `task`. `quote`: the most
/// characters of what was said.
fn beginning(conn: &Connection, task: &Task, quote: usize, out: &mut Vec<Told>) {
    let mut line = vec![task.clone()];
    let mut offered = false;
    while let Some(parent) = line.last().and_then(|t| t.parent) {
        if is_conversation(conn, parent) {
            offered = true;
            break;
        }
        // a parent is older than its child, so this ends
        let Some(p) = reader::task(conn, parent) else {
            break;
        };
        line.push(p);
    }
    let first = line.pop().unwrap_or_else(|| task.clone());
    let title = short(&first.title, QUOTE);
    let by = creator(conn, first.id);
    let said = by.is_some_and(|(exec, _)| asked(conn, exec, quote, out));
    if let Some(of) = tries(conn, first.id) {
        let ended = reader::task(conn, of).map_or_else(String::new, |t| match stopped(conn, of) {
            Some(_) => ", which you had stopped".into(),
            None => format!(", which ended {}", t.status),
        });
        let at = decisions(conn, first.id).first().map(|d| moment(&d.at));
        let when = at.map_or_else(String::new, |at| format!(" · {at}"));
        out.push((YOU, format!("You had “{title}” tried again{ended}{when}")));
    } else if offered && by.is_none() && picked(conn, &first).is_some() {
        // told with the first goal below
    } else if offered && by.is_none() {
        // no script offered it: it is there because you asked for it by name
        out.push((YOU, format!("You asked for it yourself: “{title}”")));
    } else if offered {
        if !said {
            let lost = "What you said before it is not on record".to_owned();
            out.push((THESEUS, lost));
        }
        out.push((WORK, format!("Theseus offered: “{title}”")));
        let decided = decisions(conn, first.id);
        for d in &decided {
            let when = moment(&d.at);
            out.push(match (d.started, d.standing) {
                (true, false) => (YOU, format!("You started it · {when}")),
                (true, true) => (
                    THESEUS,
                    format!("Theseus started it, as you had told it to do without asking · {when}"),
                ),
                (false, _) => (YOU, format!("You said not yet · {when}")),
            });
        }
        if first.status == TaskStatus::Proposed && decided.is_empty() {
            out.push((WORK, "It waits for you to start it".into()));
        }
    } else {
        out.push(match (by, first_origin(conn, first.id)) {
            (Some(_), _) => (
                WORK,
                format!("Theseus proposed “{title}” during other work"),
            ),
            (None, Some(Origin::Dream)) => {
                (THESEUS, format!("Theseus took up “{title}” in a dream"))
            }
            (None, _) => (
                WORK,
                format!("“{title}” was begun directly, not from the talk"),
            ),
        });
    }
    first_goal(conn, &first, out);
    for part in line.iter().rev() {
        let title = short(&part.title, QUOTE);
        out.push((WORK, format!("“{title}” was split off as a part of it")));
    }
}

/// The card the first goal was picked on, and the script that put it in the talk, if `task` is the
/// work on it and the goal came from there.
fn picked(conn: &Connection, task: &Task) -> Option<(i64, ExecutionId)> {
    let g = theseus_genesis::recall(conn).filter(|g| g.task == Some(task.id.0))?;
    let id = g.offer?;
    let sql = "SELECT execution FROM action_offers WHERE id = ?1";
    let exec = conn.query_row(sql, [id], |r| r.get(0).map(ExecutionId));
    Some((id, exec.ok()?))
}

/// What you said about your first goal, and that you agreed to it, if `task` is the work on it.
fn first_goal(conn: &Connection, task: &Task, out: &mut Vec<Told>) {
    let Some(g) = theseus_genesis::recall(conn).filter(|g| g.task == Some(task.id.0)) else {
        return;
    };
    if let Some((id, exec)) = picked(conn, task) {
        asked(conn, exec, QUOTE, out);
        let goal = short(&g.stated, QUOTE);
        out.push((
            THESEUS,
            format!("Theseus put it on a card: “{goal}” · /why offer/{id}"),
        ));
        out.push((YOU, "You picked it as your first goal".into()));
    }
    if g.goal != g.stated {
        let goal = short(&g.goal, QUOTE);
        out.push((YOU, format!("You changed it to “{goal}”")));
    }
    for l in CARD.into_iter().filter(|l| *l != Line::Goal) {
        out.push(match line(&g, l) {
            Some(said) => (YOU, format!("{}: “{}”", label(&g, l), short(said, QUOTE))),
            None => (THESEUS, format!("{}: you left it open", label(&g, l))),
        });
    }
    if let Some((_, at)) = &g.agreed {
        out.push((YOU, format!("You agreed to start it · {}", moment(at))));
    }
}

/// What was asked of you along the way, by the work or before it could begin.
fn questions(conn: &Connection, task: TaskId, out: &mut Vec<Told>) {
    let gates = if has_table(conn, "dispatches").unwrap_or(false) {
        "UNION SELECT gate FROM dispatches WHERE task_id = ?1 AND gate IS NOT NULL"
    } else {
        ""
    };
    let found: Vec<(String, Option<String>, bool)> = collect(
        conn,
        &format!(
            "SELECT question, answer,
               EXISTS (SELECT 1 FROM executions e WHERE e.id = execution_id AND e.status = 'parked')
             FROM petitions WHERE execution_id IN (
               SELECT c.execution_id FROM run_calls c JOIN runs r ON r.id = c.run_id
               WHERE r.task_id = ?1 {gates}) ORDER BY id"
        ),
        [task.0],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .unwrap_or_default();
    let earlier = found.len().saturating_sub(QUESTIONS);
    if earlier > 0 {
        let s = if earlier == 1 { "" } else { "s" };
        out.push((
            THESEUS,
            format!("You were asked {earlier} earlier question{s}"),
        ));
    }
    for (question, answer, open) in &found[earlier..] {
        let question = short(question, QUOTE);
        out.push((THESEUS, format!("You were asked: “{question}”")));
        out.push(match answer {
            Some(a) => (YOU, format!("You answered: “{}”", short(a, QUOTE))),
            None if *open => (GOING, WAITS.into()),
            None => (ENDED, "It was stopped before you answered".into()),
        });
    }
}

/// What the work, or one step of it, changed: as much as the journal tells.
fn changes(conn: &Connection, task: TaskId, step: Option<&Exec>, out: &mut Vec<Told>) {
    let (of, id) = match step {
        Some(e) => ("execution_id = ?1", e.id.0),
        None => (
            "execution_id IN (SELECT c.execution_id FROM run_calls c JOIN runs r ON r.id = c.run_id
              WHERE r.task_id = ?1)",
            task.0,
        ),
    };
    if has_table(conn, "proposals").unwrap_or(false) {
        let targets: Vec<String> = collect(
            conn,
            &format!("SELECT DISTINCT target FROM proposals WHERE {of} ORDER BY target"),
            [id],
            |r| r.get(0),
        )
        .unwrap_or_default();
        if !targets.is_empty() {
            let targets = short(&targets.join(", "), QUOTE);
            out.push((
                CHANGED,
                format!("It proposed changes to what Theseus knows: {targets}"),
            ));
        }
    }
    let count = |calls: &str| -> i64 {
        let sql = format!("SELECT count(*) FROM journal WHERE {of} AND state = 'done' AND {calls}");
        conn.query_row(&sql, [id], |r| r.get(0)).unwrap_or(0)
    };
    const ERROR: &str = "coalesce(json_extract(result, '$.err.name'), '')";
    let (writes, runs) = ("fn IN ('fs.write', 'fs.edit')", "fn = 'sh'");
    let refused = format!("{ERROR} IN ('NotGranted', 'Denied')");
    let times = |n: i64, one: &str, many: &str| match n {
        0 => None,
        1 => Some(one.to_owned()),
        n => Some(many.replace("{}", &n.to_string())),
    };
    let did: Vec<String> = [
        times(
            count(&format!("{writes} AND json_type(result, '$.err') IS NULL")),
            "wrote to a file once",
            "wrote to files {} times",
        ),
        // a command that failed was run all the same
        times(
            count(&format!("{runs} AND NOT {refused}")),
            "ran a command",
            "ran {} commands",
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !did.is_empty() {
        out.push((CHANGED, format!("It {}", did.join(" and "))));
    }
    let kept_from: Vec<&str> = [(writes, "write to a file"), (runs, "run a command")]
        .into_iter()
        .filter(|(calls, _)| count(&format!("{calls} AND {refused}")) > 0)
        .map(|(_, what)| what)
        .collect();
    if !kept_from.is_empty() {
        let what = kept_from.join(" and to ");
        out.push((THESEUS, format!("It tried to {what}, and was refused")));
    }
}

/// What came of one step.
fn this_step(conn: &Connection, task: TaskId, e: &Exec) -> Told {
    let report = e.outcome.as_ref().and_then(|o| {
        let said = o.pointer("/completion/report/summary")?.as_str()?;
        (!said.is_empty()).then(|| flat(said))
    });
    let tail = |text: Option<String>| text.map_or_else(String::new, |t| format!(": {t}"));
    match e.status {
        Status::Done => (ENDED, format!("This step is done{}", tail(report))),
        Status::Failed if stopped(conn, task).is_some() && aborted(e) => {
            (ENDED, "This step was cut short by that".into())
        }
        Status::Failed | Status::Diverged => {
            (FAILED, format!("This step failed{}", tail(e.cause())))
        }
        Status::Parked if reader::waits(conn, e.id) => {
            (GOING, "This step waits for your answer".into())
        }
        Status::Parked => (GOING, "This step is paused".into()),
        Status::Running if attended(conn, task, e) => (GOING, "This step is at work".into()),
        Status::Running => (CUT, "This step was cut off; nobody works on it now".into()),
    }
}

/// `e` ended because its run was stopped.
pub(crate) fn aborted(e: &Exec) -> bool {
    let error = e.outcome.as_ref().and_then(|o| o.pointer("/error/name"));
    error.is_some_and(|name| name == "Stopped")
}

/// Somebody is on `e`, a step of `task`, right now, in this process or another.
fn attended(conn: &Connection, task: TaskId, e: &Exec) -> bool {
    let Some(db) = conn.path().map(Path::new) else {
        return false;
    };
    match e.origin {
        Origin::Waking if is_conversation(conn, task) => answering(db),
        Origin::Waking => held(db, &task).is_some(),
        _ => kept(db),
    }
}

/// When the sovereign stopped `task`, if they did.
pub(crate) fn stopped(conn: &Connection, task: TaskId) -> Option<String> {
    let sql = "SELECT at FROM stops WHERE task_id = ?1";
    conn.query_row(sql, [task.0], |r| r.get(0)).ok()
}

/// The ended work that `task` tries once more.
pub(crate) fn tries(conn: &Connection, task: TaskId) -> Option<TaskId> {
    let sql = "SELECT of FROM tries WHERE task_id = ?1";
    conn.query_row(sql, [task.0], |r| r.get(0).map(TaskId)).ok()
}

/// How the work stands, or ended and why.
fn ending(conn: &Connection, task: &Task) -> Option<Told> {
    if task.was_stopped() {
        return Some((ENDED, "What it did until then stays".into()));
    }
    let report = talk::report(conn, task.id.0).ok().flatten();
    let tail = report.map_or_else(String::new, |r| format!(": {}", flat(&r)));
    Some(match task.status {
        TaskStatus::Proposed => return None,
        TaskStatus::Replaced => {
            let newer = newer_offer(conn, task.id).ok().flatten();
            let newer = newer.and_then(|n| reader::task(conn, n));
            let newer = newer.map_or_else(
                || "a newer offer".to_owned(),
                |t| format!("the newer offer “{}”", t.title),
            );
            (ENDED, format!("It never started: {newer} took its place"))
        }
        TaskStatus::Active => (GOING, format!("{UNFINISHED}{tail}")),
        TaskStatus::Done => (ENDED, format!("The work is done{tail}")),
        TaskStatus::Partial => (ENDED, format!("The work is done in part{tail}")),
        TaskStatus::Blocked => (FAILED, format!("The work is blocked{tail}")),
        TaskStatus::Failed => (FAILED, format!("The work failed{tail}")),
    })
}

/// `It serves “Repo hygiene”, for “Halve the burden”, for “Theseus”, the purpose of this
/// project`: the way up, by the names of then. What became of the goal since is said after it.
fn serves(conn: &Connection, worlds: Worlds<'_>, task: &Task) -> String {
    let id = task.serves.as_str();
    match worlds.of(Some(conn), task.id) {
        Stood::Then(Past::World(then)) => {
            let title = then.read(id).map(why::title);
            let since = title.and_then(|title| since(worlds.now, id, title));
            let since = since.map_or_else(String::new, |s| format!(". {}", capital(&s)));
            format!("{}{since}", way_up(&then, task))
        }
        Stood::Then(Past::Reading) => format!("It serves {id}"),
        Stood::Then(Past::Lost) => {
            let up = way_up(worlds.now, task);
            format!("{up}. That is by today's names: git no longer has those of then")
        }
        Stood::Now => way_up(worlds.now, task),
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn way_up(bundle: &Bundle, task: &Task) -> String {
    let id = task.serves.as_str();
    let Some(first) = bundle.read(id) else {
        if crate::model::before_a_world(bundle, id) {
            return "There is no goal yet for it to serve".into();
        }
        return format!("It serves {id}, which is not in this World");
    };
    let mut text = match why::title(first) {
        title if title == task.title => "It serves the goal of the same name".to_owned(),
        title => format!("It serves “{title}”"),
    };
    let Some(up) = bundle.why(id) else {
        return text;
    };
    for hop in &up.hops {
        if let Some(c) = bundle.read(hop.to.as_str()) {
            let name = why::called(bundle, c);
            if name == why::OPEN {
                text.push_str("; what that is for is not decided yet");
                return text;
            }
            text.push_str(&format!(", for “{}”", short(&name, QUOTE)));
        }
    }
    text.push_str(match up.end {
        ThreadEnd::Vision => ", the purpose of this project",
        _ => ", and nothing says yet what that is for",
    });
    text
}

pub(crate) fn is_conversation(conn: &Connection, task: TaskId) -> bool {
    has_table(conn, "conversations").unwrap_or(false)
        && conn
            .query_row(
                "SELECT 1 FROM conversations WHERE task_id = ?1",
                [task.0],
                |_| Ok(()),
            )
            .optional()
            .is_ok_and(|r| r.is_some())
}

/// The call that proposed a Task, if a script did.
pub(crate) fn creator(conn: &Connection, task: TaskId) -> Option<(ExecutionId, i64)> {
    conn.query_row(
        "SELECT created_by_execution, created_by_seq FROM tasks
         WHERE id = ?1 AND created_by_execution IS NOT NULL",
        [task.0],
        |r| Ok((ExecutionId(r.get(0)?), r.get(1)?)),
    )
    .ok()
}

/// What was decided about an offer, in order.
pub(crate) fn decisions(conn: &Connection, task: TaskId) -> Vec<Decided> {
    if !has_table(conn, "talk").unwrap_or(false) {
        return Vec::new();
    }
    // a start under a standing order names it, in a ledger that has them
    let standing = conn
        .prepare("SELECT standing FROM talk LIMIT 0")
        .map_or("0", |_| "standing IS NOT NULL");
    collect(
        conn,
        &format!(
            "SELECT id, kind = 'started', {standing}, at FROM talk
             WHERE offer = ?1 AND kind IN ('started', 'not_yet') ORDER BY id"
        ),
        [task.0],
        |r| {
            Ok(Decided {
                message: r.get(0)?,
                started: r.get(1)?,
                standing: r.get(2)?,
                at: r.get(3)?,
            })
        },
    )
    .unwrap_or_default()
}

fn offered_by(conn: &Connection, exec: ExecutionId) -> Vec<String> {
    let sql = "SELECT title FROM tasks WHERE created_by_execution = ?1 ORDER BY id";
    collect(conn, sql, [exec.0], |r| r.get(0)).unwrap_or_default()
}

fn first_origin(conn: &Connection, task: TaskId) -> Option<Origin> {
    let sql = "SELECT origin FROM runs WHERE task_id = ?1 ORDER BY id LIMIT 1";
    let origin: String = conn.query_row(sql, [task.0], |r| r.get(0)).ok()?;
    origin.parse().ok()
}

#[cfg(test)]
mod tests {
    use theseus_genesis::{Event, Store};
    use theseus_ledger::{ActOption, Attempt, Ledger, NewExecution, NewRun, NewTask, PlankSet};

    use super::*;

    fn told(conn: &Connection, bundle: &Bundle, task: TaskId) -> Vec<String> {
        let worlds = Worlds {
            now: bundle,
            then: &|_| Past::Lost,
        };
        let story = story(conn, worlds, &Cite::Task(task)).into_iter();
        story.map(|(_, text)| text).collect()
    }

    /// GenesisTalk.tla `BeginByPick`: the work leads back to the words it came from.
    #[test]
    fn a_goal_picked_from_the_talk_says_what_was_said_first() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.sqlite");
        let l = Ledger::open(&db).unwrap();
        let talk = l.open_conversation("Talk", "world.md").unwrap();
        let said = l.say(talk, "Do that", None).unwrap();
        let run = NewRun {
            task: talk,
            origin: Origin::Waking,
            role: "theseus".into(),
            model: "deep".into(),
            plank_set: PlankSet::default(),
            world: None,
        };
        let run = l.create_reply(said, &run, &Attempt::default()).unwrap();
        let script = NewExecution {
            run_id: None,
            code: "1".into(),
            origin: Origin::Waking,
            plank_set: PlankSet::default(),
            role: "theseus".into(),
            model: None,
        };
        let exec = l.create_call_execution(run, "card", &script).unwrap();
        let option = ActOption {
            name: "goal.first".into(),
            line: "/genesis A dry run".into(),
            button: "Start with this".into(),
            says: String::new(),
            look: false,
            note: String::new(),
            keeps: None,
            tells: None,
        };
        let offer = l.offer_acts(exec, 1, &[option]).unwrap();
        let conn = Connection::open(&db).unwrap();

        // before there is a World the talk serves nothing, and nothing is broken
        let world = dir.path().join("world");
        std::fs::create_dir(&world).unwrap();
        let bundle = Bundle::load(&world).unwrap();
        let before = told(&conn, &bundle, talk);
        assert_eq!(
            before.last().unwrap(),
            "There is no goal yet for it to serve"
        );
        // a page that is there and cannot be read is another matter
        std::fs::write(world.join("world.md"), b"\xff\xfe").unwrap();
        let bundle = Bundle::load(&world).unwrap();
        let broken = told(&conn, &bundle, talk);
        assert!(
            broken.last().unwrap().contains("not in this World"),
            "{broken:?}"
        );

        let task = NewTask {
            title: "A dry run".into(),
            serves: "goals/first-goal.md".into(),
            status: TaskStatus::Active,
            parent: Some(talk),
            created_by: None,
        };
        let task = l.create_task(&task).unwrap();
        let store = Store::open(&db).unwrap();
        let goal = "A dry run".into();
        let offer = Some(offer.0);
        store
            .append(&Event::Begun {
                goal,
                offer,
                project: None,
            })
            .unwrap();
        for question in Line::QUESTIONS {
            let text = None;
            store.append(&Event::Answered { question, text }).unwrap();
        }
        let text = "Run it dry, twice".into();
        let line = Line::Goal;
        store.append(&Event::Edited { line, text }).unwrap();
        store.append(&Event::Agreed { card: 2 }).unwrap();
        store.append(&Event::Launched { task: task.0 }).unwrap();
        let story = told(&conn, &bundle, task);
        assert_eq!(
            story[..4],
            [
                "You said: “Do that”",
                "Theseus put it on a card: “A dry run” · /why offer/1",
                "You picked it as your first goal",
                "You changed it to “Run it dry, twice”",
            ],
            "{story:?}"
        );
    }
}
