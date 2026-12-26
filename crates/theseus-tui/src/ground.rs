//! What gives way under a bridge that is open: the project's folder, the records, the disk, git.
//! What happened, what is safe and what to do are said in one place, and what was typed waits in
//! the box until it can be written down.

use std::path::{Path, PathBuf};

use theseus_lang::{Lang, Phrase};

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
        by: Option<Phrase>,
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

    pub(crate) fn brief(&self, lang: Lang) -> &'static str {
        match self {
            Trouble::Folder(_) => lang.ground.folder,
            Trouble::Records(_) => lang.ground.records,
            Trouble::ReadOnly(_) => lang.ground.read_only,
            Trouble::Full(_) => lang.ground.full,
            Trouble::Held { .. } => lang.ground.held,
            Trouble::GitGone(_) => lang.ground.git_gone,
            Trouble::GitHeld(_) => lang.ground.git_held,
        }
    }

    pub(crate) fn what(&self, lang: Lang) -> String {
        let at = |p: &Path| p.display().to_string();
        match self {
            Trouble::Folder(p) => lang.ground.what_folder(&at(p)),
            Trouble::Records(p) => lang.ground.what_records(&at(p)),
            Trouble::ReadOnly(p) => lang.ground.what_read_only(&at(p)),
            Trouble::Full(p) => lang.ground.what_full(&at(p)),
            Trouble::Held { file, by } => lang.ground.what_held(
                &by.as_ref()
                    .map_or(lang.ground.another_program, |by| by.is(lang)),
                &at(file),
            ),
            Trouble::GitGone(p) => lang.ground.what_git_gone(&at(p)),
            Trouble::GitHeld(p) => lang.ground.what_git_held(&at(p)),
        }
    }

    pub(crate) fn safe(&self, lang: Lang) -> &'static str {
        match self {
            Trouble::Folder(_) => lang.ground.safe_folder,
            Trouble::Records(_) => lang.ground.safe_records,
            Trouble::ReadOnly(_) | Trouble::Full(_) | Trouble::Held { .. } => {
                lang.ground.safe_until_now
            }
            Trouble::GitGone(_) => lang.ground.safe_git_gone,
            Trouble::GitHeld(_) => lang.ground.safe_git_held,
        }
    }

    pub(crate) fn mend(&self, lang: Lang) -> &'static str {
        match self {
            Trouble::Folder(_) => lang.ground.mend_folder,
            Trouble::Records(_) => lang.ground.mend_records,
            Trouble::ReadOnly(_) => lang.ground.mend_read_only,
            Trouble::Full(_) => lang.ground.mend_full,
            Trouble::Held { .. } => lang.ground.mend_held,
            Trouble::GitGone(_) => lang.ground.mend_git_gone,
            Trouble::GitHeld(_) => lang.ground.mend_git_held,
        }
    }
}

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
        self.notice = Some((self.lang.ground.waits_in_box.into(), false));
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
