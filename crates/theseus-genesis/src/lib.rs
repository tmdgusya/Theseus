//! Genesis: how a World gets its first Vision, Principle and Goal (`spec/Genesis.tla`).
//!
//! The sovereign states a goal, or picks one that came up in the talk before it
//! (`spec/GenesisTalk.tla`), answers or skips a few questions, and agrees to one card. Only
//! then is the World written, and the first Task created. Until then they may take back an answer,
//! or start over.
//!
//! - [`machine`]: the state machine, pure. [`Genesis::apply`] takes one [`Event`] or refuses it;
//!   [`next`] says what an agreement still wants done, from what is already there.
//! - [`Store`]: the events, append-only, in the ledger file.
//! - [`Decisions`] and [`Rules`]: what the sovereign decided, by the ledger, whatever the pages of
//!   the World say now.
//! - [`Ship`]: the World on disk and the ledger's Tasks, as [`carry_out`] writes them.

mod asks;
mod decided;
pub mod machine;
pub mod place;
mod ship;
mod store;

pub use asks::{Asks, asks};
pub use decided::{Decisions, Full, HeldRule, Loose, Rules, Stands, room};
pub use machine::{
    Answer, Event, Found, Genesis, Line, Plank, Refusal, Stage, Step, World, next, planks,
};
pub use ship::{
    Decided, FIRST_GOAL, Pen, STARTER, Ship, UNDECIDED, decided, for_goal, identify, pages,
};
pub use store::{Store, recall};

use theseus_lang::Phrase;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error(transparent)]
    Canon(#[from] theseus_canon::Error),
    #[error(transparent)]
    Ledger(#[from] theseus_ledger::Error),
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// Something of the first goal's own, for whoever asked.
    #[error("{}", .0.en())]
    Told(Phrase),
    #[error("{0}")]
    Other(String),
}

impl Error {
    pub fn said(&self) -> Phrase {
        match self {
            Error::Refused(why) => Phrase::with(|lang| why.said(lang)),
            Error::Told(why) => why.clone(),
            Error::Canon(e) => Phrase::with(|lang| e.said(lang)),
            Error::Ledger(e) => Phrase::with(|lang| e.said(lang)),
            other => other.to_string().into(),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Carries out an agreement from wherever it stands: Genesis.tla's `Write`,
/// `Vouch`, `Tell`, `CreateTask`, `Launch` and `Yield`, one at a time, until Genesis is over. The
/// caller holds the pen ([`Ship::pen`]). Stopping between any two steps loses nothing: the next call looks at
/// what is there and goes on. `before` sees each step first and may stop the work, as a crash
/// would.
pub fn carry_out(
    store: &Store,
    world: &mut impl World,
    mut before: impl FnMut(Step) -> Result<()>,
) -> Result<Genesis> {
    loop {
        let g = store
            .load()?
            .ok_or_else(|| Error::Told(Phrase::of(|l| l.first.e_none)))?;
        let Some(step) = next(&g, world)? else {
            return Ok(g);
        };
        before(step.clone())?;
        match step {
            Step::Write => world.write(&g)?,
            Step::Vouch(p) => world.vouch(&g, p)?,
            Step::Tell(planks) => {
                store.append(&Event::Tidied { planks })?;
            }
            Step::CreateTask => {
                world.create_task(&g)?;
            }
            Step::Launch(task) => {
                store.append(&Event::Launched { task })?;
            }
            Step::Yield => {
                store.append(&Event::Yielded)?;
            }
        }
    }
}
