//! The crew: who does a Task, with what, on which model, and how many at once.
//!
//! - [`Crew`] is the role table. Roles are data: built-in docs in `roles/`, overridden or added to
//!   by a World's `crew/<role>.md`. A role's [`Grant`](theseus_host::Grant) is the exact set of
//!   host functions its runs may call; the engine declares only those and refuses the rest.
//! - [`sail`] runs a Task's attempts: a crew run of the Task's role on the first model of its
//!   chain, and on a provider failure a retry on the next model, as a new run that continues the
//!   failed one's transcript on a new branch.
//! - [`dispatch`] is the swarm: proposed Tasks whose dependencies are done go to crew runs, at
//!   most `max` at once, under an autonomy level that says when to ask the sovereign first.
//! - [`settle`] rolls a Task's status up from its own report and its children's.
//!
//! Every decision is in the ledger: the Task's orders (`role`, `after`), each dispatch decision
//! with its reason, each attempt's chain and the run it retries. `spec/Dispatch.tla` states the
//! protocol; event names are its action names.

mod dispatch;
mod model;
mod role;
mod sail;

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use theseus_host::Event;
use theseus_host::ledger::{
    Autonomy, DispatchDecision, ExecutionId, PetitionId, PlankSet, RunId, TaskId, TaskStatus,
};
use theseus_loop::{Exit, LoopEvent};

pub use dispatch::{DispatchOptions, Tally, dispatch};
pub use model::{Resolved, canonical_spec, resolve};
pub use role::{Crew, DEFAULT_ROLE, Role, Rule, UNIVERSAL};
pub use sail::{Order, rollup, sail, settle, start};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure(pub String);

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Failure {}

pub(crate) fn fail(e: impl fmt::Display) -> Failure {
    Failure(e.to_string())
}

/// What a crew run or the dispatcher reports as it goes.
pub enum Signal<'a> {
    Loop {
        run: RunId,
        event: &'a LoopEvent,
    },
    /// `run: None` for an execution outside a run (a dispatcher gate).
    Host {
        run: Option<RunId>,
        event: &'a Event,
    },
    Crew(&'a CrewEvent),
}

/// Called from every crew thread; it must be cheap and must not block for long.
pub type Observer = Arc<dyn Fn(Signal<'_>) + Send + Sync>;

/// Where crew runs read and write, and who hears about them.
#[derive(Clone)]
pub struct Setup {
    pub db: PathBuf,
    /// Model catalog TOML; `None`: `~/.config/theseus/models.toml`.
    pub catalog: Option<PathBuf>,
    /// Model requests a run may make; `None`: the role's own budget.
    pub max_turns: Option<u32>,
    /// Planks the caller stamps on every run and execution (the binary's sha).
    pub planks: PlankSet,
    pub observer: Observer,
}

impl Setup {
    pub(crate) fn emit(&self, event: CrewEvent) {
        (self.observer)(Signal::Crew(&event));
    }
}

/// Crew and dispatcher events. Each name is an action of `spec/Dispatch.tla`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event")]
pub enum CrewEvent {
    /// The dispatcher decided about a Task: dispatched, asked the sovereign, held or declined.
    /// `gate`: the execution that asks or proposes a Voyage; `petition`: what it asks, once open.
    TaskDecided {
        task: TaskId,
        title: String,
        role: String,
        rule: String,
        autonomy: Autonomy,
        decision: DispatchDecision,
        reason: String,
        gate: Option<ExecutionId>,
        petition: Option<PetitionId>,
    },
    /// A crew took up a Task. `crews`: how many are at sea now, this one included.
    CrewStart {
        task: TaskId,
        role: String,
        crews: usize,
    },
    /// An attempt at a Task began. `retry_of`: the run whose provider failed.
    RunStart {
        task: TaskId,
        run: RunId,
        role: String,
        model: String,
        retry_of: Option<RunId>,
    },
    /// A crew is done with a Task for now: its last run ended, or waits on the sovereign.
    /// `crews`: how many are still at sea.
    CrewEnd {
        task: TaskId,
        role: String,
        exit: Exit,
        crews: usize,
    },
    /// A Task's status changed: its own report, or its children's, rolled up.
    TaskSettled { task: TaskId, status: TaskStatus },
}
