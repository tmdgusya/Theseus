//! What gives way under a bridge that is open: the project's folder, the records, the disk, git.
//! What happened, what is safe and what to do are said in one place, and what was typed waits in
//! the box until it can be written down.

use std::path::{Path, PathBuf};

use crate::app::{Prompt, Tui};
use crate::entry::is_command;

/// What is wrong under the project, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// The project's folder is not there any more.
    Folder(PathBuf),
    /// The folder is there, and what Theseus keeps in it is not.
    Records(PathBuf),
    ReadOnly(PathBuf),
    /// The disk that this is on.
    Full(PathBuf),
    /// Another program has the records and does not let go of them.
    Held {
        file: PathBuf,
        by: Option<String>,
    },
    /// The folder with git's records is not there any more.
    GitGone(PathBuf),
    /// A lock keeps git from committing what the user agreed to.
    GitHeld(PathBuf),
}

impl Trouble {
    /// Nothing can be written down, so nothing said now would be kept.
    pub fn keeps_nothing(&self) -> bool {
        !matches!(self, Trouble::GitGone(_) | Trouble::GitHeld(_))
    }

    /// What happened here before cannot be read.
    pub(crate) fn hides_the_past(&self) -> bool {
        matches!(
            self,
            Trouble::Folder(_) | Trouble::Records(_) | Trouble::GitGone(_)
        )
    }

    pub(crate) fn brief(&self) -> &'static str {
        match self {
            Trouble::Folder(_) => "the project's folder is gone",
            Trouble::Records(_) => "my records are gone",
            Trouble::ReadOnly(_) => "I may not write here",
            Trouble::Full(_) => "the disk is full",
            Trouble::Held { .. } => "my records are in use elsewhere",
            Trouble::GitGone(_) => "git's records are gone",
            Trouble::GitHeld(_) => "git is locked",
        }
    }

    pub(crate) fn what(&self) -> String {
        let at = |p: &Path| p.display().to_string();
        match self {
            Trouble::Folder(p) => format!("This project's folder is gone: {}", at(p)),
            Trouble::Records(p) => format!("My records of this project are gone: {}", at(p)),
            Trouble::ReadOnly(p) => format!("I may not write in {}", at(p)),
            Trouble::Full(p) => format!("The disk is full. My records are on it, in {}", at(p)),
            Trouble::Held { file, by } => format!(
                "{} is using my records and does not let go of them: {}",
                by.as_deref().unwrap_or("Another program"),
                at(file)
            ),
            Trouble::GitGone(p) => format!("Git's records of this project are gone: {}", at(p)),
            Trouble::GitHeld(p) => format!("Git is locked, by {}", at(p)),
        }
    }

    pub(crate) fn safe(&self) -> &'static str {
        match self {
            Trouble::Folder(_) => {
                "What you see here is only on the screen now, and nothing new is kept."
            }
            Trouble::Records(_) => {
                "They held our talk and the past work, not your own files. What you see here is only \
                 on the screen now, and nothing new is kept."
            }
            Trouble::ReadOnly(_) | Trouble::Full(_) | Trouble::Held { .. } => {
                "What was said and done until now is kept. Nothing new is."
            }
            Trouble::GitGone(_) => {
                "Our talk goes on and is kept. Goals and rules cannot change meanwhile."
            }
            Trouble::GitHeld(_) => "What you agreed to is kept, and not in the World yet.",
        }
    }

    pub(crate) fn mend(&self) -> &'static str {
        match self {
            Trouble::Folder(_) => {
                "Put it back and I go on. If you meant to delete it, Ctrl+C closes me."
            }
            Trouble::Records(_) => {
                "Put them back and I go on. If you meant to delete them, close me with Ctrl+C and \
                 open me again: I begin with empty ones."
            }
            Trouble::ReadOnly(_) => "Let me write there again and I go on.",
            Trouble::Full(_) => "Make room and I go on.",
            Trouble::Held { .. } => "Close what has them open and I go on.",
            Trouble::GitGone(_) => "Put the folder back and I go on.",
            Trouble::GitHeld(_) => {
                "I write it as soon as that file is gone. If no git is at work here, one was cut \
                 off: delete the file."
            }
        }
    }
}

const WAITS: &str = "Your words wait in the box, and go out once that is mended";

#[derive(Default)]
pub(crate) struct Ground {
    pub now: Option<Trouble>,
    /// Something was refused, and whether it is for this is not known yet.
    pub doubt: bool,
    /// The message that waits in the box for the ground to be back.
    waits: Option<String>,
}

impl Tui {
    /// Hears from the engine how the ground stands.
    pub(crate) fn feel_ground(&mut self) {
        let doubt = std::mem::take(&mut self.ground.doubt);
        let now = self.bridge.ground(doubt);
        self.dirty |= now != self.ground.now;
        self.ground.now = now;
    }

    /// The same, and waits for the answer: something was refused.
    pub(crate) fn feel_ground_now(&mut self) {
        self.ground.doubt = false;
        if let Some(now) = self.ask_engine(|b| b.ground(true)) {
            self.bridge.felt(now.clone());
            self.dirty |= now != self.ground.now;
            self.ground.now = now;
        }
    }

    pub(crate) fn keeps_nothing(&self) -> bool {
        self.ground.now.as_ref().is_some_and(Trouble::keeps_nothing)
    }

    /// Lets the message in the box wait for the ground, if it is that which keeps it.
    pub(crate) fn waits_for_ground(&mut self) -> bool {
        if !self.keeps_nothing() {
            return false;
        }
        self.ground.waits = Some(self.console.line.text.clone());
        self.notice = Some((WAITS.into(), false));
        true
    }

    /// The ground is back: the message that waited goes out, if it is in the box as it was.
    pub(crate) fn go_on_grounded(&mut self) {
        if self.keeps_nothing() {
            return;
        }
        let Some(waited) = self.ground.waits.take() else {
            return;
        };
        let c = &self.console;
        if c.prompt == Prompt::Say && c.line.text == waited && !is_command(&waited) {
            self.notice = None;
            self.submit();
        }
    }
}
