//! What wakes the bridge. The loop that draws waits for one of these and for nothing else: keys,
//! the ledger, git and the engine are listened to on threads of their own.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Instant;

use ratatui::crossterm::event::Event;

use crate::engine::Round;
use crate::look::Look;
use crate::screen::Sent;

pub(crate) enum Woke {
    /// A key, a paste or a new size, and when it came.
    Event(Event, Instant),
    /// Keys cannot be read any more.
    Deaf(io::Error),
    /// The terminal took a frame, or cannot.
    Sent(io::Result<Sent>),
    /// Something new in the ledger or the World, or the answer to a question for it.
    Look(Box<Look>),
    /// The engine has something to say.
    Engine,
    /// Its answers to all that it is asked anew all the time.
    Round(Box<Round>),
    /// The worker of this name ended by a fault of ours.
    Died(&'static str),
}

/// What the names of the bridge's threads begin with. A panic there is said on the screen, which
/// stays up.
pub(crate) const WORKER: &str = "bridge ";

/// Runs `work` on a thread of its own. If it panics, the bridge hears of it.
pub(crate) fn worker(
    name: &'static str,
    told: Sender<Woke>,
    work: impl FnOnce() + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    let run = move || {
        if catch_unwind(AssertUnwindSafe(work)).is_err() {
            let _ = told.send(Woke::Died(name));
        }
    };
    thread::Builder::new()
        .name(format!("{WORKER}{name}"))
        .spawn(run)
}
