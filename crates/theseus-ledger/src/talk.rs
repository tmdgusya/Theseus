//! Conversations (`spec/Conversation.tla`): the log of what the sovereign said and what became
//! of the work offered in reply. The order of replies and the rule that offered work waits for
//! the sovereign are the schema's, so no caller can get around them.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::proposals::has_table;
use crate::words::LINE;
use crate::{
    Attempt, Error, Ledger, MessageId, ModeChangeId, NewRun, NewTask, Orders, PetitionId,
    ProposalId, Ref, Result, RunId, TASK_COLUMNS, TASK_STATUS, Talk, TalkKind, Task, TaskId,
    TaskStatus, WordId,
};

/// What a conversation's Task is called.
pub const CONVERSATION: &str = "Talk with the sovereign";

const COLUMNS: &str = "t.id, t.conversation, t.kind, t.text, t.about, t.offer, t.at,
    (SELECT run_id FROM replies WHERE message = t.id), t.standing, t.proposal, t.work, t.word";

/// TalkBehind.tla `Offered`: the message in whose answer `task` was offered, or the work it is a part
/// of or tries again. `None` when nobody offered it in a talk.
pub fn offered_in(conn: &Connection, task: TaskId) -> Result<Option<MessageId>> {
    let sql = format!(
        "WITH RECURSIVE {LINE}, up (run) AS (
           SELECT c.run_id FROM line JOIN tasks t USING (id)
           JOIN conversations v ON v.task_id = t.parent
           JOIN run_calls c ON c.execution_id = t.created_by_execution
           WHERE NOT EXISTS (SELECT 1 FROM tries WHERE task_id = t.id)
           UNION SELECT r.retry_of FROM up JOIN runs r ON r.id = up.run WHERE r.retry_of IS NOT NULL)
         SELECT p.message FROM up JOIN replies p ON p.run_id = up.run"
    );
    let message = conn.query_row(&sql, [task.0], |r| r.get(0).map(MessageId));
    Ok(message.optional()?)
}

