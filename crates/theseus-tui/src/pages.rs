//! What a page shows is read on a thread of its own: the page of a piece of work takes the longer
//! to read the more its crew did. Whoever opened a page waits for it as for the engine, so the
//! next keys are for that page while the screen goes on; an open page just reads on beside the
//! rest. A [`Tui`] that nobody runs on a terminal, as in tests, reads by itself.

use std::io;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use rusqlite::Connection;

use crate::app::Tui;
use crate::reader::Reader;
use crate::woke::{Woke, worker};

/// The thread that reads pages.
pub(crate) const PAGES: &str = "pages";

/// Takes in what was read.
pub(crate) type Taken = Box<dyn FnOnce(&mut Tui) + Send>;

/// Reads; without a connection there is no ledger.
type Job = Box<dyn FnOnce(Option<&Connection>) -> Taken + Send>;

pub(crate) struct Pages(Sender<Job>);

impl Pages {
    /// `told` is handed what was read, in the order it was asked for.
    pub fn new(ledger: &Path, told: Sender<Woke>) -> io::Result<Pages> {
        let (ask, asked): (_, Receiver<Job>) = channel();
        let (mut reader, to) = (Reader::new(ledger), told.clone());
        worker(PAGES, told, move || {
            for job in asked {
                // it says itself what it could not read
                let _ = reader.open();
                if to.send(Woke::Page(job(reader.conn()))).is_err() {
                    return;
                }
            }
        })?;
        Ok(Pages(ask))
    }
}

impl Tui {
    /// Reads something for a page, and takes it in when it is there.
    pub(crate) fn read_aside<T: Send + 'static>(
        &mut self,
        read: impl FnOnce(Option<&Connection>) -> T + Send + 'static,
        take: impl FnOnce(&mut Tui, T) + Send + 'static,
    ) {
        match &self.pages {
            None => {
                let read = read(self.reader.conn());
                take(self, read);
            }
            Some(pages) => {
                let job: Job = Box::new(move |conn| {
                    let read = read(conn);
                    Box::new(move |tui| take(tui, read))
                });
                // of a thread that is gone the bridge hears
                let _ = pages.0.send(job);
            }
        }
    }

    /// Reads something that the key just pressed asks for. The screen goes on meanwhile, and the
    /// next keys wait. `None`: it could not be read, for a fault of ours.
    pub(crate) fn read_now<T: Send + 'static>(
        &mut self,
        read: impl FnOnce(Option<&Connection>) -> T + Send + 'static,
    ) -> Option<T> {
        if self.pages.is_none() {
            return Some(read(self.reader.conn()));
        }
        let (to, from) = channel();
        self.read_aside(move |conn| to.send(read(conn)).is_ok(), |_, _| {});
        loop {
            match from.try_recv() {
                Ok(read) => return Some(read),
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => {}
            }
            let news = self.meanwhile(None, |w| matches!(w, Woke::Page(_) | Woke::Died(PAGES)));
            self.hear_of(news?);
        }
    }
}
