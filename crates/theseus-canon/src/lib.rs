//! The Canon: a World's long-term knowledge, an OKF 0.3 bundle of markdown files versioned in git.
//!
//! [`Bundle`] parses a bundle into concepts and a typed graph, validates it, and answers queries
//! (`read`, `search`, `related`, `why`), and flags what is only worth a look as warnings.
//! [`Canon`] adds the only write paths, Canon.tla's `Propose → Approve → Inscribe` and `Verify`,
//! plus logbook sealing. [`History`] reads what git remembers of a World.

mod bundle;
mod canon;
mod diff;
mod git;
mod history;
mod id;
mod measure;
mod thread;
mod way;

pub use bundle::{Bundle, Concept, Diagnostic, Edge, Relation, Status, Verification, Warning};
pub use canon::{
    Approver, Author, Canon, Change, Checked, Error, Kept, LogDate, Pen, Proposal, ProposalId,
    ProposalState, Verifier, Vouch, goal_in_state,
};
pub use diff::{DiffLine, diff, diff_text, tally};
pub use git::{git_dir, own_repository};
pub use history::{Commit, Commits, Diff, Head, History};
pub use id::{ConceptId, InvalidId, Resolved};
pub use measure::Measure;
pub use thread::{Hop, ThreadEnd, Why};
pub use way::{ALL_WORK, Way, prose};
