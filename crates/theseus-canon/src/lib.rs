//! The Canon: a World's long-term knowledge, an OKF 0.3 bundle of markdown files versioned in git.
//!
//! [`Bundle`] parses a bundle into concepts and a typed graph, validates it, and answers queries
//! (`read`, `search`, `related`, `why`). [`Canon`] adds the only write path, Canon.tla's
//! `Propose → Approve → Inscribe`, plus logbook sealing and per-file git history.

mod bundle;
mod canon;
mod id;
mod thread;

pub use bundle::{Bundle, Concept, Diagnostic, Edge, Relation, Status, Verification};
pub use canon::{Approver, Author, Canon, Change, Checked, Commit, Error, LogDate, Proposal, ProposalId, ProposalState};
pub use id::{ConceptId, InvalidId, Resolved};
pub use thread::{Hop, ThreadEnd, Why};
