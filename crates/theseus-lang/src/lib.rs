//! What the bridge itself says to the user, in every language it speaks: the words on buttons, the
//! fixed sentences, hints, notices and errors. Nothing else in Theseus writes such a text down, and
//! nothing decides anything by one: code goes by an identifier and asks for the words here.
//!
//! - [`Texts`] is the shape: a name for every text, and what is put into it. A language is one
//!   table of that shape ([`en`], [`ko`]), so a text that is missing in one does not compile. A
//!   third language is a new table and a line in [`Lang`].
//! - [`Lang`] is the language something is drawn in: `lang.card.start_it`.
//! - [`Phrase`] is one sentence in all of them, for what is said before it is known who reads it
//!   in which language: an answer of the engine, a record of what was on a button.
//! - [`Ear`] tells the language somebody writes in, and [`Setting`] is what they chose themselves.
//!
//! What stays English is no text of the bridge: names of views, commands, modes and settings, the
//! command line, logs, pages of the World, and what a model is told.

mod ear;
mod en;
mod josa;
mod ko;
mod letters;
mod phrase;
mod retold;
mod texts;

use std::fmt;
use std::ops::Deref;

pub use ear::{Ear, heard};
pub use letters::{columns, grouped, padded};
pub use phrase::Phrase;
pub use retold::{retold, seen};
pub use texts::Texts;

/// A language of the bridge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Lang {
    #[default]
    En,
    Ko,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::En, Lang::Ko];

    /// Its code in the configuration and in records (ISO 639-1).
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ko => "ko",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| l.code() == code)
    }

    /// What it calls itself.
    pub fn name(self) -> &'static str {
        self.own_name
    }

    /// What it is called in the language `lang`.
    pub fn name_in(self, lang: Lang) -> &'static str {
        match self {
            Lang::En => lang.speech.english,
            Lang::Ko => lang.speech.korean,
        }
    }

    /// The language of the user's locale, as POSIX finds it: the first of these that is set.
    pub fn of_locale(var: impl Fn(&str) -> Option<String>) -> Lang {
        let mut set = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(var);
        let locale = set.find(|l| !l.is_empty()).unwrap_or_default();
        let code = locale.split(['_', '.', '@', '-']).next();
        code.and_then(|c| Lang::from_code(&c.to_lowercase()))
            .unwrap_or_default()
    }

    fn texts(self) -> &'static Texts {
        match self {
            Lang::En => &en::TEXTS,
            Lang::Ko => &ko::TEXTS,
        }
    }
}

impl Deref for Lang {
    type Target = Texts;

    fn deref(&self) -> &Texts {
        self.texts()
    }
}

/// What the user set about the language: one of them, or whatever they write in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Setting {
    #[default]
    Auto,
    Always(Lang),
}

impl Setting {
    pub const ALL: [Setting; 3] = [
        Setting::Auto,
        Setting::Always(Lang::En),
        Setting::Always(Lang::Ko),
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Setting::Auto => "auto",
            Setting::Always(lang) => lang.code(),
        }
    }

    pub fn parse(text: &str) -> Option<Setting> {
        Setting::ALL.into_iter().find(|s| s.as_str() == text)
    }
}

impl fmt::Display for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(lang: Lang) -> Vec<(&'static str, String)> {
        lang.each(|name| format!("⟦{name}⟧"))
    }

    /// Texts of which a name, a sign between two things or what is put in is all there is.
    const NAMES: &[&str] = &[
        "app.both",
        "came.ended_how",
        "can.answer_says",
        "can.start_parts_says",
        "can.tell_says",
        "can.when",
        "crews.and",
        "first.and",
        "first.whys_both",
        "first.whys_one",
        "fonts.and",
        "lineage.on",
        "lineage.tlc_is",
        "mode.now",
        "model.http",
        "night.rigging",
        "open.heard_when",
        "pages.by",
        "pages.then",
        "pic.avif",
        "pic.bmp",
        "pic.note",
        "pic.pdf",
        "pic.refused",
        "pic.svg",
        "rules.when",
        "scribe.and",
        "story.which_is_for",
        "talk.ended_status",
        "why.decided_by",
        "why.talk_by",
        "why.world",
        "work.until",
    ];

    fn hangul(text: &str) -> bool {
        text.chars().any(letters::hangul)
    }

    #[test]
    fn no_text_is_empty_and_each_is_translated() {
        let mut same = Vec::new();
        for ((name, en), (_, ko)) in all(Lang::En).into_iter().zip(all(Lang::Ko)) {
            assert!(!en.is_empty() && !ko.is_empty(), "{name} is empty");
            assert!(!hangul(&en), "{name} in English: {en}");
            if !hangul(&ko) && !NAMES.contains(&name) {
                same.push(format!("{name}: {en} | {ko}"));
            }
        }
        assert!(same.is_empty(), "not in Korean: {same:#?}");
    }

    /// What English tells, Korean tells too.
    #[test]
    fn whatever_is_put_in_is_shown_in_every_language() {
        let mut lost = Vec::new();
        for ((name, en), (_, ko)) in all(Lang::En).into_iter().zip(all(Lang::Ko)) {
            // there each reason names its place itself
            if name == "first.whys_both" {
                continue;
            }
            for part in en.split('⟦').skip(1).filter_map(|p| p.split('⟧').next()) {
                if !ko.contains(&format!("⟦{part}⟧")) {
                    lost.push(format!("{name} without {part}: {en} | {ko}"));
                }
            }
        }
        assert!(lost.is_empty(), "{lost:#?}");
    }

    /// The smallest window people work in has 60 columns, 4 of them margin and 4 around a button.
    #[test]
    fn every_button_fits_into_a_narrow_window() {
        let button = |name: &str| {
            let (group, text) = name.split_once('.').unwrap();
            matches!(group, "act" | "parts") || text.ends_with("_button")
        };
        for lang in Lang::ALL {
            // a name that is put in is cut to 24 columns
            for (name, text) in lang.each(|_| "x".repeat(24)) {
                let wide = letters::columns(&text);
                assert!(!button(name) || wide <= 52, "{name}: {text} takes {wide}");
            }
        }
    }

    /// One tone all through: 해요체, never 합니다체 beside it.
    #[test]
    fn korean_keeps_one_tone() {
        let mut other = Vec::new();
        for (name, ko) in all(Lang::Ko) {
            let mut ends = ko.split(['.', '?', '!', '\n', '·']).map(str::trim_end);
            if ends.any(|s| {
                ["니다", "니까", "십시오", "세요요"]
                    .iter()
                    .any(|e| s.ends_with(e))
            }) {
                other.push(format!("{name}: {ko}"));
            }
        }
        assert!(other.is_empty(), "{other:#?}");
    }
}
