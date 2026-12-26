//! One sentence in every language of the bridge.

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::io;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::texts::Os;
use crate::{Lang, Texts};

/// A sentence in every language. In a record it is a map by language code, or a plain text where
/// all of them say the same, as names and the words of other programs do; so a record from before
/// there were languages reads as one.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Phrase([String; Lang::ALL.len()]);

impl Phrase {
    /// What `say` makes of the texts of each language.
    pub fn of<T: Into<String>>(say: impl Fn(&'static Texts) -> T) -> Phrase {
        Phrase(Lang::ALL.map(|lang| say(lang.texts()).into()))
    }

    /// The same with the language itself, for what is put together of several.
    pub fn with<T: Into<String>>(say: impl Fn(Lang) -> T) -> Phrase {
        Phrase(Lang::ALL.map(|lang| say(lang).into()))
    }

    /// The same for what may fail while it is put together.
    pub fn try_with<T: Into<String>, E>(say: impl Fn(Lang) -> Result<T, E>) -> Result<Phrase, E> {
        let mut said = Phrase::default();
        for lang in Lang::ALL {
            said.0[lang as usize] = say(lang)?.into();
        }
        Ok(said)
    }

    /// What is wrong with a file or a folder, after its name.
    pub fn at(path: impl Display, why: impl Into<Phrase>) -> Phrase {
        let why = why.into();
        Phrase::with(|lang| format!("{path}: {}", why.is(lang)))
    }

    pub fn is(&self, lang: Lang) -> &str {
        &self.0[lang as usize]
    }

    /// In English: for logs, the command line and models.
    pub fn en(&self) -> &str {
        self.is(Lang::En)
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(String::is_empty)
    }

    /// Every language says the same.
    fn is_plain(&self) -> bool {
        self.0.iter().all(|s| *s == self.0[0])
    }

    /// As a record keeps it beside its English text. `None`: that says it all.
    pub fn record(&self) -> Option<String> {
        (!self.is_plain()).then(|| serde_json::to_string(self).unwrap_or_default())
    }

    /// Back from a record: its English text, and what [`Phrase::record`] made of the phrase.
    pub fn recorded(text: String, record: Option<&str>) -> Phrase {
        let all = record.and_then(|r| serde_json::from_str(r).ok());
        all.unwrap_or_else(|| text.into())
    }
}

impl From<String> for Phrase {
    fn from(text: String) -> Phrase {
        Phrase(std::array::from_fn(|_| text.clone()))
    }
}

impl From<&String> for Phrase {
    fn from(text: &String) -> Phrase {
        text.as_str().into()
    }
}

impl From<&str> for Phrase {
    fn from(text: &str) -> Phrase {
        text.to_owned().into()
    }
}

/// A phrase on its way through an [`io::Error`], which a log or a script reads in English.
#[derive(Debug)]
struct Told(Phrase);

impl Display for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.en())
    }
}

impl std::error::Error for Told {}

impl From<Phrase> for io::Error {
    fn from(why: Phrase) -> io::Error {
        io::Error::other(Told(why))
    }
}

/// What the operating system says most often is told in words; the rest as it says it.
impl From<io::Error> for Phrase {
    fn from(e: io::Error) -> Phrase {
        let e = match e.downcast::<Told>() {
            Ok(Told(why)) => return why,
            Err(e) => e,
        };
        let said: fn(&Os) -> &'static str = match e.kind() {
            // somebody put it into words already
            _ if e.raw_os_error().is_none() => return e.to_string().into(),
            io::ErrorKind::NotFound => |t| t.not_found,
            io::ErrorKind::PermissionDenied => |t| t.denied,
            io::ErrorKind::AlreadyExists => |t| t.exists,
            io::ErrorKind::StorageFull => |t| t.full,
            io::ErrorKind::ReadOnlyFilesystem => |t| t.read_only,
            io::ErrorKind::IsADirectory => |t| t.is_folder,
            io::ErrorKind::NotADirectory => |t| t.no_folder,
            _ => return e.to_string().into(),
        };
        Phrase::of(|l| said(&l.os))
    }
}

impl Serialize for Phrase {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        if self.is_plain() {
            return to.serialize_str(self.en());
        }
        to.collect_map(Lang::ALL.map(|lang| (lang.code(), self.is(lang))))
    }
}

impl<'de> Deserialize<'de> for Phrase {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Phrase, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Kept {
            Plain(String),
            Each(BTreeMap<String, String>),
        }
        Ok(match Kept::deserialize(from)? {
            Kept::Plain(text) => text.into(),
            // one that a later Theseus wrote, or that knew fewer languages, still reads
            Kept::Each(all) => {
                let english = all.get("en").or_else(|| all.values().next());
                let english = english.cloned().unwrap_or_default();
                let say = |lang: Lang| all.get(lang.code()).unwrap_or(&english).clone();
                Phrase(Lang::ALL.map(say))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_reads_in_every_language_and_so_does_one_from_before() {
        let both = Phrase::with(|lang| lang.code());
        let kept = serde_json::to_string(&both).unwrap();
        assert_eq!(kept, r#"{"en":"en","ko":"ko"}"#);
        assert_eq!(serde_json::from_str::<Phrase>(&kept).unwrap(), both);
        assert_eq!(
            Phrase::recorded("en".into(), both.record().as_deref()),
            both
        );

        let gone = std::fs::read("no/such/file").unwrap_err();
        let gone = Phrase::at("no/such/file", gone);
        for lang in Lang::ALL {
            assert_eq!(
                gone.is(lang),
                format!("no/such/file: {}", lang.os.not_found)
            );
        }

        let plain = Phrase::from("main");
        assert_eq!(serde_json::to_string(&plain).unwrap(), r#""main""#);
        assert_eq!(plain.record(), None);
        assert_eq!(Phrase::recorded("main".into(), None), plain);

        let fewer: Phrase = serde_json::from_str(r#"{"en":"Start"}"#).unwrap();
        assert_eq!(fewer.is(Lang::Ko), "Start");
    }
}
