//! The sovereign stops a Task (`spec/Dispatch.tla` `TaskStopped`). It is written down first, so
//! nothing takes the Task up again wherever a process dies; then its crew, if one is at sea here,
//! is aborted, and it settles the Task when it is back. A Task no crew is on is ended here. What
//! the Task was split into goes with it.

use std::path::Path;

use theseus_host::ledger::{Autonomy, Ledger, Origin, RunStatus, Task, TaskId, TaskStatus};

use crate::dispatch::decline_parts;
use crate::sail::{open_world, retry_due, sail_aboard};
use crate::{CrewEvent, Failure, Setup, fail, settle};

/// What one [`stop`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Stopped {
    /// Crews of this process that were aborted and are on their way back.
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
    let already = ledger.stopped(t.id).map_err(fail)?.is_some();
    Ok(match t.status {
        TaskStatus::Proposed => Some(format!(
            "“{}” has not started, so there is nothing to stop",
            t.title
        )),
        TaskStatus::Active => None,
        _ if already => Some(format!("“{}” is stopped already", t.title)),
        ended => Some(format!("“{}” has ended already: {ended}", t.title)),
    })
}

/// Stops `task` and everything it was split into. `Err`: nothing was stopped, and why; it is
/// refused when another process works on any of it.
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
    let under = under_way(&ledger, &asked)?;
    // Taken before anything is written, so that a refusal changes nothing.
    let mut idle = Vec::new();
    let mut out = Stopped::default();
    for id in &under {
        if setup.fleet.aboard().contains(id) {
            out.returning.push(*id);
        } else {
            let aboard = setup.fleet.board(&setup.db, *id, &setup.cancel);
            let title = ledger.task(*id).map_err(fail)?.title;
            idle.push(aboard.map_err(|Failure(why)| {
                let why = why.replacen(&id.to_string(), &format!("“{title}”"), 1);
                Failure(format!("{why}. Stop it there"))
            })?);
        }
    }
    let mut stopped = vec![task];
    stopped.extend(under.iter().copied().filter(|t| *t != task));
    for id in stopped {
        match ledger.stop_task(id) {
            Ok(true) => setup.emit(CrewEvent::TaskStopped { task: id }),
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
    // A dispatcher that looked before the stop was written may have sent out one more part.
    for id in under_way(&ledger, &ledger.task(task).map_err(fail)?)? {
        if under.contains(&id) {
            continue;
        }
        if ledger.stop_task(id).is_ok_and(|new| new) {
            setup.emit(CrewEvent::TaskStopped { task: id });
        }
        match setup.fleet.board(&setup.db, id, &setup.cancel) {
            Ok(aboard) => idle.push(aboard),
            // the crew that has it comes back to a Task that is over
            Err(_) => out.returning.push(id),
        }
    }
    out.returning.retain(|id| setup.fleet.abort(*id));
    for aboard in idle {
        sail_aboard(setup, &aboard, None).await?;
        settle(setup, &ledger, aboard.task)?;
        out.ended.push(aboard.task);
    }
    // Without its World nothing of it can be sent out either.
    if !ledger.children(task).map_err(fail)?.is_empty() && open_world(world).is_ok() {
        out.declined = decline_parts(setup, world, autonomy, task)?;
    }
    settle(setup, &ledger, task)?;
    Ok(out)
}
