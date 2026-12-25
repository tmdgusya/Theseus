//! The sovereign stops a Task (`Stop` in `spec/Dispatch.tla` and `spec/Conversation.tla`). It is
//! written down before anything acts on it, so nothing takes the Task up again wherever a process
//! dies. Its crew, in whatever process, looks for the stop while it works, comes back and settles
//! the Task. A Task no crew is on is ended here. What the Task was split into goes with it.
//!
//! And the opposite: the work a process that died left, for whoever opens the ledger next to go on
//! with ([`interrupted`]).

use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use theseus_ai::CancellationToken;
use theseus_host::ledger::{
    Autonomy, Hold, Ledger, Origin, RunStatus, Status, Task, TaskId, TaskStatus, held,
};

use crate::dispatch::{cannot_begin, decline_parts, not_begun};
use crate::fleet::Aboard;
use crate::sail::{open_world, retry_due, sail_aboard, unreachable};
use crate::{CrewEvent, Failure, Setup, fail, settle};

/// What one [`stop`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Stopped {
    /// Tasks whose crews, in whatever process, are on their way back.
    pub returning: Vec<TaskId>,
    /// Tasks with work left that no crew was on: over now.
    pub ended: Vec<TaskId>,
    /// Parts of the Task that were not sent out yet, and will not be.
    pub declined: Vec<TaskId>,
}

/// A crew works on `t`, or would take it up again.
fn work_left(ledger: &Ledger, t: &Task) -> Result<bool, Failure> {
    if t.status != TaskStatus::Active {
        return Ok(false);
    }
    Ok(match ledger.runs_of(t.id).map_err(fail)?.last() {
        None => true,
        Some(run) => run.status == RunStatus::Running || retry_due(ledger, run)?,
    })
}

/// `task` and what it was split into, as far as there is work left on it.
fn under_way(ledger: &Ledger, task: &Task) -> Result<Vec<TaskId>, Failure> {
    let (mut under, mut parts) = (Vec::new(), vec![task.clone()]);
    while let Some(t) = parts.pop() {
        parts.extend(ledger.children(t.id).map_err(fail)?);
        if work_left(ledger, &t)? {
            under.push(t.id);
        }
    }
    Ok(under)
}

/// Something `task` was split into is not finished.
fn has_parts_left(ledger: &Ledger, task: TaskId) -> Result<bool, Failure> {
    let parts = ledger.children(task).map_err(fail)?;
    Ok((parts.iter()).any(|t| matches!(t.status, TaskStatus::Proposed | TaskStatus::Active)))
}

/// Why `t` cannot be stopped, in words for the one who asked.
fn refusal(ledger: &Ledger, t: &Task) -> Result<Option<String>, Failure> {
    if ledger.is_conversation(t.id).map_err(fail)? {
        return Ok(Some(
            "that is a conversation, not work; /stop alone stops an answer".into(),
        ));
    }
    let last = ledger.runs_of(t.id).map_err(fail)?.pop();
    if last.is_some_and(|r| r.origin != Origin::Waking) {
        return Ok(Some("that is Theseus dreaming; /dream off stops it".into()));
    }
    let already = ledger.is_stopped(t.id).map_err(fail)?;
    Ok(match t.status {
        TaskStatus::Proposed => Some(format!(
            "“{}” has not started, so there is nothing to stop",
            t.title
        )),
        TaskStatus::Replaced => Some(format!(
            "“{}” never started: a newer card took its place",
            t.title
        )),
        TaskStatus::Active => None,
        _ if already => Some(format!("“{}” is stopped already", t.title)),
        ended => Some(format!("“{}” has ended already: {ended}", t.title)),
    })
}

/// Stops `task` and everything it was split into. `Err`: nothing was stopped, and why.
pub async fn stop(
    setup: &Setup,
    world: &Path,
    autonomy: Autonomy,
    task: TaskId,
) -> Result<Stopped, Failure> {
    let ledger = Ledger::open(&setup.db).map_err(fail)?;
    let asked = ledger
        .task(task)
        .map_err(|_| Failure(format!("there is no {task}")))?;
    if let Some(why) = refusal(&ledger, &asked)? {
        return Err(Failure(why));
    }
    let mut left = under_way(&ledger, &asked)?;
    if left.is_empty() && !has_parts_left(&ledger, task)? {
        // The process died before it could say so.
        return Err(Failure(format!("“{}” has ended already", asked.title)));
    }
    if !left.contains(&task) {
        left.push(task);
    }
    let mut out = Stopped::default();
    // Looked for again: a dispatcher that looked before the stop was written may have sent out one
    // more part.
    while !left.is_empty() {
        for id in std::mem::take(&mut left) {
            match ledger.stop_task(id) {
                Ok(true) => setup.emit(CrewEvent::Stop { task: id }),
                Ok(false) => {}
                // Its crew came back with an end of its own a moment ago; that stands.
                Err(_) if ledger.task(id).map_err(fail)?.status != TaskStatus::Active => {
                    if id == task {
                        return Err(Failure(format!(
                            "“{}” has just ended on its own",
                            asked.title
                        )));
                    }
                }
                Err(e) => return Err(fail(e)),
            }
        }
        for id in under_way(&ledger, &ledger.task(task).map_err(fail)?)? {
            if !ledger.is_stopped(id).map_err(fail)? {
                left.push(id);
            }
        }
    }
    for id in under_way(&ledger, &asked)? {
        match setup.fleet.board_now(&setup.db, id, &setup.cancel)? {
            Some(aboard) => {
                end(setup, &ledger, &aboard).await?;
                out.ended.push(id);
            }
            None => out.returning.push(id),
        }
    }
    // Without its World nothing of it can be sent out either.
    if !ledger.children(task).map_err(fail)?.is_empty() && open_world(world).is_ok() {
        out.declined = decline_parts(setup, world, autonomy, task)?;
    }
    settle(setup, &ledger, task)?;
    Ok(out)
}

