//! Stops: the sovereign's word that a Task is not to be worked on any more (`Stop` in
//! `spec/Dispatch.tla` and `spec/Conversation.tla`). That no run starts after it is the schema's
//! rule.

use rusqlite::{OptionalExtension, params};

use crate::{ExecutionId, Ledger, Result, RunId, TaskId};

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
