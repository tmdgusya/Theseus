//! How much Theseus may do by itself, as the sovereign set it, and the standing order that `yolo`
//! is (`spec/Conversation.tla` `SetMode`, `StartByOrder`). The schema decides what an order
//! covers, so no caller can stretch one.

use rusqlite::{OptionalExtension, Row, params};

use crate::{
    Error, Ledger, MessageId, Mode, ModeChange, ModeChangeId, NewModeChange, Result, RunId,
    TalkKind, TaskId,
};

const COLUMNS: &str = "id, session, was, mode, who, how, at";

/// Who sets the mode. The schema takes no other name.
const SOVEREIGN: &str = "sovereign";

/// Who started an offered Task, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub message: MessageId,
    pub at: String,
    /// The standing order it was started under; `None`: the sovereign started it.
    pub standing: Option<ModeChangeId>,
}

impl Ledger {
    /// Records that the sovereign set the mode; the session's order before it is over. No bridge
    /// is named, so an order given so covers no offer.
    pub fn record_mode(&self, new: &NewModeChange) -> Result<ModeChangeId> {
        self.record_mode_in(None, new)
    }

    /// The same in the bridge named so, whose own answers a standing order covers.
    pub fn record_mode_in(
        &self,
        bridge: Option<&str>,
        new: &NewModeChange,
    ) -> Result<ModeChangeId> {
        self.conn.execute(
            "INSERT INTO mode_changes (session, was, mode, who, how, newest_task, at, bridge)
             VALUES (?1, ?2, ?3, ?4, ?5, (SELECT coalesce(max(id), 0) FROM tasks), ?6, ?7)",
            params![
                new.session.map(|s| s.0),
                new.was.map(Mode::as_str),
                new.mode.as_str(),
                SOVEREIGN,
                new.how,
                new.at,
                bridge
            ],
        )?;
        Ok(ModeChangeId(self.conn.last_insert_rowid()))
    }

    /// Records who takes up the answer that `run` is an attempt at (Conversation.tla `ReplyStart`,
    /// `ReplyResume`): a bridge, or `None` for anything else, such as `theseus say`.
    pub fn record_answerer(&self, run: RunId, bridge: Option<&str>) -> Result<()> {
        self.conn.execute(
            "INSERT INTO answerers (run_id, bridge, newest_task)
             VALUES (?1, ?2, (SELECT coalesce(max(id), 0) FROM tasks))",
            params![run.0, bridge],
        )?;
        Ok(())
    }

    pub fn mode_change(&self, id: ModeChangeId) -> Result<ModeChange> {
        self.conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM mode_changes WHERE id = ?1"),
                [id.0],
                |r| Ok(change_row(r)),
            )
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("no {id}")))?
    }

    /// Every mode set, oldest first.
    pub fn mode_changes(&self) -> Result<Vec<ModeChange>> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {COLUMNS} FROM mode_changes ORDER BY id"))?;
        let rows = stmt.query_map([], |r| Ok(change_row(r)))?;
        rows.map(|r| r?).collect()
    }

    /// `order` is a standing order, and nothing ended it.
    pub fn in_force(&self, order: ModeChangeId) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM standing_orders WHERE id = ?1",
                [order.0],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// The offers `order` covers and that can start now: made after it by an answer of its own
    /// bridge that is over and was not stopped, not put off, waiting for no other Task, and not
    /// bringing back work that the sovereign stopped. Oldest first.
    pub fn covered_offers(&self, order: ModeChangeId) -> Result<Vec<TaskId>> {
        self.task_ids(
            "SELECT t.id FROM tasks t JOIN conversations c ON c.task_id = t.parent
             JOIN standing_orders o ON o.id = ?1 AND t.id > o.newest_task
             JOIN mode_changes m ON m.id = o.id
             JOIN offer_givers g ON g.task_id = t.id AND g.bridge = m.bridge
             WHERE t.status = 'proposed' AND t.id NOT IN (SELECT task_id FROM replaced_offers)
               AND NOT EXISTS (SELECT 1 FROM talk WHERE offer = t.id AND kind = 'not_yet')
               AND NOT EXISTS (SELECT 1 FROM task_waits d JOIN tasks a ON a.id = d.after
                               WHERE d.task_id = t.id AND a.status <> 'done')
               AND t.id NOT IN (SELECT task_id FROM offers_not_settled)
               AND t.id NOT IN (SELECT task_id FROM offers_of_stopped_work)
             ORDER BY t.id",
            order.0,
        )
    }

    /// Proposed Tasks a dispatcher can decide now: not offered in a conversation, not decided
    /// yet, and every Task they wait for finished. Oldest first.
    pub fn ready_tasks(&self) -> Result<Vec<TaskId>> {
        self.task_ids(
            "SELECT t.id FROM tasks t WHERE t.status = 'proposed' AND t.id > ?1
               AND NOT EXISTS (SELECT 1 FROM conversations WHERE task_id = t.parent)
               AND NOT EXISTS (SELECT 1 FROM dispatches WHERE task_id = t.id)
               AND NOT EXISTS (SELECT 1 FROM task_waits d JOIN tasks a ON a.id = d.after
                               WHERE d.task_id = t.id AND a.status IN ('proposed', 'active'))
             ORDER BY t.id",
            0,
        )
    }

    fn task_ids(&self, sql: &str, bind: i64) -> Result<Vec<TaskId>> {
        let mut stmt = self.conn.prepare(sql)?;
        let ids = stmt
            .query_map([bind], |r| r.get(0).map(TaskId))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    /// Theseus starts an offered Task under the sovereign's standing `order` (Conversation.tla
    /// `StartByOrder`). Refused unless the order is in force and covers the offer.
    pub fn start_by_order(&self, task: TaskId, order: ModeChangeId) -> Result<MessageId> {
        self.decide(task, TalkKind::Started, Some(order), false)
    }

    /// Who started `task`; `None` for one that was not offered in a conversation or not started.
    pub fn started(&self, task: TaskId) -> Result<Option<Start>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, at, standing FROM talk WHERE offer = ?1 AND kind = 'started'",
                [task.0],
                |r| {
                    Ok(Start {
                        message: MessageId(r.get(0)?),
                        at: r.get(1)?,
                        standing: r.get::<_, Option<i64>>(2)?.map(ModeChangeId),
                    })
                },
            )
            .optional()?)
    }
}

fn change_row(r: &Row) -> Result<ModeChange> {
    let mode = |s: String| s.parse::<Mode>().map_err(Error::Invalid);
    Ok(ModeChange {
        id: ModeChangeId(r.get(0)?),
        session: r.get::<_, Option<i64>>(1)?.map(ModeChangeId),
        was: r.get::<_, Option<String>>(2)?.map(mode).transpose()?,
        mode: mode(r.get(3)?)?,
        who: r.get(4)?,
        how: r.get(5)?,
        at: r.get(6)?,
    })
}
