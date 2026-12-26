//! Work that was started has no card in the talk. Its name stands in one row, after `↳`, over the
//! answer that is about it, and again over what it came to, so what is far apart is found together.
//! That row picked, Enter shows the work in the panel beside the talk, and Enter once more opens
//! its page. An offer, work that was cut off and work with parts to start keep their cards, for
//! somebody has to decide there. What may be told to a crew at work is an offer too.

use theseus_ledger::{LEFT_OUT, TaskId, TaskStatus};

use crate::app::Tui;
use crate::sea::Standing;
use crate::talk::{Offer, What};
use crate::ui::status::Place;

/// What the sovereign typed of `words`, in one line: neither the tags of pictures nor what stood
/// before a paste that was left out. `None`: nothing is left to know it by.
pub(crate) fn typed_of(words: &str) -> Option<String> {
    let typed = words.rsplit(LEFT_OUT).map(|part| {
        let mut out = String::new();
        let mut rest = part;
        while let Some((before, tag)) = rest.split_once("[Image ") {
            out.push_str(before);
            rest = tag.split_once(']').map_or("", |(_, after)| after);
        }
        out.push_str(rest);
        let line = out.split_whitespace().collect::<Vec<_>>().join(" ");
        let line = line.trim_start_matches(|c: char| !c.is_alphanumeric());
        line.to_owned()
    });
    typed.into_iter().find(|line| !line.is_empty())
}

impl Tui {
    /// The end of `task` told on `line` is the newest that the talk has of it, and nobody is on it
    /// again: there it can be picked.
    pub(crate) fn ends_last(&self, task: TaskId, line: i64) -> bool {
        let later = self.snap.talk.lines.iter().filter(|l| l.id > line);
        let again = |what: &What| match what {
            What::Ended { task: t, .. } => *t == task,
            What::Again(o) => o.task == task,
            _ => false,
        };
        !later.into_iter().any(|l| again(&l.what)) && !self.is_active(task)
    }

    fn is_active(&self, task: TaskId) -> bool {
        let task = self.snap.task(task);
        task.is_some_and(|t| t.status == TaskStatus::Active)
    }

    /// Shows picked work in the panel, where there is one. `false`: there is none, or it is there
    /// already, and its page is to be opened.
    pub(crate) fn shows_beside(&mut self, task: TaskId) -> bool {
        let shows = self.place == Place::Panel && self.chat.shows != Some(task);
        if shows {
            self.chat.shows = Some(task);
            self.dirty = true;
        }
        shows
    }

    /// The panel has work that was picked.
    pub(crate) fn work_beside(&self) -> bool {
        self.place == Place::Panel && self.chat.shows.is_some()
    }

    /// The card of `o` is its name over what is said about it.
    pub(crate) fn folds(&self, o: &Offer) -> bool {
        match o.status {
            TaskStatus::Proposed | TaskStatus::Replaced => false,
            TaskStatus::Active => match self.stands(o.task) {
                Standing::Parts => false,
                // it goes on by itself once a crew is free
                Standing::Left => self.queued(o.task),
                _ => true,
            },
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_is_known_by_what_was_typed_and_not_by_what_was_pasted() {
        for (words, line) in [
            ("Mend the\n links", Some("Mend the links")),
            (
                "[Image 1: a b.png]  too many numbers",
                Some("too many numbers"),
            ),
            (
                "our memory <> […] </> do I approve this?",
                Some("do I approve this?"),
            ),
            ("fix this: […]", Some("fix this:")),
            ("[Image 1: a.png]", None),
        ] {
            assert_eq!(typed_of(words).as_deref(), line, "{words}");
        }
    }
}