/// Ends what is left open of a stopped Task, and settles it.
async fn end(setup: &Setup, ledger: &Ledger, aboard: &Aboard) -> Result<(), Failure> {
    sail_aboard(setup, aboard, None).await?;
    settle(setup, ledger, aboard.task)
}

/// Waits until the crew of a stopped `task` is back, and sees it to its end if that crew's process
/// died on the way.
pub async fn put_ashore(setup: &Setup, task: TaskId) -> Result<(), Failure> {
    let hold = Hold::wait(&setup.db, &task).map_err(fail)?;
    let aboard = setup.fleet.holding(task, &setup.cancel, hold);
    end(setup, &Ledger::open(&setup.db).map_err(fail)?, &aboard).await
}

/// Sees to its end what a process which died left undone and that takes no crew: a stopped Task
/// still open, and one that had ended but whose status, or its parent's, does not say so yet.
pub async fn clear_up(setup: &Setup) -> Result<(), Failure> {
    let ledger = Ledger::open(&setup.db).map_err(fail)?;
    for t in ledger.tasks(TaskStatus::Active).map_err(fail)? {
        if ledger.is_stopped(t.id).map_err(fail)?
            && let Some(aboard) = setup.fleet.board_now(&setup.db, t.id, &setup.cancel)?
        {
            end(setup, &ledger, &aboard).await?;
        }
        settle(setup, &ledger, t.id)?;
    }
    Ok(())
}

/// How often a crew at sea looks whether its Task was stopped.
const LOOK: Duration = Duration::from_millis(200);

/// Looks out for the stop of a Task while its crew works, and cancels `token` when it comes.
/// Dropping it ends the watch.
pub(crate) struct Lookout(#[allow(dead_code)] Sender<()>);

impl Lookout {
    pub fn over(setup: &Setup, task: TaskId, token: CancellationToken) -> Result<Lookout, Failure> {
        let ledger = Ledger::open(&setup.db).map_err(fail)?;
        let (alive, back) = channel();
        thread::spawn(move || {
            while back.recv_timeout(LOOK) == Err(RecvTimeoutError::Timeout) {
                // a look that failed is made up for by the next
                if ledger.is_stopped(task).unwrap_or(false) {
                    token.cancel();
                    return;
                }
            }
        });
        Ok(Lookout(alive))
    }
}

/// A Task a process left in the middle of its work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interrupted {
    pub task: TaskId,
    /// It waits for the sovereign's answer and for nothing else.
    pub asks: bool,
    /// Why it cannot go on now: no model left to it can be called.
    pub cannot: Option<String>,
}

/// Work under way that nobody is at, oldest first: a process that died, or was closed, left a run
/// open, a model to try, or a Task dispatched that no crew began. [`crate::sail`] goes on with each
/// from where its ledger record stands. Not what was stopped, and not conversations or the dreams,
/// which have their own keepers. Looking changes nothing.
pub fn interrupted(setup: &Setup, ledger: &Ledger) -> Result<Vec<Interrupted>, Failure> {
    let mut out = Vec::new();
    for t in ledger.tasks(TaskStatus::Active).map_err(fail)? {
        if ledger.is_conversation(t.id).map_err(fail)?
            || ledger.is_stopped(t.id).map_err(fail)?
            || held(&setup.db, &t.id).is_some()
        {
            continue;
        }
        let mut asks = false;
        let cannot = match ledger.runs_of(t.id).map_err(fail)?.last() {
            None if not_begun(ledger, t.id)? => cannot_begin(setup, ledger, &t)?,
            Some(last)
                if last.origin == Origin::Waking
                    && (last.status == RunStatus::Running || retry_due(ledger, last)?) =>
            {
                for id in ledger.unfinished_calls(last.id).map_err(fail)? {
                    asks |= ledger.execution(id).map_err(fail)?.status == Status::Parked;
                }
                unreachable(setup, ledger, last)?
            }
            _ => continue,
        };
        out.push(Interrupted {
            task: t.id,
            asks,
            cannot,
        });
    }
    Ok(out)
}
