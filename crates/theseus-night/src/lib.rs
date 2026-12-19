//! One night (world/architecture/dreaming.md ③ and §4, fantasy-tasks.md, self-improvement.md):
//! the three night crates made one.
//!
//! - [`Rehearse`] is the dream's Rehearse phase. Tonight's candidates are the procedure candidates
//!   Abstract staged and a rigging change the Shipwright writes for each failure Replay found.
//!   They practice on the night's real failure cases and on fantasies anchored to them (a third of
//!   the material at most, 30% of the phase's budget at most), and each becomes an improvement
//!   whose motive is the waking executions and whose practice is what the rehearsals showed. Its
//!   gates run at once; the exam speaks to the dream only in scalars.
//! - [`Apply`] is the keeper's applier: once the dream woke and nobody sails, the shipyard takes
//!   every improvement in motion its next step. Rigging lands as a new plank version; hull, and
//!   keel always, waits for the Captain's answer to a petition; a regression rolls back.
//! - [`lineage`] walks an applied plank back to the dream that proposed it, the rehearsals it
//!   went through, and the waking executions that motivated it.
//!
//! This is a crate of its own so that every dependency points one way. theseus-dream is the
//! scheduler and knows no improvement; theseus-fantasy and theseus-improve stay leaves, and
//! theseus-improve is keel (`KEEL_PATHS`), so it must not come to depend on the dream. The glue
//! that needs all three, and the Shipyard's git and exam plumbing, lives here, in the hull.

mod apply;
mod candidate;
mod lineage;
mod rehearse;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::rc::Rc;

use theseus_dream::{DreamError, DreamKeeper};
use theseus_fantasy::Practice;
use theseus_improve::{AuditorVerdict, Improvement, Shipyard, Store, procedures};
use theseus_ledger::PlankSet;

pub use apply::Apply;
pub use lineage::{lineage, planks};
pub use rehearse::Rehearse;

/// The independent review an improvement's gate needs: a model of another provider than the
/// one that wrote the candidate (Charter Article 4).
pub trait Auditor {
    fn audit(&mut self, imp: &Improvement) -> AuditorVerdict;
}

/// What the night's Rehearse phase and its Apply share.
pub struct Shipwright {
    /// The sealed engine practice runs in, and the fantasy tables.
    pub practice: Practice,
    /// The improvement store, the exam set behind the gate, and the repository hull lands in.
    pub yard: Shipyard,
    /// Without one, improvements are proposed and wait, ungated, for a night that has one.
    pub auditor: Option<Box<dyn Auditor>>,
    /// At most this many fantasies from one anchor.
    pub per_anchor: usize,
    /// How many times the current planks solve each new fantasy for its difficulty band.
    pub band: usize,
}

impl Shipwright {
    pub fn new(practice: Practice, yard: Shipyard, auditor: Option<Box<dyn Auditor>>) -> Self {
        Shipwright {
            practice,
            yard,
            auditor,
            per_anchor: 1,
            band: 2,
        }
    }
}

/// Plugs the night into a keeper: [`Rehearse`] as its Rehearse phase, [`Apply`] as its applier.
pub fn install(keeper: DreamKeeper, wright: Shipwright) -> Result<DreamKeeper, DreamError> {
    let wright = Rc::new(RefCell::new(wright));
    Ok(keeper
        .with_step(Box::new(Rehearse(wright.clone())))?
        .with_applier(Box::new(Apply(wright))))
}

/// The rigging in force, as whoever launches a waking execution needs it: the plank-set entries
/// to stamp beside its own, and the procedures to declare ahead of the script.
pub struct Rigging {
    pub planks: PlankSet,
    pub prelude: String,
}

pub fn rigging(store: &Store) -> theseus_improve::Result<Rigging> {
    let texts: BTreeMap<String, String> = store
        .active()?
        .into_iter()
        .filter_map(|p| Some((p.name, p.content?)))
        .collect();
    Ok(Rigging {
        planks: store.active_planks()?,
        prelude: procedures(&texts),
    })
}

/// Errors of the crates the night drives, as the dream reports a failed call.
trait OrDream<T> {
    fn or_dream(self) -> Result<T, DreamError>;
}

impl<T, E: Display> OrDream<T> for Result<T, E> {
    fn or_dream(self) -> Result<T, DreamError> {
        self.map_err(|e| DreamError::Call(e.to_string()))
    }
}
