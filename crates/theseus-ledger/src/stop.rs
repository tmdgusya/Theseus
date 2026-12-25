//! Stops: the sovereign's word that a Task is not to be worked on any more (`Stop` in
//! `spec/Dispatch.tla` and `spec/Conversation.tla`). That no run starts after it is the schema's
//! rule. And their word that nothing goes on until they say so (`StopAll` there), which ends what
//! would have sent more work out: their word to send what is ready, their picks and yolo.

use rusqlite::{OptionalExtension, params};

use crate::{Dispatch, ExecutionId, Ledger, Result, RunId, TaskId};

impl Ledger {
    /// Records that the sovereign stopped `task`. `false`: it was stopped already. Refused for a
    /// Task that is not being worked on, for a conversation, and for the Task dreams run under.
    pub fn stop_task(&self, task: TaskId) -> Result<bool> {
        let tx = self.write()?;
        if self.is_stopped(task)? {
            return Ok(false);
        }
        tx.execute("INSERT INTO stops (task_id) VALUES (?1)", params![task.0])?;
        tx.commit()?;
        Ok(true)
    }

    /// Records that the sovereign stopped everything, and stops `under_way` in the same commit, so
    /// that no crash leaves half of it. Returns those that were not stopped before.
    pub fn stop_all(&self, under_way: &[TaskId]) -> Result<Vec<TaskId>> {
        let tx = self.write()?;
        tx.execute(
            "INSERT INTO all_stops (mode_change) SELECT coalesce(max(id), 0) FROM mode_changes",
            [],
        )?;
        let mut stopped = Vec::new();
        for task in under_way {
            // it came to its end while the list was made
            let over = "SELECT status <> 'active' FROM tasks WHERE id = ?1";
            if self.is_stopped(*task)? || tx.query_row(over, [task.0], |r| r.get(0))? {
                continue;
            }
            tx.execute("INSERT INTO stops (task_id) VALUES (?1)", [task.0])?;
            stopped.push(*task);
        }
        tx.commit()?;
        Ok(stopped)
    }

    /// The number of the last time the sovereign stopped everything; 0: never.
    pub fn last_all_stop(&self) -> Result<i64> {
        let sql = "SELECT id FROM last_all_stop";
        Ok(self.conn.query_row(sql, [], |r| r.get(0))?)
    }

    /// `decided` under a word of the sovereign that still holds: whoever goes on with that Task, or
    /// hears the answer about it, sends what else is ready (`Dispatch.tla` `Crash`).
    pub fn word_holds(&self, decided: &Dispatch) -> Result<bool> {
        Ok(decided.word.is_some() && decided.word == Some(self.last_all_stop()?))
    }

    pub fn is_stopped(&self, task: TaskId) -> Result<bool> {
        Ok(self.stopped_at(task)?.is_some())
    }

    pub fn stopped_at(&self, task: TaskId) -> Result<Option<String>> {
        let sql = "SELECT at FROM stops WHERE task_id = ?1";
        let at = self.conn.query_row(sql, [task.0], |r| r.get(0));
        Ok(at.optional()?)
    }

    /// The executions of `run`, in their order.
    pub fn calls_of(&self, run: RunId) -> Result<Vec<ExecutionId>> {
        let sql = "SELECT execution_id FROM run_calls WHERE run_id = ?1 ORDER BY execution_id";
        let mut stmt = self.conn.prepare(sql)?;
        let ids = stmt.query_map([run.0], |r| r.get(0).map(ExecutionId))?;
        Ok(ids.collect::<rusqlite::Result<_>>()?)
    }

    /// The executions of `run` that have not ended: cut off, or waiting for the sovereign.
    pub fn unfinished_calls(&self, run: RunId) -> Result<Vec<ExecutionId>> {
        let mut stmt = self.conn.prepare(
            "SELECT e.id FROM run_calls c JOIN executions e ON e.id = c.execution_id
             WHERE c.run_id = ?1 AND e.status IN ('running', 'parked') ORDER BY e.id",
        )?;
        let ids = stmt
            .query_map([run.0], |r| r.get(0).map(ExecutionId))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }
}
