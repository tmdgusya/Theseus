//! `/language`: which language the bridge speaks, as the user set it. It is theirs and not a
//! project's, so it stands under `[bridge]` in their own configuration and nowhere else counts.
//! `auto`, which is also what holds when nothing is set, is the bridge's to work out
//! ([`theseus_tui`]).

use std::path::{Path, PathBuf};

use serde::Deserialize;
use theseus_lang::{Lang, Phrase, Setting};

use crate::config::{self, Config, LANGUAGES, Unedited, typed};
use crate::words::Wrong;

#[derive(Default)]
pub struct Speech {
    /// The user's configuration. `None`: this system has no place for one.
    file: Option<PathBuf>,
    set: Setting,
    /// What the bridge speaks now.
    pub spoken: Lang,
}

/// `[bridge] language`, as it is written.
#[derive(Deserialize)]
#[serde(try_from = "String")]
pub struct Named(Setting);

impl TryFrom<String> for Named {
    type Error = String;

    fn try_from(name: String) -> Result<Named, String> {
        Setting::parse(&name)
            .map(Named)
            .ok_or_else(|| LANGUAGES.to_owned())
    }
}

impl Speech {
    /// What `file`, which need not exist, says.
    pub fn open(file: Option<PathBuf>) -> Result<Speech, String> {
        let set = match &file {
            Some(file) => configured(file)?,
            None => Setting::Auto,
        };
        Ok(Speech {
            file,
            set,
            spoken: Lang::default(),
        })
    }

    pub fn setting(&self) -> Setting {
        self.set
    }

    /// From now on, and from the next start on too. It holds here also when it cannot be saved.
    pub fn set(&mut self, to: Setting) -> Phrase {
        self.set = to;
        let said = match to {
            Setting::Always(to) => Phrase::with(|lang| lang.speech.set_to(&to.name_in(lang))),
            Setting::Auto => Phrase::of(|l| l.speech.follows),
        };
        match self.save() {
            Ok(()) => said,
            Err(why) => {
                Phrase::with(|lang| lang.speech.not_saved(&said.is(lang), &why.why.is(lang)))
            }
        }
    }

    fn save(&self) -> Result<(), Wrong> {
        let file = self.file.as_deref();
        let file = file.ok_or_else(|| Phrase::of(|l| l.speech.no_config))?;
        let text = config::text(file).map_err(|e| unread(file, &e))?;
        let new = config::put(&text, "bridge", &["language"], self.set.as_str());
        let new = new.map_err(|e| match e {
            Unedited::NoTable => Phrase::of(|l| l.speech.not_a_table(&file.display())),
            Unedited::Broken(why) => unread(file, &why),
        })?;
        config::replace(file, &new).map_err(|e| Phrase::at(file.display(), e).into())
    }

    /// `/language`: what it is, why, and how to change it.
    pub fn told(&self) -> Phrase {
        Phrase::with(|lang| {
            let t = &lang.speech;
            let why = match self.set {
                Setting::Always(_) => t.because_set,
                Setting::Auto => t.because_words,
            };
            let mut out = vec![
                format!("{} {why}", t.is(&self.spoken.name_in(lang))),
                t.how.into(),
            ];
            out.extend(self.file.as_ref().map(|f| t.kept_in(&f.display())));
            out.join("\n")
        })
    }
}

fn unread(file: &Path, why: &dyn std::fmt::Display) -> Phrase {
    Phrase::of(|l| l.speech.cannot_edit(&file.display(), why))
}

fn configured(file: &Path) -> Result<Setting, String> {
    #[derive(Deserialize)]
    struct File {
        bridge: Option<Bridge>,
    }
    // what else stands there is read where it is used
    #[derive(Deserialize)]
    struct Bridge {
        language: Option<Named>,
    }
    let (file, _) = Config::alone(file).parse("bridge", typed::<File>)?;
    let named = file.bridge.and_then(|bridge| bridge.language);
    Ok(named.map_or(Setting::Auto, |Named(set)| set))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_kept_among_what_the_user_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("theseus/config.toml");
        let open = || Speech::open(Some(file.clone())).unwrap();
        assert_eq!(open().setting(), Setting::Auto);
        assert!(!file.exists(), "looking makes no file");
        let mut speech = open();
        speech.set(Setting::Always(Lang::Ko));
        assert_eq!(open().setting(), Setting::Always(Lang::Ko));

        let mine = "# mine\n[bridge] # how it is\nautonomy = \"auto\" # no questions\nlanguage = \"ko\"   # so\n\n[budget]\ndaily = { cost = 5.0 }\n";
        std::fs::write(&file, mine).unwrap();
        let mut speech = open();
        speech.set(Setting::Auto);
        let now = std::fs::read_to_string(&file).unwrap();
        assert_eq!(now, mine.replace("\"ko\"", "\"auto\""));
    }

    #[test]
    fn what_cannot_be_saved_holds_and_says_so() {
        let mut speech = Speech::default();
        let said = speech.set(Setting::Always(Lang::Ko));
        assert_eq!(speech.setting(), Setting::Always(Lang::Ko));
        for lang in Lang::ALL {
            assert!(said.is(lang).contains(lang.speech.no_config), "{said:?}");
        }
        // a file with a mistake in it is not written over
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        let mut speech = Speech::open(Some(file.clone())).unwrap();
        for bad in ["[bridge", "bridge = 1\n"] {
            std::fs::write(&file, bad).unwrap();
            let said = speech.set(Setting::Always(Lang::En));
            assert!(said.en().contains("config.toml"), "{said:?}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), bad);
        }
    }

    #[test]
    fn a_name_that_is_no_setting_is_told_with_those_that_are() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(&file, "[bridge]\nlanguage = \"tlh\"\n").unwrap();
        let why = Speech::open(Some(file)).err().unwrap();
        assert!(why.contains(LANGUAGES) && why.contains("line 2"), "{why}");
        for set in Setting::ALL {
            assert!(LANGUAGES.contains(set.as_str()), "{set}");
        }
    }
}
