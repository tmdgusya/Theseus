//! Who sent the dispatcher that is out, and what else it was asked meanwhile (`word` in
//! `spec/Dispatch.tla`, which `Word` turns on while crews are at sea).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use theseus_host::ledger::ModeChangeId;
use tokio::sync::Notify;

/// What the dispatcher is sent out for. The last of these outweighs the others. Whoever it is, what the
/// sovereign picked goes out (`Dispatch.tla` `MayDecide`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sender {
    /// The sovereign's pick of some parts, or their answer about one Task: those and no others.
    Picks,
    /// Yolo, by itself: nothing starts once it is left.
    Order(ModeChangeId),
    /// The sovereign, who said to send whatever is ready, with `/dispatch`; also in an earlier
    /// process that did not get to its end. Only the ledger can say that it was so there
    /// ([`theseus_host::ledger::Ledger::word_holds`]): a crew that was cut off may have been sent
    /// for a pick, an answer or an order.
    Word,
}

/// What one dispatcher is out for. Whoever asks for more while it is out wakes it.
#[derive(Clone)]
pub struct Errand(Arc<Inner>);

struct Inner {
    state: Mutex<State>,
    more: Notify,
}

struct State {
    sender: Sender,
    /// How often it was asked for, and as of which of these it has looked at everything.
    asked: u64,
    seen: u64,
}

impl Errand {
    pub fn new(sender: Sender) -> Errand {
        Errand(Arc::new(Inner {
            state: Mutex::new(State {
                sender,
                asked: 1,
                seen: 0,
            }),
            more: Notify::new(),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks the dispatcher that is out to look again.
    pub fn ask(&self, sender: Sender) {
        {
            let mut state = self.state();
            state.sender = state.sender.max(sender);
            state.asked += 1;
        }
        self.0.more.notify_one();
    }

    /// Takes back what was asked for and not looked at yet, and whoever asked: what is asked for
    /// from now on is all it is out for.
    pub fn forget(&self) {
        let mut state = self.state();
        state.sender = Sender::Picks;
        state.seen = state.asked;
    }

    pub fn sender(&self) -> Sender {
        self.state().sender
    }

    /// Something was asked for that no dispatcher has looked at.
    pub fn waits(&self) -> bool {
        let state = self.state();
        state.seen < state.asked
    }

    /// How often it was asked for so far.
    pub(crate) fn asked(&self) -> u64 {
        self.state().asked
    }

    /// Everything was looked at, as of ask number `asked`.
    pub(crate) fn saw(&self, asked: u64) {
        let mut state = self.state();
        state.seen = state.seen.max(asked);
    }

    /// Until somebody asks for more.
    pub(crate) async fn more(&self) {
        self.0.more.notified().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strongest_sender_counts_and_nothing_asked_is_lost() {
        let errand = Errand::new(Sender::Picks);
        assert!(errand.waits());
        let looked = errand.asked();
        errand.ask(Sender::Word);
        errand.saw(looked);
        assert!(errand.waits(), "it was asked while it looked");
        errand.ask(Sender::Order(ModeChangeId(3)));
        assert_eq!(errand.sender(), Sender::Word);
        errand.saw(errand.asked());
        assert!(!errand.waits());
        errand.forget();
        assert!(!errand.waits());
        errand.ask(Sender::Picks);
        assert_eq!(errand.sender(), Sender::Picks, "the word is over");
    }
}
