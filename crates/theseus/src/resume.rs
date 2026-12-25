//! What a process that is gone left in the middle, for `theseus resume` and `/resume`: found
//! without touching it, and never what somebody works on now, in this process or another.

use std::path::Path;

use theseus_crew::{left_at_sea, talk};
use theseus_host::ledger::{ExecutionId, Ledger, Origin, TaskId, held, kept};

use crate::proposals::is_goal;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// Tasks to go on with.
    pub tasks: Vec<TaskId>,
    /// Tasks that wait for the sovereign's answer and for nothing else.
    pub waiting: Vec<TaskId>,
    /// Scripts that belong to no run.
    pub scripts: Vec<ExecutionId>,
    /// Conversations with a message that has no answer yet.
    pub talks: Vec<TaskId>,
}

impl Left {
    pub fn read(db: &Path, ledger: &Ledger) -> Result<Left, String> {
        let e = |e: theseus_host::ledger::Error| e.to_string();
        let (waiting, tasks): (Vec<_>, Vec<_>) = left_at_sea(db, ledger)
            .map_err(|e| e.0)?
            .into_iter()
            .partition(|(_, waits)| *waits);
        let ids = |tasks: Vec<(TaskId, bool)>| tasks.into_iter().map(|(t, _)| t).collect();
        let mut scripts = Vec::new();
        for id in ledger.resumable().map_err(e)? {
            let script = ledger.execution(id).map_err(e)?;
            if is_goal(&script) {
                continue;
            }
            // what is dreamt is its keeper's to end
            let dreamt = script.origin == Origin::Dream && kept(db);
            // the crew that goes on with the Task its dispatcher sent out runs that one to its end
            let gate = ledger.dispatch_by_gate(id).map_err(e)?;
            if gate.is_some_and(|d| tasks.iter().any(|(t, _)| *t == d.task)) {
                continue;
            }
            if ledger.run_of(id).map_err(e)?.is_none() && !dreamt && held(db, &id).is_none() {
                scripts.push(id);
            }
        }
        Ok(Left {
            tasks: ids(tasks),
            waiting: ids(waiting),
            scripts,
            talks: talk::unfinished(ledger).map_err(|e| e.0)?,
        })
    }
}
