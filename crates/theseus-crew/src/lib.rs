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
//! - [`talk`] is the conversation: replies to the sovereign, and the Tasks offered in them, which
//!   sail only once the sovereign starts them (`spec/Conversation.tla`).
//! - [`Fleet`] knows which crews of this process are on which Task, and [`stop`] is the
//!   sovereign stopping one: it is written down, then the crew is aborted, and nothing takes the
//!   Task up again.
//! - [`settle`] rolls a Task's status up from its own report and its children's, and says when
//!   the last Task of a Voyage finished.
//! - Every crew run carries the rigging in force for its role ([`theseus_night::rigging`]): its
//!   plank-set entries stamped, its procedures declared ahead of every script, its prompt plank
//!   in place of the role's own. A [`Harbor`] in the [`Setup`] lets crews sail, or not.
//!
//! Every decision is in the ledger: the Task's orders (`role`, `after`), each dispatch decision
//! with its reason, each attempt's chain and the run it retries. `spec/Dispatch.tla` states the
//! protocol; event names are its action names.

mod dispatch;
mod fleet;
mod model;
mod pictures;
mod role;
mod sail;
mod stop;
pub mod talk;

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use theseus_host::Event;
use theseus_host::ledger::{
    Autonomy, DispatchDecision, ExecutionId, PetitionId, PlankSet, RunId, TaskId, TaskStatus,
};
use theseus_loop::{Exit, LoopEvent};

pub use dispatch::{DispatchOptions, Level, Tally, dispatch, dispatch_ours, fixed};
pub use fleet::{Fleet, NoSeat, Seat};
pub use model::{Resolved, canonical_spec, catalog_path, remedy, resolve};
pub use role::{Crew, DEFAULT_ROLE, Role, Rule, UNIVERSAL, VOICE};
pub use sail::{
    Order, begin, can_start, connected, left_at_sea, model_alias, rollup, sail, settle, start,
    unreported,
};
pub use stop::{Stopped, stop};
pub use theseus_ai::CancellationToken;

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

/// Who must let a crew leave port, and hears when it is back: the dream keeper's scheduler
/// (Dreaming.tla `CrewStart` and `CrewEnd`), which keeps planks from changing under a crew at
/// sea and may ask the crew to wait while Theseus sleeps first.
pub trait Harbor: Send + Sync {
    /// A crew is about to sail. `Err(why)`: it stays in port.
    fn depart(&self) -> Result<(), String>;
    /// A crew that departed is back: its run ended, or waits on the sovereign.
    fn returned(&self);
    /// Every Task of this Voyage is finished (`dreaming.md` §2: enough experience on its own).
    fn voyage_closed(&self, voyage: &str);
    /// It would keep a crew in port now.
    fn shut(&self) -> bool {
        false
    }
    /// Work the sovereign started does not go back because the harbor is shut: it waits in the
    /// [`Place`] it is given here, and the harbor sees that it opens. `None`: nothing waits in
    /// this harbor, and a refusal stands.
    fn queue(&self, _work: &[TaskId]) -> Option<Place> {
        None
    }
    /// The Tasks that wait in this harbor for it to open.
    fn waiting(&self) -> Vec<TaskId> {
        Vec::new()
    }
    /// An answer is given in the conversation although no crew may leave. Nothing it was built
    /// with is replaced before the [`Place`] is given up.
    fn talks(&self) -> Option<Place> {
        None
    }
}

/// A place in the queue of a [`Harbor`], given up when dropped.
pub type Place = Box<dyn Send>;

/// How often waiting work looks whether the harbor is open.
const LOOK: Duration = Duration::from_millis(100);

/// Waits with `work` until the harbor of `setup` lets crews out. `false`: `still` said that it is
/// not wanted any more, or nothing can wait there.
pub async fn port_opens(setup: &Setup, work: &[TaskId], still: impl Fn() -> bool) -> bool {
    let Some(harbor) = &setup.harbor else {
        return true;
    };
    let mut place = None;
    while harbor.shut() {
        if place.is_none() {
            place = harbor.queue(work);
        }
        if place.is_none() || !still() {
            return false;
        }
        tokio::time::sleep(LOOK).await;
    }
    true
}

/// A crew at sea: its harbor hears when it is back, however the sailing ends.
pub(crate) struct Berth(Option<Arc<dyn Harbor>>);

impl Drop for Berth {
    fn drop(&mut self) {
        if let Some(harbor) = &self.0 {
            harbor.returned();
        }
    }
}

/// Says how the ship is set when an answer begins.
pub type Standing = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

/// Why a model cannot be called now, and what helps, in the words of whoever asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreachable {
    pub why: String,
    /// No model goes by the name. `false`: there is one, and its provider has no credential.
    pub unknown: bool,
}

/// Says whether the model behind an alias or `provider/id` can be called right now. It answers
/// from what is on this machine, without a request.
pub type Reach = Arc<dyn Fn(&str) -> Result<(), Unreachable> + Send + Sync>;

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
    /// The keeper of the ship in this process, if one keeps it here.
    pub harbor: Option<Arc<dyn Harbor>>,
    /// How the ship is set, in lines for the brief of an answer: what only the bridge knows, such
    /// as whether Theseus dreams. `None`: nobody says.
    pub standing: Option<Standing>,
    /// Asked before anything is recorded for an answer, a started offer or a new Task. `None`: a
    /// model only has to be in the catalog, and a missing credential fails the run.
    pub reach: Option<Reach>,
    /// Cancelling it aborts every run driven with this setup.
    pub cancel: CancellationToken,
    /// The crews at sea in this process, shared by every clone of the setup.
    pub fleet: Fleet,
}

impl Setup {
    pub(crate) fn emit(&self, event: CrewEvent) {
        if let (CrewEvent::VoyageClosed { voyage }, Some(harbor)) = (&event, &self.harbor) {
            harbor.voyage_closed(voyage);
        }
        (self.observer)(Signal::Crew(&event));
    }

    /// Asks the harbor to let a crew sail.
    pub(crate) fn depart(&self) -> Result<Berth, Failure> {
        if let Some(harbor) = &self.harbor {
            harbor.depart().map_err(Failure)?;
        }
        Ok(Berth(self.harbor.clone()))
    }

    /// [`Setup::depart`] for work that must not be sent back: it waits until the harbor opens or
    /// `aboard` is stopped, and then goes where a stopped crew goes.
    pub(crate) async fn berth(&self, aboard: &fleet::Aboard) -> Result<Berth, Failure> {
        loop {
            let why = match self.depart() {
                Ok(berth) => return Ok(berth),
                Err(why) => why,
            };
            let still = || !aboard.cancel.is_cancelled();
            if !port_opens(self, &[aboard.task], still).await {
                return if still() { Err(why) } else { Ok(Berth(None)) };
            }
        }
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
    /// The sovereign stopped a Task: it is in the ledger, and its crew, if one is at sea, is
    /// about to be aborted.
    TaskStopped { task: TaskId },
    /// A Task's status changed: its own report, or its children's, rolled up.
    TaskSettled { task: TaskId, status: TaskStatus },
    /// That Task was the last of its Voyage to finish: every Task sailing in it is finished.
    VoyageClosed { voyage: String },
}
