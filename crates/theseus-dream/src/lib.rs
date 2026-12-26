//! Dreaming (world/architecture/dreaming.md): when Theseus sleeps, what it does asleep, and the
//! morning report every sleep ends with.
//!
//! - [`spec`] is `spec/Dreaming.tla` transcribed: the same variables, actions and properties.
//! - [`Clock`] puts the spec on a real clock; [`should_sleep`] is the pure decision.
//! - [`DreamKeeper`] ticks it with tokio, runs the dream as a Run of origin `dream` under the
//!   standing Task "Tend Theseus", and yields the moment the user or a Crew comes aboard.
//! - A dream's phases are [`Step`]s: [`Replay`], [`Abstract`], Rehearse (pluggable; nothing by
//!   default), [`Anticipate`]. The report is the night's own and always runs.
//! - What a dream reads of the ledger goes through [`LedgerView`], pinned to waking executions;
//!   what it leaves goes to the ledger (journal, proposals, logbook) and to the `dream_*` tables
//!   of [`Store`].

mod anticipate;
mod budget;
mod clock;
mod config;
mod habits;
mod keeper;
mod night;
mod replay;
pub mod spec;
mod step;
mod store;
mod view;

pub use anticipate::{Anticipate, NoRehearsal};
pub use budget::Allowance;
pub use clock::{Clock, NotNow, Refused, next_alarm, should_sleep};
pub use config::DreamConfig;
pub use habits::{Abstract, Shape};
pub use keeper::{Applier, DreamKeeper, KeeperHandle, MarkApplied, Order, Rearm, Stepped, clock};
pub use replay::Replay;
pub use step::{Asked, Cx, Done, DreamInfo, Mind, Proposed, Step, StepEnd, StepFuture};
pub use store::{Cut, CutReason, DreamRecord, Outcome, PhaseRecord, Sailor, Store, Yield, stamp};
pub use theseus_ledger::TEND;
pub use view::{Declined, FailedCall, LedgerView, Waking};

use spec::Phase;
use theseus_lang::{Lang, Phrase};

#[derive(Debug, thiserror::Error)]
pub enum DreamError {
    #[error(transparent)]
    Ledger(#[from] theseus_ledger::Error),
    #[error("dream store: {0}")]
    Store(#[from] rusqlite::Error),
    #[error("canon: {0}")]
    Canon(#[from] theseus_canon::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("bad JSON in a dream record: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Parse(String),
    #[error("dreaming config: {0}")]
    Config(String),
    /// A dream was handed something that is not a waking execution; dreams never become knowledge.
    #[error("{0} is not a waking execution; a dream never digests a dream")]
    NotWaking(String),
    #[error("a log entry must cite records that exist: {0}")]
    Uncited(String),
    #[error("{0} has no Vision to serve; the standing Task needs one")]
    NoVision(String),
    #[error("no step fills the {0} phase")]
    NoStep(Phase),
    #[error("{0}")]
    Call(String),
    /// What the user asked for cannot be, in every language.
    #[error("{}", .0.en())]
    Told(Phrase),
    #[error(transparent)]
    Refused(#[from] Refused),
}

impl DreamError {
    /// The same for whoever reads it on the bridge.
    pub fn said(&self, lang: Lang) -> String {
        match self {
            DreamError::Ledger(e) => e.said(lang),
            DreamError::Canon(e) => e.said(lang),
            DreamError::Told(why) => why.is(lang).to_owned(),
            e => e.to_string(),
        }
    }
}
