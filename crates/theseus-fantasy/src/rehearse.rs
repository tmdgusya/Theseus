//! The Rehearse stage's fantasy half, as steps the dreaming harness drives: make fantasies from
//! real anchors, as many as practice material leaves room for. The harness solves each one (the
//! difficulty band needs the current planks, which is its model and its budget), admits it with
//! [`Practice::admit`], and lets candidates attempt it with [`Practice::attempt`]. The limits of
//! fantasy-tasks.md §7 are here: [`room`] and [`budget`].

use theseus_host::host_functions;
use theseus_ledger::ExecutionId;

use crate::guard::Refusal;
use crate::model::{FantasyRecord, Kind};
use crate::practice::Practice;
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

/// How many fantasies `other` pieces of practice material (real failure cases, the practice set)
/// leave room for: fantasies make up no more than a third of all practice material (§7).
pub fn room(other: usize) -> usize {
    other / 2
}

/// The part of the Rehearse budget fantasies may use: no more than 30% (§7). Without a budget
/// [`room`] and the difficulty band alone bound them.
pub fn budget(rehearse: Option<u64>) -> Option<u64> {
    rehearse.map(|tokens| tokens * 3 / 10)
}

pub struct Rehearse {
    pub dream: Dream,
    /// At most this many fantasies from one anchor.
    pub per_anchor: usize,
    /// How many times the harness solves each new fantasy for the difficulty band.
    pub band: usize,
}

/// What [`Rehearse::conceive`] made of the anchors.
#[derive(Debug, Default)]
pub struct Conceived {
    /// Born now, or as an earlier dream left them: the same content is the same fantasy.
    pub fantasies: Vec<FantasyRecord>,
    pub refused: Vec<(ExecutionId, Refusal)>,
    /// Anchors never tried because the room ran out.
    pub crowded: Vec<ExecutionId>,
    pub skipped: Vec<(Kind, String)>,
}

impl Rehearse {
    /// Fantasies from `anchors`, in order: at most `per_anchor` from each, and `room` in all.
    pub fn conceive(
        &self,
        practice: &Practice,
        anchors: &[ExecutionId],
        room: usize,
    ) -> Result<Conceived> {
        let mut out = Conceived {
            skipped: KINDS
                .into_iter()
                .filter_map(|k| match availability(k) {
                    Availability::Ready => None,
                    Availability::Skipped(why) => Some((k, why)),
                })
                .collect(),
            ..Conceived::default()
        };
        for &id in anchors {
            let left = room.saturating_sub(out.fantasies.len());
            if left == 0 {
                out.crowded.push(id);
                continue;
            }
            let made = practice.anchor(id).and_then(|anchor| {
                let count = practice
                    .perturbations(anchor)?
                    .len()
                    .min(self.per_anchor)
                    .min(left);
                if count == 0 {
                    return Err(Refusal::NothingToPerturb(id).into());
                }
                (0..count)
                    .map(|seed| {
                        let seed = u32::try_from(seed).unwrap_or(u32::MAX);
                        practice.generate(&self.dream, anchor, seed)
                    })
                    .collect::<Result<Vec<_>>>()
            });
            match made {
                Ok(records) => out.fantasies.extend(records),
                Err(Error::Refused(r)) => out.refused.push((id, r)),
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }
}
