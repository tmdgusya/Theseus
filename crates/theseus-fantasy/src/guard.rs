//! The guards that keep a dream from posing as reality (fantasy-tasks.md §1).
//!
//! Each kind of evidence is its own type, made only by a check against the origin the engine
//! stamped: [`Waking`] for anchors, motives and Replay; [`GateRun`] for gate evidence;
//! [`PracticeEvidence`] for what rehearsal showed. None converts into another.

use std::fmt;

use theseus_ledger::{ExecutionId, Ledger, Origin, Ref, Status};

use crate::model::{Anchor, FantasyId, Status as FantasyStatus, Verdict};

/// Why an operation was refused. A refusal is an answer, not a failure: nothing was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NoSuchExecution(ExecutionId),
    /// Only a `waking` execution is real experience.
    NotWaking {
        execution: ExecutionId,
        origin: Origin,
    },
    /// The execution is itself a practice run of a fantasy: generation depth is 1.
    FantasyOfFantasy {
        execution: ExecutionId,
        fantasy: FantasyId,
    },
    /// Only a finished execution has a journal that will not change.
    Unfinished {
        execution: ExecutionId,
        status: Status,
    },
    /// The anchor is newer than the snapshot the dream pinned when it fell asleep.
    NewerThanDream {
        execution: ExecutionId,
        ledger_seq_hi: i64,
    },
    /// The journal holds no performed effect whose result can be changed into a real fault.
    NothingToPerturb(ExecutionId),
    /// The journal holds no performed effect that really failed: it is no failure case.
    NothingFailed(ExecutionId),
    NoSuchFantasy(FantasyId),
    /// Only an admitted fantasy is attempted (AttemptOnlyAdmitted); only an admitted one retires.
    NotAdmitted {
        fantasy: FantasyId,
        status: FantasyStatus,
    },
    /// Gate evidence is exam set runs only (FantasyNeverGates).
    NotGate {
        execution: ExecutionId,
        origin: Origin,
    },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::NoSuchExecution(id) => write!(f, "{id} does not exist"),
            Refusal::NotWaking { execution, origin } => write!(
                f,
                "{execution} is a {origin} execution; only waking executions are real experience"
            ),
            Refusal::FantasyOfFantasy { execution, fantasy } => write!(
                f,
                "{execution} is a practice run of {fantasy}; a fantasy is never anchored to a fantasy"
            ),
            Refusal::Unfinished { execution, status } => write!(
                f,
                "{execution} is {status}; only a finished execution's journal is fixed"
            ),
            Refusal::NewerThanDream {
                execution,
                ledger_seq_hi,
            } => write!(
                f,
                "{execution} is newer than the dream's snapshot (exec/{ledger_seq_hi})"
            ),
            Refusal::NothingToPerturb(id) => write!(
                f,
                "{id} performed no effect whose result could be changed into a real fault"
            ),
            Refusal::NothingFailed(id) => {
                write!(f, "{id} performed no effect that really failed")
            }
            Refusal::NoSuchFantasy(id) => write!(f, "{id} does not exist"),
            Refusal::NotAdmitted { fantasy, status } => {
                write!(f, "{fantasy} is {status}, not admitted")
            }
            Refusal::NotGate { execution, origin } => write!(
                f,
                "{execution} is a {origin} execution; gate evidence is exam set runs only"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

fn origin(ledger: &Ledger, id: ExecutionId) -> Result<Origin, crate::Error> {
    ledger
        .origin_of(&Ref::Exec(id))?
        .ok_or(crate::Error::Refused(Refusal::NoSuchExecution(id)))
}

/// An execution the engine stamped `waking`: real experience. The only thing a fantasy may be
/// anchored to (AnchorIsReal), an improvement motivated by (MotivatedByReality), or Replay may
/// consolidate (DreamNeverConsolidated).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Waking(ExecutionId);

impl Waking {
    pub fn check(ledger: &Ledger, id: ExecutionId) -> Result<Waking, crate::Error> {
        match origin(ledger, id)? {
            Origin::Waking => Ok(Waking(id)),
            origin => Err(Refusal::NotWaking {
                execution: id,
                origin,
            }
            .into()),
        }
    }

    pub fn id(self) -> ExecutionId {
        self.0
    }
}

/// An exam set run: the only gate evidence there is. A dream execution never becomes one.
///
/// Practice evidence cannot stand in for it:
///
/// ```compile_fail,E0308
/// fn apply(_gate: &[theseus_fantasy::GateRun]) {}
/// fn try_it(practice: theseus_fantasy::PracticeEvidence) {
///     apply(&[practice]);
/// }
/// ```
///
/// ```compile_fail,E0277
/// fn try_it(practice: theseus_fantasy::PracticeEvidence) -> theseus_fantasy::GateRun {
///     practice.into()
/// }
/// ```
///
/// ```
/// fn apply(_gate: &[theseus_fantasy::GateRun]) {}
/// fn reflect(_practice: &[theseus_fantasy::PracticeEvidence]) {}
/// fn grounds(gate: theseus_fantasy::GateRun, practice: theseus_fantasy::PracticeEvidence) {
///     apply(&[gate]);
///     reflect(&[practice]);
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GateRun(ExecutionId);

impl GateRun {
    pub fn check(ledger: &Ledger, id: ExecutionId) -> Result<GateRun, crate::Error> {
        match origin(ledger, id)? {
            Origin::Gate => Ok(GateRun(id)),
            origin => Err(Refusal::NotGate {
                execution: id,
                origin,
            }
            .into()),
        }
    }

    pub fn id(self) -> ExecutionId {
        self.0
    }
}

/// What a practice run was graded on: a fantasy, or a real failure case. Both are practice
/// material (dreaming.md ③); only the first is made up.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Material {
    Fantasy(FantasyId),
    /// A waking execution's own record, through the effect that really failed ([`crate::RealCase`]).
    Real(Anchor),
}

impl fmt::Display for Material {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Material::Fantasy(id) => id.fmt(f),
            Material::Real(anchor) => write!(f, "real failure {anchor}"),
        }
    }
}

/// What one rehearsal showed: a candidate's verdict on one piece of practice material. Only
/// practice evidence, never a reason to change and never gate evidence. Made only by this crate,
/// from a rehearsal it recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PracticeEvidence {
    pub(crate) material: Material,
    pub(crate) candidate: String,
    pub(crate) execution: ExecutionId,
    pub(crate) verdict: Verdict,
    pub(crate) oracle_hash: String,
}

impl PracticeEvidence {
    pub fn material(&self) -> &Material {
        &self.material
    }

    /// The fantasy it practiced, if it practiced one.
    pub fn fantasy(&self) -> Option<&FantasyId> {
        match &self.material {
            Material::Fantasy(id) => Some(id),
            Material::Real(_) => None,
        }
    }

    pub fn candidate(&self) -> &str {
        &self.candidate
    }

    /// The dream execution that made the attempt.
    pub fn execution(&self) -> ExecutionId {
        self.execution
    }

    pub fn verdict(&self) -> Verdict {
        self.verdict
    }

    /// The yardstick it was graded by, pinned when the material was made.
    pub fn oracle_hash(&self) -> &str {
        &self.oracle_hash
    }
}
