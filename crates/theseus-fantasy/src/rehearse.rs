//! The Rehearse stage's fantasy half, as a plain struct the dreaming harness can call: discard
//! what a crash left, make fantasies from real anchors, admit them, and let each candidate
//! attempt every admitted one. Budget shares and the Pareto front belong to the caller.

use theseus_host::host_functions;
use theseus_ledger::ExecutionId;

use crate::guard::{PracticeEvidence, Refusal};
use crate::model::{FantasyRecord, Kind, Status};
use crate::practice::{Candidate, Practice, Solver};
use crate::{Dream, Error, Result};

/// Whether this crate can make fantasies of a kind, and why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Ready,
    Skipped(String),
}

pub fn availability(kind: Kind) -> Availability {
    let skip = |why: &str| Availability::Skipped(why.to_owned());
    match kind {
        Kind::JournalPerturb => Availability::Ready,
        Kind::SpecCex => skip(
            "its oracle is TLC and this crate has no TLC runner to admit one with; \
             cex::Scenario reads a counterexample as a scenario",
        ),
        Kind::ProcBoundary if host_functions().any(|f| f.starts_with("procedures.")) => {
            skip("procedures are callable, but the procedure-boundary generator is not built yet")
        }
        Kind::ProcBoundary => skip(
            "no procedures exist: the host binds no procedures.* function, so there is no \
             signature or derived_from_runs to anchor on",
        ),
        Kind::PlankDiff => {
            skip("not built: needs planks replaced via superseded_by and a pinned-commit oracle")
        }
        Kind::NextTask => {
            skip("not built: needs a next Task that already has tests or acceptance criteria")
        }
    }
}

const KINDS: [Kind; 5] = [
    Kind::JournalPerturb,
    Kind::SpecCex,
    Kind::ProcBoundary,
    Kind::PlankDiff,
    Kind::NextTask,
];

pub struct Rehearse {
    pub dream: Dream,
    /// At most this many fantasies from one anchor.
    pub per_anchor: usize,
    /// How many times the solver tries each new fantasy for the difficulty band.
    pub band: usize,
}

#[derive(Debug, Default)]
pub struct RehearseReport {
    /// Practice runs a crash had left unfinished, discarded.
    pub discarded: usize,
    pub refused: Vec<(ExecutionId, Refusal)>,
    /// Every fantasy made from the anchors, as admission left it.
    pub fantasies: Vec<FantasyRecord>,
    pub skipped: Vec<(Kind, String)>,
    pub evidence: Vec<PracticeEvidence>,
}

impl Rehearse {
    pub fn run(
        &self,
        practice: &mut Practice,
        anchors: &[ExecutionId],
        candidates: &[Candidate],
        solver: &mut dyn Solver,
    ) -> Result<RehearseReport> {
        let mut report = RehearseReport {
            discarded: practice.discard_unfinished()?,
            skipped: KINDS
                .into_iter()
                .filter_map(|k| match availability(k) {
                    Availability::Ready => None,
                    Availability::Skipped(why) => Some((k, why)),
                })
                .collect(),
            ..RehearseReport::default()
        };
        for &id in anchors {
            let made = practice.anchor(id).and_then(|anchor| {
                let count = practice.perturbations(anchor)?.len().min(self.per_anchor);
                if count == 0 {
                    return Err(Refusal::NothingToPerturb(id).into());
                }
                (0..count)
                    .map(|seed| {
                        let seed = u32::try_from(seed).unwrap_or(u32::MAX);
                        let born = practice.generate(&self.dream, anchor, seed)?;
                        practice.admit(born.id(), solver, self.band)
                    })
                    .collect::<Result<Vec<_>>>()
            });
            match made {
                Ok(records) => report.fantasies.extend(records),
                Err(Error::Refused(r)) => report.refused.push((id, r)),
                Err(e) => return Err(e),
            }
        }
        for record in &report.fantasies {
            if record.status != Status::Admitted {
                continue;
            }
            for candidate in candidates {
                report
                    .evidence
                    .push(practice.attempt(record.id(), candidate)?);
            }
        }
        Ok(report)
    }
}
