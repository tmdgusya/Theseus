//! Which language the bridge speaks. What the user set wins; else it is the one they write in,
//! and before they wrote anything the one of their locale. The bridge decides it, and tells the
//! engine, so that what Theseus says of a button is what stands on it.
//!
//! A card that is on the screen changes its words only with everything else, at once, and then
//! nothing on it is picked any more: Enter counts for words that were read ([`crate::aim`]).

use theseus_lang::{Ear, Lang, Setting};

use crate::app::{self, Tui};

/// How many of the last messages of the project tell which language is written here.
const PAST: usize = 200;

pub(crate) struct Speech {
    set: Setting,
    /// What the options say. An engine that keeps the setting knows better.
    fallback: Setting,
    locale: Lang,
    ear: Ear,
}

impl Speech {
    pub fn new(set: Setting, locale: Lang) -> Speech {
        Speech {
            set,
            fallback: set,
            locale,
            ear: Ear::default(),
        }
    }

    fn lang(&self) -> Lang {
        match self.set {
            Setting::Always(lang) => lang,
            Setting::Auto => self.ear.lang().unwrap_or(self.locale),
        }
    }
}

impl Tui {
    /// The language they wrote in before the bridge was opened.
    pub(crate) fn hear_past(&mut self) {
        let written = self.reader.written(PAST);
        for text in written.iter().filter(|text| !app::is_example(text)) {
            self.speech.ear.hear(text);
        }
        if let Some(goal) = self.first_goal.as_ref().filter(|_| written.is_empty()) {
            // it is stated before there is a ledger
            let stated = goal.g.stated.clone();
            self.speech.ear.hear(&stated);
        }
        self.bridge.speaks(self.lang);
        self.choose_language();
    }

    /// They wrote `text` in the box. What they only picked is not theirs.
    pub(crate) fn hear_writing(&mut self, text: &str) {
        if !app::is_example(text) {
            self.speech.ear.hear(text);
            self.choose_language();
        }
    }

    /// Takes in what the user set.
    pub(crate) fn hear_language(&mut self) {
        self.speech.set = self.bridge.language().unwrap_or(self.speech.fallback);
        self.choose_language();
    }

    fn choose_language(&mut self) {
        let lang = self.speech.lang();
        if lang == self.lang {
            return;
        }
        self.outside(|tui| {
            tui.lang = lang;
            tui.unpick();
            tui.notice = None;
            // what was put into words already
            tui.wrapped.take();
            if let Some(goal) = &mut tui.first_goal {
                goal.writes.clear();
            }
            for page in tui.sessions.values_mut() {
                page.pick = None;
                page.forget();
            }
            tui.read_on();
            tui.tell_underway(false);
            tui.touch();
        });
        self.bridge.speaks(lang);
    }
}