impl Ledger {
    /// Opens a conversation that serves the concept `serves`: a Task that stands as long as the
    /// ledger does.
    pub fn open_conversation(&self, title: &str, serves: &str) -> Result<TaskId> {
        let tx = self.write()?;
        let task = NewTask {
            title: title.to_owned(),
            serves: serves.to_owned(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        };
        let id = crate::insert_task(&tx, &task, &Orders::default())?;
        tx.execute("INSERT INTO conversations (task_id) VALUES (?1)", [id.0])?;
        tx.commit()?;
        Ok(id)
    }

    /// The conversation opened last: begun, or gone back to.
    pub fn conversation(&self) -> Result<Option<TaskId>> {
        Ok(self
            .conn
            .query_row(
                "SELECT conversation FROM conversation_opens ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0).map(TaskId),
            )
            .optional()?)
    }

    /// Goes back to an earlier conversation, which goes on where it stopped.
    pub fn reopen_conversation(&self, conversation: TaskId) -> Result<()> {
        if !self.is_conversation(conversation)? {
            return Err(Error::Invalid(format!(
                "{conversation} is not a conversation"
            )));
        }
        self.conn.execute(
            "INSERT INTO conversation_opens (conversation) VALUES (?1)",
            [conversation.0],
        )?;
        Ok(())
    }

    /// The other conversations in which something was said, the one opened last first, each with
    /// its first message.
    pub fn earlier_conversations(&self) -> Result<Vec<Talk>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM talk t
             JOIN (SELECT conversation c, max(id) opened FROM conversation_opens GROUP BY c) o
               ON o.c = t.conversation
             WHERE t.id = (SELECT min(id) FROM talk
                           WHERE conversation = t.conversation AND kind = 'said')
               AND o.opened < (SELECT max(id) FROM conversation_opens)
             ORDER BY o.opened DESC"
        ))?;
        let rows = stmt.query_map([], |r| Ok(talk_row(r)))?;
        rows.map(|r| r?).collect()
    }

    /// Every conversation, oldest first.
    pub fn conversations(&self) -> Result<Vec<TaskId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT task_id FROM conversations ORDER BY task_id")?;
        let ids = stmt
            .query_map([], |r| r.get(0).map(TaskId))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    pub fn is_conversation(&self, task: TaskId) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM conversations WHERE task_id = ?1",
                [task.0],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Records what the sovereign said (Conversation.tla `Say`). `about`: the petition or the change
    /// they are talking over, which stays open, or the work they are talking about.
    pub fn say(&self, conversation: TaskId, text: &str, about: Option<Ref>) -> Result<MessageId> {
        let (petition, proposal, work) = match about {
            None => (None, None, None),
            Some(Ref::Petition(p)) => (Some(p.0), None, None),
            Some(Ref::Proposal(p)) => (None, Some(p.0), None),
            Some(Ref::Task(t)) => (None, None, Some(t.0)),
            Some(other) => {
                return Err(Error::Invalid(format!("{other} is not talked over")));
            }
        };
        self.conn.execute(
            "INSERT INTO talk (conversation, kind, text, about, proposal, work)
             VALUES (?1, 'said', ?2, ?3, ?4, ?5)",
            params![conversation.0, text, petition, proposal, work],
        )?;
        Ok(MessageId(self.conn.last_insert_rowid()))
    }

    /// Everything in a conversation's log, oldest first.
    pub fn talk(&self, conversation: TaskId) -> Result<Vec<Talk>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM talk t WHERE t.conversation = ?1 ORDER BY t.id"
        ))?;
        let rows = stmt.query_map([conversation.0], |r| Ok(talk_row(r)))?;
        rows.map(|r| r?).collect()
    }

    pub fn message(&self, id: MessageId) -> Result<Talk> {
        let sql = format!("SELECT {COLUMNS} FROM talk t WHERE t.id = ?1");
        self.conn
            .query_row(&sql, [id.0], |r| Ok(talk_row(r)))
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("no {id}")))?
    }

    /// The oldest message of a conversation that no run has taken up.
    pub fn waiting_message(&self, conversation: TaskId) -> Result<Option<Talk>> {
        self.conn
            .query_row(
                &format!(
                    "SELECT {COLUMNS} FROM talk t WHERE t.conversation = ?1 AND t.kind = 'said'
                     AND NOT EXISTS (SELECT 1 FROM replies WHERE message = t.id)
                     ORDER BY t.id LIMIT 1"
                ),
                [conversation.0],
                |r| Ok(talk_row(r)),
            )
            .optional()?
            .transpose()
    }

    /// The run that answers `message` (Conversation.tla `ReplyStart`), created together with the
    /// record of what it answers. Refused while another reply is open or an older message waits.
    pub fn create_reply(
        &self,
        message: MessageId,
        run: &NewRun,
        attempt: &Attempt,
    ) -> Result<RunId> {
        let tx = self.write()?;
        let id = crate::insert_run(&tx, run, attempt)?;
        tx.execute(
            "INSERT INTO replies (message, run_id) VALUES (?1, ?2)",
            params![message.0, id.0],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// The message `run` answers, itself or as a retry of the run that first took it up.
    pub fn message_of(&self, run: RunId) -> Result<Option<Talk>> {
        self.conn
            .query_row(
                &format!(
                    "WITH RECURSIVE line(id) AS (
                       SELECT ?1 UNION ALL
                       SELECT r.retry_of FROM runs r JOIN line l ON r.id = l.id
                       WHERE r.retry_of IS NOT NULL)
                     SELECT {COLUMNS} FROM talk t JOIN replies p ON p.message = t.id
                     WHERE p.run_id IN (SELECT id FROM line)"
                ),
                [run.0],
                |r| Ok(talk_row(r)),
            )
            .optional()?
            .transpose()
    }

    /// The message whose answer offered `task`, or the work that it tries again.
    pub fn asked_in(&self, task: TaskId) -> Result<Option<MessageId>> {
        let sql = "WITH RECURSIVE line (id) AS (
               SELECT ?1 UNION SELECT y.of FROM tries y JOIN line ON y.task_id = line.id)
             SELECT c.run_id FROM line l JOIN tasks t ON t.id = l.id
             JOIN run_calls c ON c.execution_id = t.created_by_execution
             ORDER BY t.id LIMIT 1";
        let run = self.conn.query_row(sql, [task.0], |r| Ok(RunId(r.get(0)?)));
        Ok(match run.optional()? {
            Some(run) => self.message_of(run)?.map(|m| m.id),
            None => None,
        })
    }

    /// [`offered_in`].
    pub fn offered_in(&self, task: TaskId) -> Result<Option<MessageId>> {
        offered_in(&self.conn, task)
    }

    /// The Tasks Theseus offered while answering `message`, oldest first.
    pub fn offers(&self, message: MessageId) -> Result<Vec<Task>> {
        self.task_list(
            &format!(
                "SELECT {TASK_COLUMNS} FROM tasks WHERE created_by_execution IN (
               WITH RECURSIVE line(id) AS (
                 SELECT run_id FROM replies WHERE message = ?1
                 UNION ALL SELECT r.id FROM runs r JOIN line l ON r.retry_of = l.id)
               SELECT execution_id FROM run_calls WHERE run_id IN (SELECT id FROM line))
             ORDER BY id"
            ),
            message.0,
        )
    }

    /// The last run in the line of retries that begins at `run`.
    pub fn last_attempt(&self, run: RunId) -> Result<RunId> {
        Ok(RunId(self.conn.query_row(
            "WITH RECURSIVE line(id) AS (
               SELECT ?1 UNION ALL SELECT r.id FROM runs r JOIN line l ON r.retry_of = l.id)
             SELECT max(id) FROM line",
            [run.0],
            |r| r.get(0),
        )?))
    }

    /// [`Ledger::last_attempt`] for every answer in `conversation`, by the run that first took the
    /// message up. Asked for one at a time, each reads all the runs there are.
    pub fn last_attempts(&self, conversation: TaskId) -> Result<BTreeMap<RunId, RunId>> {
        let mut stmt = self.conn.prepare(
            "WITH RECURSIVE line(first, id) AS (
               SELECT p.run_id, p.run_id FROM talk t JOIN replies p ON p.message = t.id
               WHERE t.conversation = ?1
               UNION ALL SELECT l.first, r.id FROM runs r JOIN line l ON r.retry_of = l.id)
             SELECT first, max(id) FROM line GROUP BY first",
        )?;
        let rows = stmt.query_map([conversation.0], |r| {
            Ok((RunId(r.get(0)?), RunId(r.get(1)?)))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The sovereign starts a Task offered in a conversation (Conversation.tla `Start`), which
    /// makes it active, or says not yet (`NotYet`), which leaves it open. Refused for any other
    /// Task, and for one already started.
    pub fn decide_offer(&self, task: TaskId, start: bool) -> Result<MessageId> {
        let kind = if start {
            TalkKind::Started
        } else {
            TalkKind::NotYet
        };
        self.decide(task, kind, None, false)
    }

    /// The same as starting it with [`Ledger::decide_offer`], from a card that said that the work
    /// also starts what it plans (Parts.tla `Start`).
    pub fn start_with_plans(&self, task: TaskId) -> Result<MessageId> {
        self.decide(task, TalkKind::Started, None, true)
    }

    /// Writes down what became of an open offer; `standing`: the order that decided it; `plans`:
    /// its card said that it starts what it plans.
    pub(crate) fn decide(
        &self,
        task: TaskId,
        kind: TalkKind,
        standing: Option<ModeChangeId>,
        plans: bool,
    ) -> Result<MessageId> {
        let tx = self.write()?;
        let conversation: Option<i64> = tx
            .query_row(
                "SELECT c.task_id FROM tasks t JOIN conversations c ON c.task_id = t.parent
                 WHERE t.id = ?1 AND t.status = 'proposed'",
                [task.0],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(newer) = newer_offer(&tx, task)? {
            let title: String =
                tx.query_row("SELECT title FROM tasks WHERE id = ?1", [newer.0], |r| {
                    r.get(0)
                })?;
            return Err(Error::Invalid(format!(
                "a newer offer took the place of {task}: {newer} “{title}”"
            )));
        }
        let conversation = conversation.ok_or_else(|| {
            Error::Invalid(format!(
                "{task} is not a Task offered in a conversation and waiting to be started"
            ))
        })?;
        tx.execute(
            "INSERT INTO talk (conversation, kind, offer, standing) VALUES (?1, ?2, ?3, ?4)",
            params![conversation, kind.as_str(), task.0, standing.map(|o| o.0)],
        )?;
        let id = MessageId(tx.last_insert_rowid());
        if plans {
            promise(&tx, task)?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// The sovereign orders work outright (Conversation.tla `Order`): a new Task of `conversation`,
    /// written there as started in the commit that makes it, so its end is told there too.
    pub fn order_task(
        &self,
        conversation: TaskId,
        title: &str,
        serves: &str,
        role: &str,
    ) -> Result<TaskId> {
        let tx = self.write()?;
        let task = NewTask {
            title: title.to_owned(),
            serves: serves.to_owned(),
            status: TaskStatus::Proposed,
            parent: Some(conversation),
            created_by: None,
        };
        let orders = Orders {
            role: Some(role.to_owned()),
            ..Orders::default()
        };
        let id = crate::insert_task(&tx, &task, &orders)?;
        tx.execute(
            "INSERT INTO talk (conversation, kind, offer) VALUES (?1, 'started', ?2)",
            params![conversation.0, id.0],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// The sovereign has the work of `task`, an offer that ended, tried again (Conversation.tla
    /// `Again`): a new Task of the same title, goal and role, started at once. What was agreed about
    /// the first holds for it too ([`crate::agreed`]). Refused for any
    /// other Task, and for one that was tried again already. When a limit ended the work
    /// ([`crate::cut_short`]), the new Task goes on from there. `plans`: its card said that the new
    /// try starts what it plans (Parts.tla `Again`).
    pub fn try_again(&self, task: TaskId, plans: bool) -> Result<TaskId> {
        let old = self.task(task)?;
        let tx = self.write()?;
        let new = NewTask {
            title: old.title,
            serves: old.serves,
            status: TaskStatus::Proposed,
            parent: old.parent,
            created_by: None,
        };
        let orders = Orders {
            role: old.role,
            ..Orders::default()
        };
        let id = crate::insert_task(&tx, &new, &orders)?;
        tx.execute(
            "INSERT INTO tries (task_id, of) VALUES (?1, ?2)",
            params![id.0, task.0],
        )?;
        tx.execute(
            "INSERT INTO talk (conversation, kind, offer) SELECT parent, 'started', id FROM tasks WHERE id = ?1",
            [id.0],
        )?;
        if plans {
            promise(&tx, id)?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// The Task whose work `task` tries again, if it does.
    pub fn tries(&self, task: TaskId) -> Result<Option<TaskId>> {
        Ok(self
            .conn
            .query_row("SELECT of FROM tries WHERE task_id = ?1", [task.0], |r| {
                r.get(0).map(TaskId)
            })
            .optional()?)
    }

    /// Whether the work of `task` was tried again already.
    pub fn tried(&self, task: TaskId) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM tries WHERE of = ?1)";
        Ok(self.conn.query_row(sql, [task.0], |r| r.get(0))?)
    }

    /// Started offers whose work has not ended and that no run works on now.
    pub fn started_idle(&self) -> Result<Vec<TaskId>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id FROM talk l JOIN tasks t ON t.id = l.offer
             WHERE l.kind = 'started' AND t.status = 'active'
               AND NOT EXISTS (SELECT 1 FROM runs WHERE task_id = t.id AND status = 'running') ORDER BY t.id",
        )?;
        let ids = stmt
            .query_map([], |r| r.get(0).map(TaskId))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }
}

/// The card `work` was started from said that it starts what it plans.
fn promise(tx: &Connection, work: TaskId) -> Result<()> {
    let sql = "INSERT INTO part_picks (work, after_stop) SELECT ?1, id FROM last_all_stop";
    tx.execute(sql, [work.0])?;
    Ok(())
}

/// The offer that took the place of `task`, the last one when that was replaced too.
pub fn newer_offer(conn: &Connection, task: TaskId) -> Result<Option<TaskId>> {
    if !has_table(conn, "replaced_offers")? {
        return Ok(None);
    }
    let sql = "WITH RECURSIVE line (id) AS (
                 SELECT ?1 UNION SELECT r.by FROM line l JOIN replaced_offers r ON r.task_id = l.id)
               SELECT max(id) FROM line";
    let last: i64 = conn.query_row(sql, [task.0], |r| r.get(0))?;
    Ok((last != task.0).then_some(TaskId(last)))
}

/// Whether two offers have the same title, spaces, case and the punctuation around it aside. Titles
/// that only look alike are different ones: "Port it to C" and "Port it to C++" are two pieces of
/// work.
fn same_title(a: &str, b: &str) -> bool {
    let around = |c: char| {
        c.is_whitespace() || ".,!?:;\"'()".contains(c) || matches!(u32::from(c), 0x2018..=0x201f)
    };
    let words = |title: &str| {
        let words = title.trim_matches(around).split_whitespace();
        words.collect::<Vec<_>>().join(" ").to_lowercase()
    };
    words(a) == words(b)
}

/// Closes the offers whose place `id`, which is being made in `tx` as `new`, takes: those in `named`,
/// and of its own talk one with the same title (Conversation.tla `Propose`). Writes down that it has
/// the title of work that was stopped (`TwinStopped`).
pub(crate) fn replace_offers(
    tx: &Connection,
    id: TaskId,
    new: &NewTask,
    named: &[TaskId],
) -> Result<()> {
    let talk = |task: TaskId| -> Result<Option<i64>> {
        let sql = "SELECT t.parent FROM tasks t JOIN conversations c ON c.task_id = t.parent
                   WHERE t.id = ?1";
        Ok(tx.query_row(sql, [task.0], |r| r.get(0)).optional()?)
    };
    let own = talk(id)?.filter(|_| new.created_by.is_some());
    let mut old = Vec::new();
    for &task in named {
        let (title, status): (String, String) = tx
            .query_row(
                &format!("SELECT title, {TASK_STATUS} FROM tasks WHERE id = ?1"),
                [task.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("{task} does not exist")))?;
        let why = match status.as_str() {
            _ if own.is_none() || talk(task)?.is_none() => {
                "only work offered in a conversation is replaced, by another offer".to_owned()
            }
            "proposed" => {
                if !old.contains(&task) {
                    old.push(task);
                }
                continue;
            }
            "replaced" => match newer_offer(tx, task)? {
                Some(newer) => format!("{newer} took its place already; name that one"),
                None => "it was replaced already".into(),
            },
            "active" => {
                "they have started it, so it is no offer any more. Offer to stop it first".into()
            }
            _ => "it has ended; offer the new work without `replaces`".into(),
        };
        return Err(Error::Invalid(format!(
            "nothing takes the place of {task} “{title}”: {why}"
        )));
    }
    if let Some(own) = own {
        // one that this comes after is another piece of work, whatever it is called
        let mut stmt = tx.prepare(&format!(
            "WITH RECURSIVE line (id) AS (
               SELECT ?2 UNION SELECT w.after FROM line l JOIN task_waits w ON w.task_id = l.id)
             SELECT id, title, {TASK_STATUS} FROM tasks
             WHERE parent = ?1 AND id < ?2 AND id NOT IN (SELECT id FROM line)"
        ))?;
        let rows = stmt.query_map([own, id.0], |r| {
            Ok((
                TaskId(r.get(0)?),
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut last = None;
        for row in rows {
            let (task, title, status) = row?;
            if !same_title(&title, &new.title) {
                continue;
            }
            let start = "SELECT id FROM talk WHERE offer = ?1 AND kind = 'started'";
            let start: Option<i64> = tx.query_row(start, [task.0], |r| r.get(0)).optional()?;
            last = last.max(start.map(|at| (at, task.0)));
            match status.as_str() {
                "proposed" if !old.contains(&task) => old.push(task),
                "active" => {
                    return Err(Error::Invalid(format!(
                        "{task} “{title}” is under way already, and a second crew would do the same work. To have it done another way, offer to stop it, and offer the work anew once it is stopped; give other work another title"
                    )));
                }
                _ => {}
            }
        }
        if let Some((_, last)) = last {
            tx.execute(
                "INSERT INTO offers_again (task_id, of) SELECT ?1, task_id FROM stops WHERE task_id = ?2",
                params![id.0, last],
            )?;
        }
    }
    for task in old {
        tx.execute(
            "INSERT INTO replaced_offers (task_id, by) VALUES (?1, ?2)",
            params![task.0, id.0],
        )
        .map_err(|e| match e.to_string().contains("wait for itself") {
            true => Error::Invalid(format!(
                "it cannot come after work that waits for {task}, whose place it takes: offer that work anew too"
            )),
            false => e.into(),
        })?;
    }
    Ok(())
}

impl Ledger {
    /// [`newer_offer`].
    pub fn newer_offer(&self, task: TaskId) -> Result<Option<TaskId>> {
        newer_offer(&self.conn, task)
    }

    /// The offers whose place `task` took, oldest first.
    pub fn replaced_by(&self, task: TaskId) -> Result<Vec<TaskId>> {
        let sql = "SELECT task_id FROM replaced_offers WHERE by = ?1 ORDER BY task_id";
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([task.0], |r| r.get(0).map(TaskId))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn talk_row(r: &Row) -> Result<Talk> {
    Ok(Talk {
        id: MessageId(r.get(0)?),
        conversation: TaskId(r.get(1)?),
        kind: r.get::<_, String>(2)?.parse().map_err(Error::Invalid)?,
        text: r.get(3)?,
        about: match (r.get::<_, Option<i64>>(4)?, r.get::<_, Option<i64>>(9)?) {
            (Some(p), _) => Some(Ref::Petition(PetitionId(p))),
            (None, Some(p)) => Some(Ref::Proposal(ProposalId(p))),
            (None, None) => r.get::<_, Option<i64>>(10)?.map(|t| Ref::Task(TaskId(t))),
        },
        word: r.get::<_, Option<i64>>(11)?.map(WordId),
        offer: r.get::<_, Option<i64>>(5)?.map(TaskId),
        at: r.get(6)?,
        reply: r.get::<_, Option<i64>>(7)?.map(RunId),
        standing: r.get::<_, Option<i64>>(8)?.map(ModeChangeId),
    })
}
