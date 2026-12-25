//! The World as it is, and as it was: what is told of the past is told in the words of then. A goal
//! may have another name today, or be gone, and work that served it still served what it was.

use std::sync::Arc;

use rusqlite::Connection;
use theseus_canon::Bundle;
use theseus_ledger::TaskId;

use crate::app::Tui;
use crate::git::Called;
use crate::why;

/// The World as a commit has it.
#[derive(Clone)]
pub(crate) enum Past {
    World(Arc<Bundle>),
    /// A thread is at it: the next frame knows more.
    Reading,
    /// Git does not have that commit, or not all of it.
    Lost,
}

/// Where the World stood when somebody worked.
pub(crate) enum Stood {
    /// Nobody has worked yet, or it is not on record: then it is as it is now.
    Now,
    Then(Past),
}

#[derive(Clone, Copy)]
pub(crate) struct Worlds<'a> {
    pub now: &'a Bundle,
    pub then: &'a dyn Fn(&str) -> Past,
}

impl Worlds<'_> {
    /// Where it stood when the crew of `task` was last told what the work is for.
    pub fn of(&self, conn: Option<&Connection>, task: TaskId) -> Stood {
        let held = conn.and_then(|conn| theseus_ledger::held_to(conn, task).ok().flatten());
        match held.and_then(|h| h.commit) {
            Some(commit) => Stood::Then((self.then)(&commit)),
            None => Stood::Now,
        }
    }
}

impl Tui {
    pub(crate) fn worlds<'a>(&'a self, then: &'a dyn Fn(&str) -> Past) -> Worlds<'a> {
        Worlds {
            now: &self.bundle,
            then,
        }
    }

    /// The commit the World stood at when the crew of `task` was last told what the work is for.
    pub(crate) fn told_at(&self, task: TaskId) -> Option<String> {
        let held = theseus_ledger::held_to(self.reader.conn()?, task);
        held.ok().flatten()?.commit
    }

    /// What `id` was called at `commit`, or is called today without one. Its path while git reads.
    pub(crate) fn called_at(&self, id: &str, commit: Option<&str>) -> String {
        let now = || self.bundle.read(id).map_or(id, why::title).to_owned();
        match commit.map(|commit| self.git.called(commit, id)) {
            Some(Called::Name(name)) => name,
            Some(Called::Reading) => id.to_owned(),
            Some(Called::Unknown) | None => now(),
        }
    }
}

/// How `id` goes today, for a page that was called `title` then: nothing when it is the same.
pub(crate) fn since(now: &Bundle, id: &str, title: &str) -> Option<String> {
    match now.read(id) {
        None => Some("it is gone since".into()),
        Some(c) if c.status == Some(theseus_canon::Status::Deprecated) => {
            Some("it was dropped since".into())
        }
        Some(c) => {
            let today = why::title(c);
            (today != title).then(|| format!("it is called “{today}” now"))
        }
    }
}
