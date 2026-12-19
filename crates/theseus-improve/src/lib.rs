//! Self-improvement: Theseus replaces its own planks, layer by layer.
//!
//! - Rigging (prompts, host API descriptions, procedures) applies on its own once its gates pass.
//! - Hull (engine code) waits for the sovereign in sovereign mode, and applies on its own in auto
//!   mode, which only the sovereign turns on.
//! - Keel (Charter, specs, exam set, journal semantics, this crate) applies only with the
//!   sovereign's approval.
//!
//! [`Store`] keeps improvements in the ledger file as an append-only event log; its methods are
//! the actions of `spec/SelfImprove.tla`, each refused unless [`model::check`] enables it.
//! [`Shipyard`] adds the effects: exam runs, test and TLC commands, git, petitions, the watch over
//! real runs, and rollback. [`lineage`] walks a plank version back to the improvement, its gates,
//! its practice and the real executions that motivated it (`spec/Fantasy.tla`).

#[macro_use]
pub mod model;
mod exam;
mod gate;
mod lineage;
mod petition;
mod repo;
mod shipyard;
mod store;

use std::fmt;

pub use exam::{
    Answer, ExamItem, ExamPlanks, ExamScore, ExamSet, ExamVerdict, Examinee, Leak, Scan,
    ScriptExaminee, procedures,
};
pub use gate::{AuditorVerdict, CheckRun, Command, GateKind, GateReport, GateRun};
pub use lineage::{Lineage, lineage, planks_of};
pub use model::{
    Change, Event, EventBody, Gates, Health, HullMode, Improvement, ImprovementId, Layer, Metrics,
    ModelRef, Patch, Proposal, Purpose, Refusal, RejectReason, Rejection, RiggingKind,
    RiggingPlank, Roller, Stage, Step,
};
pub use repo::Repo;
pub use shipyard::{Advance, GateOutcome, Shipyard, Watch, WatchPolicy};
pub use store::{Plank, PlankRef, SovereignAct, Store};

#[derive(Debug)]
pub enum Error {
    /// `spec/SelfImprove.tla` does not enable the step now, or the plank moved under it.
    Refused(Refusal),
    /// Input that breaks a rule of the domain: a motive that is not real, an auditor of the
    /// author's provider, an exam item without a canary.
    Invalid(String),
    Ledger(theseus_ledger::Error),
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    /// git refused, or a patch does not apply.
    Git(String),
}

impl Error {
    pub fn refusal(&self) -> Option<&Refusal> {
        match self {
            Error::Refused(r) => Some(r),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Refused(r) => write!(f, "refused: {r}"),
            Error::Invalid(m) => write!(f, "invalid: {m}"),
            Error::Ledger(e) => write!(f, "{e}"),
            Error::Sqlite(e) => write!(f, "improve store: {e}"),
            Error::Io(e) => write!(f, "io: {e}"),
            Error::Git(m) => write!(f, "git: {m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<Refusal> for Error {
    fn from(r: Refusal) -> Self {
        Error::Refused(r)
    }
}

impl From<theseus_ledger::Error> for Error {
    fn from(e: theseus_ledger::Error) -> Self {
        Error::Ledger(e)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Sqlite(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Invalid(format!("bad JSON: {e}"))
    }
}

pub type Result<T> = std::result::Result<T, Error>;
