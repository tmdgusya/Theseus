//! Work that found the port shut: a dream is due, and nobody is at the helm (`spec/Dreaming.tla`
//! `CrewStart`). What the sovereign starts never comes here, for they are at the helm then. What
//! yolo or a dispatcher would send out goes on by itself as soon as crews may leave again: after
//! the dream, or when the sovereign is back.

use std::thread;

use theseus_host::ledger::TaskId;

use super::{Context, Go, Voyage};
use crate::lock;
use crate::words::Wrong;
use theseus_crew::Sender;
use theseus_lang::Phrase;

impl Context {
    /// No crew may leave now: Theseus sleeps first.
    pub(super) fn shut(&self) -> bool {
        self.setup.harbor.as_ref().is_some_and(|h| h.shut())
    }

    /// `voyage` goes out when the port opens.
    pub(super) fn keep_back(&self, voyage: Voyage) {
        let mut held = lock(&self.held);
        if !held.contains(&voyage) {
            held.push(voyage);
        }
    }

    /// Sends out what was held, once crews may leave again.
    pub(super) fn send_held(&self) {
        if lock(&self.held).is_empty() || self.shut() {
            return;
        }
        for voyage in std::mem::take(&mut *lock(&self.held)) {
            match voyage {
                // it decides anew, if it still stands
                Voyage::Dispatch(Sender::Order(_)) => {
                    let ctx = self.clone();
                    thread::spawn(move || ctx.yolo(true));
                }
                // stopped or taken up by hand since
                Voyage::Offer(task) if !self.unmanned(task) => {}
                voyage => {
                    self.go(voyage);
                }
            }
        }
    }

    /// `task` is started and no crew took it up.
    pub(super) fn unmanned(&self, task: TaskId) -> bool {
        let idle = self.ledger().map(|l| l.started_idle());
        matches!(idle, Ok(Ok(idle)) if idle.contains(&task))
    }

    /// `task` could not `go`, and why: said, and kept for its card.
    pub(super) fn refuse(&self, task: TaskId, go: Go, why: impl Into<Wrong>) -> Wrong {
        let why = super::text(why).why;
        let card = Phrase::with(|lang| match go {
            Go::Start => lang.helm.no_start(&why.is(lang)),
            Go::On => lang.helm.no_go_on(&why.is(lang)),
        });
        lock(&self.refused).insert(task, card);
        let work = self.named(task);
        let said = Phrase::with(|lang| {
            let (work, why) = (work.is(lang), why.is(lang));
            match go {
                Go::Start => lang.helm.work_no_start(&work, &why),
                Go::On => lang.helm.work_no_go_on(&work, &why),
            }
        });
        said.into()
    }
}
