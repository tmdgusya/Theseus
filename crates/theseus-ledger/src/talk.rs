//! Conversations (`spec/Conversation.tla`): the log of what the sovereign said and what became
//! of the work offered in reply. The order of replies and the rule that offered work waits for
//! the sovereign are the schema's, so no caller can get around them.

use rusqlite::{OptionalExtension, Row, params};

use crate::{
    Attempt, Error, Ledger, MessageId, ModeChangeId, NewRun, NewTask, Orders, PetitionId,
    ProposalId, Ref, Result, RunId, Talk, TalkKind, Task, TaskId, TaskStatus,
};

/// What a conversation's Task is called.
pub const CONVERSATION: &str = "Talk with the sovereign";

const COLUMNS: &str = "t.id, t.conversation, t.kind, t.text, t.about, t.offer, t.at,
    (SELECT run_id FROM replies WHERE message = t.id), t.standing, t.proposal, t.work";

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

    /// The Tasks Theseus offered while answering `message`, oldest first.
    pub fn offers(&self, message: MessageId) -> Result<Vec<Task>> {
        self.task_list(
            "SELECT id, title, serves, status, parent, created_by_execution, created_by_seq, created_at, role
             FROM tasks WHERE created_by_execution IN (
               WITH RECURSIVE line(id) AS (
                 SELECT run_id FROM replies WHERE message = ?1
                 UNION ALL SELECT r.id FROM runs r JOIN line l ON r.retry_of = l.id)
               SELECT execution_id FROM run_calls WHERE run_id IN (SELECT id FROM line))
             ORDER BY id",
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
            tx.execute("INSERT INTO part_picks (work) VALUES (?1)", [task.0])?;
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
    /// other Task, and for one that was tried again already.
    pub fn try_again(&self, task: TaskId) -> Result<TaskId> {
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
        offer: r.get::<_, Option<i64>>(5)?.map(TaskId),
        at: r.get(6)?,
        reply: r.get::<_, Option<i64>>(7)?.map(RunId),
        standing: r.get::<_, Option<i64>>(8)?.map(ModeChangeId),
    })
}
