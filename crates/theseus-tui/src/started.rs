//! The card of work that was started is one line in the talk: the sign Work has for it, its title,
//! and how it stands. Enter opens its page, where the rest is. Nothing else folds: an offer, work
//! that was cut off and work with parts to start stay whole, for somebody has to decide there.
//! What may be told to a crew at work is an offer too, with a card of its own.
//!
//! What yolo started was agreed to by nobody. Its card stays whole until all of it was on the
//! screen, and then until something new comes into the talk: nothing folds under the eyes of
//! whoever reads it.

use std::collections::BTreeMap;

use theseus_ledger::{TaskId, TaskStatus};

use crate::app::{Choice, Tui};
use crate::sea::Standing;
use crate::talk::{Conversation, Offer, What};

/// The cards of yolo that are whole, each with the last line of the talk when all of it had been on
/// the screen.
pub(crate) type Whole = BTreeMap<TaskId, Option<i64>>;

/// What yolo started, of the work in this talk.
fn ordered(talk: &Conversation) -> impl Iterator<Item = &Offer> {
    let started = |o: &&Offer| !matches!(o.status, TaskStatus::Proposed | TaskStatus::Replaced);
    talk.offers().filter(|o| o.by_order).filter(started)
}

/// Whoever wrote a message had the talk above it before them.
fn below_the_newest_message(talk: &Conversation, task: TaskId) -> bool {
    let said = |l: &crate::talk::Line| matches!(l.what, What::Said { .. });
    let from = talk.lines.iter().rposition(said).unwrap_or(0);
    talk.lines[from..].iter().any(|l| match &l.what {
        What::Said { offers, .. } => offers.iter().any(|o| o.task == task),
        What::Ordered(o) | What::Again(o) => o.task == task,
        What::Ended { .. } => false,
    })
}

impl Tui {
    /// The card of `o` is one line.
    pub(crate) fn folds(&self, o: &Offer) -> bool {
        let calm = match o.status {
            TaskStatus::Proposed | TaskStatus::Replaced => false,
            TaskStatus::Active => match self.stands(o.task) {
                Standing::Parts => false,
                // it goes on by itself once a crew is free
                Standing::Left => self.queued(o.task),
                _ => true,
            },
            _ => true,
        };
        calm && !self.whole.contains_key(&o.task)
    }

    /// Takes in what yolo started since the talk was `was`, and lets go of what was read.
    pub(crate) fn tell_whole(&mut self, was: Option<&Conversation>) {
        let talk = &self.snap.talk;
        let was = was.filter(|was| was.id == talk.id);
        let new = ordered(talk).map(|o| o.task).filter(|task| match was {
            Some(was) => !ordered(was).any(|o| o.task == *task),
            None => below_the_newest_message(talk, *task),
        });
        let mut whole: Whole = new.map(|task| (task, None)).collect();
        let last = talk.last();
        let picked = self.chat.pick.map(Choice::card);
        let stays = |task: &TaskId, read: &Option<i64>| {
            read.is_none_or(|read| read == last) || picked == Some((0, task.0))
        };
        let kept = ordered(talk).filter_map(|o| Some((o.task, *self.whole.get(&o.task)?)));
        whole.extend(kept.filter(|(task, read)| stays(task, read)));
        self.whole = whole;
    }

    /// A frame of the talk was drawn: notes which of these cards were read by now.
    pub(crate) fn whole_read(&mut self) {
        let last = self.snap.talk.last();
        for (task, read) in self.whole.iter_mut().filter(|(_, read)| read.is_none()) {
            *read = self.chat.read.whole((0, task.0)).then_some(last);
        }
    }
}
