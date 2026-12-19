//! Fantasy tasks (world/architecture/fantasy-tasks.md, spec/Fantasy.tla): practice Theseus makes
//! for itself while it dreams.
//!
//! A dream must be anchored to reality, and must never pass itself off as reality:
//!
//! - every fantasy is anchored to a recorded call of a `waking` execution ([`Waking`],
//!   AnchorIsReal), never to a practice run (no fantasy of a fantasy);
//! - it is born with a mechanical oracle, and admitted only if the oracle passes the reference
//!   and fails the empty and the unchanged script (AdmittedDiscriminates);
//! - only an admitted fantasy is attempted (AttemptOnlyAdmitted), in a sealed engine whose only
//!   world is the fixture: every practice run is a `dream` execution and performs no effect;
//! - what an attempt shows is [`PracticeEvidence`], which is never a [`GateRun`] and never a motive;
//! - nothing is deleted, and what a fantasy poses never changes (LineageAppendOnly).
//!
//! The rules live in the ledger file as triggers ([`Store`]), and again in the types.

mod cex;
mod guard;
mod model;
mod perturb;
mod practice;
mod rehearse;
mod store;

use std::fmt;

pub use cex::{Scenario, Step, Violation};
pub use guard::{GateRun, Material, PracticeEvidence, Refusal, Waking};
pub use model::{
    AdmitCheck, Anchor, Birth, CheckName, CheckRun, FantasyId, FantasyRecord, Judgement, Kind,
    MechLevel, OracleKind, RetireReason, RunRole, Status, Verdict,
};
pub use perturb::{Fault, Fixture, Oracle, Perturbation, generator_hash, perturbations};
pub use practice::{Candidate, Practice, RealCase, Solver, Task};
pub use rehearse::{Availability, Conceived, Rehearse, availability, budget, room};
pub use store::Store;

/// The snapshot a dream pins when it falls asleep. Every fantasy it makes records it, and
/// regenerating one reads nothing newer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dream {
    pub id: String,
    /// The Canon commit from before sleep; oracles are pinned to it.
    pub canon_commit: Option<String>,
    /// The newest execution the dream may anchor to.
    pub ledger_seq_hi: i64,
}

#[derive(Debug)]
pub enum Error {
    Ledger(theseus_ledger::Error),
    Sqlite(rusqlite::Error),
    /// A guard said no. Nothing was written.
    Refused(Refusal),
    /// A record is not what this crate wrote, or a rule was broken mid-operation.
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Ledger(e) => write!(f, "fantasy: {e}"),
            Error::Sqlite(e) => write!(f, "fantasy: {e}"),
            Error::Refused(r) => write!(f, "fantasy: refused: {r}"),
            Error::Invalid(m) => write!(f, "fantasy: {m}"),
        }
    }
}

impl std::error::Error for Error {}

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

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Invalid(format!("bad JSON: {e}"))
    }
}

impl From<Refusal> for Error {
    fn from(r: Refusal) -> Self {
        Error::Refused(r)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
