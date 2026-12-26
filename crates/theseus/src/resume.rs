//! What a process that is gone left in the middle, for `theseus resume`, `/resume` and the bridge
//! when it opens: found without touching it, and never what somebody works on now, in this process
//! or another, nor what the sovereign stopped.

use theseus_crew::{Setup, interrupted, talk};
use theseus_host::ledger::{ExecutionId, Ledger, Origin, TaskId, held, kept};
use theseus_lang::Phrase;

use crate::proposals::is_own;
use crate::words::Wrong;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// Tasks to go on with.
    pub tasks: Vec<TaskId>,
    /// Tasks no model can go on with now, and why.
    pub stuck: Vec<(TaskId, Phrase)>,
    /// Tasks that wait for the sovereign's answer and for nothing else.
    pub waiting: Vec<TaskId>,
    /// Scripts that belong to no run.
    pub scripts: Vec<ExecutionId>,
    /// Conversations with a message that has no answer yet.
    pub talks: Vec<TaskId>,
}

impl Left {
    pub fn read(setup: &Setup, ledger: &Ledger) -> Result<Left, Wrong> {
        let db = &setup.db;
        let mut left = Left::default();
        for work in interrupted(setup, ledger)? {
            match work.cannot {
                _ if work.asks => left.waiting.push(work.task),
                Some(why) => left.stuck.push((work.task, why)),
                None => left.tasks.push(work.task),
            }
        }
        for id in ledger.resumable()? {
            let script = ledger.execution(id)?;
            if is_own(&script) {
                continue;
            }
            // what is dreamt is its keeper's to end
            let dreamt = script.origin == Origin::Dream && kept(db);
            // the crew that goes on with the Task its dispatcher sent out runs that one to its end
            let gate = ledger.dispatch_by_gate(id)?;
            if gate.is_some_and(|d| left.tasks.contains(&d.task)) {
                continue;
            }
            if ledger.run_of(id)?.is_none() && !dreamt && held(db, &id).is_none() {
                left.scripts.push(id);
            }
        }
        left.talks = talk::unfinished(ledger)?;
        Ok(left)
    }
}
