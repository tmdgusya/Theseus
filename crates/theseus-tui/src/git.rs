//! The World's git history as the TUI reads it: always on a thread of its own, so a large
//! repository never holds up a key or a frame, and only when there is something to read. The Log
//! asks again only when HEAD has moved; a concept's commits and a diff are read when opened.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use theseus_canon::{Commit, Commits, ConceptId, Diff, Head, History};

use crate::when;

/// The most World changes the Log shows: the newest.
const CHANGES: usize = 200;

/// A commit that changed the World, placed in time beside the logbook's entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// UTC, as the ledger writes times.
    pub at: String,
    pub commit: Commit,
}

impl Change {
    pub fn day(&self) -> &str {
        self.at.get(..10).unwrap_or(&self.at)
    }
    /// `HH:MM` on the operator's clock.
    pub fn time(&self) -> String {
        when::clock(&self.at)
    }
}

/// What a thread read for a page that waits for it.
pub(crate) enum Read {
    Commits(ConceptId, Result<Commits, String>),
    Diff(String, Result<Diff, String>),
}

enum Heard {
    Changes(Result<Commits, String>),
    Page(Read),
}

pub(crate) struct Git {
    history: History,
    tx: Sender<Heard>,
    rx: Receiver<Heard>,
    /// Threads at work.
    out: usize,
    /// Where HEAD stands, as it was last seen, and where it stood when the changes were last
    /// read, or are being read from.
    now: Option<Head>,
    head: Option<Head>,
    reading: bool,
    /// World changes, oldest first.
    pub changes: Vec<Change>,
    /// Older changes exist that are not here.
    pub more: bool,
    /// Why the changes could not be read.
    pub error: Option<String>,
}

impl Git {
    pub fn new(world: PathBuf) -> Git {
        let (tx, rx) = mpsc::channel();
        Git {
            history: History::new(world),
            tx,
            rx,
            out: 0,
            now: None,
            head: None,
            reading: false,
            changes: Vec::new(),
            more: false,
            error: None,
        }
    }

    /// The World is in a git repository.
    pub fn kept(&self) -> bool {
        self.now.is_some()
    }

    /// A thread is still reading.
    pub fn busy(&self) -> bool {
        self.out > 0
    }

    /// The World's changes are being read for the first time.
    pub fn first(&self) -> bool {
        self.reading && self.changes.is_empty()
    }

    /// Somebody saw where HEAD stands ([`History::head`]).
    pub fn stands(&mut self, head: Option<Head>) {
        self.now = head;
    }

    /// Reads the World's changes again if HEAD has moved. One reading at a time: what moves
    /// meanwhile is seen at the next look.
    pub fn look(&mut self) {
        if self.reading || self.now == self.head {
            return;
        }
        self.head.clone_from(&self.now);
        if self.head.is_none() {
            // the repository is gone, and its changes with it
            self.changes.clear();
            (self.more, self.error) = (false, None);
            return;
        }
        self.reading = true;
        self.go(|h| Heard::Changes(h.recent(CHANGES).map_err(|e| e.to_string())));
    }

    pub fn commits(&mut self, id: ConceptId) {
        self.go(move |h| {
            let read = h.of(&id).map_err(|e| e.to_string());
            Heard::Page(Read::Commits(id, read))
        });
    }

    /// What `commit` changed of `paths`, or of the whole World when there are none.
    pub fn diff(&mut self, commit: String, paths: Vec<String>) {
        self.go(move |h| {
            let read = h.diff(&commit, &paths).map_err(|e| e.to_string());
            Heard::Page(Read::Diff(commit, read))
        });
    }

    fn go(&mut self, read: impl FnOnce(&History) -> Heard + Send + 'static) {
        let (history, tx) = (self.history.clone(), self.tx.clone());
        self.out += 1;
        thread::spawn(move || {
            let _ = tx.send(read(&history));
        });
    }

    /// What the threads read since the last call: `true` when the Log's changes are new, and
    /// what pages wait for.
    pub fn heard(&mut self) -> (bool, Vec<Read>) {
        let (mut news, mut pages) = (false, Vec::new());
        while let Ok(heard) = self.rx.try_recv() {
            self.out -= 1;
            match heard {
                Heard::Page(read) => pages.push(read),
                Heard::Changes(read) => {
                    self.reading = false;
                    news = true;
                    match read {
                        Ok(commits) => {
                            self.more = commits.more;
                            self.error = None;
                            self.changes = commits
                                .list
                                .into_iter()
                                // a merge has nothing of its own: what it brought is here
                                .filter(|commit| !commit.paths.is_empty())
                                .filter_map(|commit| {
                                    let at = commit.utc()?;
                                    Some(Change { at, commit })
                                })
                                .collect();
                            // git gives the newest first; those of one second keep their order
                            self.changes.reverse();
                            self.changes.sort_by(|a, b| a.at.cmp(&b.at));
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
            }
        }
        (news, pages)
    }
}
