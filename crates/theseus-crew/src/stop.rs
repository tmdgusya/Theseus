//! One crew on a Task, however many processes share the ledger; stopping it (`Stop` in
//! `spec/Dispatch.tla` and `spec/Conversation.tla`); and finding the work a process that died
//! left behind.
//!
//! A stop is a row in the ledger, written before anything acts on it. The crew at the Task looks
//! for it while it works, so it is heard in another process too, and a Task that was stopped is
//! never taken up again, also when the process dies before its crew is back.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use serde_json::json;
use theseus_ai::CancellationToken;
use theseus_host::ledger::{Ledger, Origin, RunId, RunStatus, TaskId, TaskStatus};
use theseus_host::script::ScriptError;
use theseus_host::{RunOutcome, STOPPED};
use theseus_loop::{Exit, LoopEvent, StopReason};

use crate::sail::{LedgerTranscript, own, retry_due, stop_of, unreachable};
use crate::{Failure, Setup, Signal, fail, settle};

/// How often a crew at sea looks whether its Task was stopped.
const LOOK: Duration = Duration::from_millis(200);

/// The right to work a Task: held by one crew at a time, in whatever process, and freed when that
/// process ends however it ends.
pub(crate) struct Manned(#[allow(dead_code)] File);

impl Manned {
    fn file(setup: &Setup, task: TaskId) -> Result<(PathBuf, File), Failure> {
        let mut name = setup.db.file_name().unwrap_or_default().to_owned();
        name.push(".crews");
        let dir = setup.db.with_file_name(name);
        let path = dir.join(task.0.to_string());
        let open = || {
            std::fs::create_dir_all(&dir)?;
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)
        };
        let file = open().map_err(|e| Failure(format!("{}: {e}", path.display())))?;
        Ok((path, file))
    }

    /// `None`: another crew is at `task`.
    pub fn attempt(setup: &Setup, task: TaskId) -> Result<Option<Manned>, Failure> {
        let (path, file) = Manned::file(setup, task)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Manned(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(Failure(format!("{}: {e}", path.display()))),
        }
    }

    pub fn take(setup: &Setup, task: TaskId) -> Result<Manned, Failure> {
        Manned::attempt(setup, task)?
            .ok_or_else(|| Failure(format!("another crew is at {task} already")))
    }

    /// Waits for the crew at `task` to come back.
    fn wait(setup: &Setup, task: TaskId) -> Result<Manned, Failure> {
        let (path, file) = Manned::file(setup, task)?;
        file.lock()
            .map_err(|e| Failure(format!("{}: {e}", path.display())))?;
        Ok(Manned(file))
    }
}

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

/// The sovereign stops `task`: written down at once. Its crew, in whatever process, cuts short
/// what it is doing and comes back; [`put_ashore`] waits for that. `Err`: it is not under way.
pub fn stop(setup: &Setup, task: TaskId) -> Result<(), Failure> {
    let ledger = Ledger::open(&setup.db).map_err(fail)?;
    let t = ledger.task(task).map_err(fail)?;
    let working = t.status == TaskStatus::Active
        && !ledger.is_conversation(task).map_err(fail)?
        && !tended(&ledger, task)?
        && own(&ledger, task)?.is_none();
    if !working {
        return Err(Failure(match t.status {
            TaskStatus::Proposed => format!("{task} has not started"),
            TaskStatus::Active => format!("nobody is working on {task} itself"),
            status => format!("{task} is not being worked on; it is {status}"),
        }));
    }
    ledger.stop_task(task).map_err(fail)
}

/// Once the crew of a stopped `task` is back, ends what is left open of it and settles it.
/// `true`: no crew had ended it, as when none was at it or its process died.
pub fn put_ashore(setup: &Setup, task: TaskId) -> Result<bool, Failure> {
    let manned = Manned::wait(setup, task)?;
    let ledger = Ledger::open(&setup.db).map_err(fail)?;
    end_stopped(setup, &ledger, task)?;
    let settled = ledger.task(task).map_err(fail)?.status != TaskStatus::Active;
    settle(setup, &ledger, task)?;
    drop(manned);
    Ok(!settled)
}

/// Every stopped Task that no crew is at and that a process which died did not see to its end.
pub fn put_stopped_ashore(setup: &Setup) -> Result<(), Failure> {
    let ledger = Ledger::open(&setup.db).map_err(fail)?;
    for t in ledger.tasks(TaskStatus::Active).map_err(fail)? {
        if ledger.is_stopped(t.id).map_err(fail)?
            && let Some(_manned) = Manned::attempt(setup, t.id)?
        {
            end_stopped(setup, &ledger, t.id)?;
            settle(setup, &ledger, t.id)?;
        }
    }
    Ok(())
}

/// How a stopped `task` ended: its open run, if any, ends here as aborted, together with the
/// scripts it left. The caller holds the Task's [`Manned`].
pub(crate) fn end_stopped(setup: &Setup, ledger: &Ledger, task: TaskId) -> Result<Exit, Failure> {
    let Some(last) = ledger.runs_of(task).map_err(fail)?.pop() else {
        return Ok(Exit::Ended(StopReason::Aborted));
    };
    if last.status != RunStatus::Running {
        return Ok(Exit::Ended(match stop_of(&last)? {
            // the retry that was due does not come
            StopReason::Error { .. } => StopReason::Aborted,
            stop => stop,
        }));
    }
    let outcome = RunOutcome::Failed {
        error: ScriptError::new(STOPPED, "the run was stopped before the script ended"),
        console: Vec::new(),
    };
    ledger
        .fail_unfinished(last.id, &json!(outcome))
        .map_err(fail)?;
    let mut transcript = LedgerTranscript {
        ledger,
        run: last.id,
    };
    let exit = Exit::Ended(theseus_loop::abort(&mut transcript).map_err(fail)?);
    (setup.observer)(Signal::Loop {
        run: last.id,
        event: &LoopEvent::AgentEnd { exit: exit.clone() },
    });
    Ok(exit)
}

/// Whether the night tends `task`: its runs are dreams, the dream keeper's to go on with.
fn tended(ledger: &Ledger, task: TaskId) -> Result<bool, Failure> {
    let runs = ledger.runs_of(task).map_err(fail)?;
    Ok(runs.last().is_some_and(|r| r.origin == Origin::Dream))
}

/// A Task a process left in the middle of its work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interrupted {
    pub task: TaskId,
    pub title: String,
    /// Why it cannot go on now: no model left to it can be called.
    pub cannot: Option<String>,
}

/// Whether a crew, in whatever process, is at `task` now.
pub fn is_manned(setup: &Setup, task: TaskId) -> Result<bool, Failure> {
    Ok(Manned::attempt(setup, task)?.is_none())
}

/// Work under way that no crew is at: a process that died, or was closed, left it. A Task whose
/// work had ended is settled here; the others can go on from where their ledger record stands
/// ([`crate::sail`]), oldest first. Left out are what waits on the sovereign's answer, and Tasks
/// never worked yet, which their own takers take up.
pub fn interrupted(setup: &Setup) -> Result<Vec<Interrupted>, Failure> {
    let ledger = Ledger::open(&setup.db).map_err(fail)?;
    let mut out = Vec::new();
    for t in ledger.tasks(TaskStatus::Active).map_err(fail)? {
        if ledger.is_conversation(t.id).map_err(fail)?
            || ledger.is_stopped(t.id).map_err(fail)?
            || tended(&ledger, t.id)?
        {
            continue;
        }
        let Some(last) = ledger.runs_of(t.id).map_err(fail)?.pop() else {
            continue;
        };
        let Some(_manned) = Manned::attempt(setup, t.id)? else {
            continue;
        };
        if last.status != RunStatus::Running && !retry_due(&ledger, &last)? {
            settle(setup, &ledger, t.id)?;
        } else if !asks(&ledger, last.id)? {
            out.push(Interrupted {
                task: t.id,
                title: t.title,
                cannot: unreachable(setup, &ledger, &last)?,
            });
        }
    }
    Ok(out)
}

/// Whether `run` waits on a petition.
fn asks(ledger: &Ledger, run: RunId) -> Result<bool, Failure> {
    for p in ledger.open_petitions().map_err(fail)? {
        if ledger.run_of(p.execution).map_err(fail)? == Some(run) {
            return Ok(true);
        }
    }
    Ok(false)
}
