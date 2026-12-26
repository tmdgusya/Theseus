//! What the engine tells the bridge about models: which there are, who serves them, and which the
//! crew's aliases name. Plain data, so the TUI knows nothing of catalogs or credentials.

use std::fmt;

use theseus_lang::Phrase;

/// Everything `/models` shows. The bridge hands over a new one whenever something in it changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roster {
    /// `deep` and `fast` first, then any others.
    pub aliases: Vec<Alias>,
    /// Those that can be called now first.
    pub providers: Vec<Provider>,
    pub models: Vec<Model>,
    /// The one model the bridge was given (`--model`): it answers whatever the aliases name.
    pub only: Option<Alias>,
    /// Why Theseus cannot answer now, and what helps.
    pub blocked: Option<Blocked>,
    /// What is wrong with the user's file of models, if it cannot be read: its path, the line and
    /// the reason. Nothing else here is known then, and nothing is written to the file.
    pub unread: Option<Phrase>,
}

/// Why Theseus cannot answer now, and what helps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocked {
    pub why: Phrase,
    /// It is that no model is connected yet, and nothing else.
    pub unset: bool,
}

/// Something else than that.
impl<T: Into<Phrase>> From<T> for Blocked {
    fn from(why: T) -> Blocked {
        Blocked {
            why: why.into(),
            unset: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alias {
    pub name: String,
    /// `provider/id`.
    pub model: Option<String>,
    /// Why it cannot be called now, in two or three words.
    pub trouble: Option<Phrase>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Provider {
    pub id: String,
    /// For people.
    pub name: String,
    /// It can be called now.
    pub ready: bool,
    /// How it stands, in a few words: where its credential comes from, or what is missing.
    pub standing: Phrase,
    /// It takes an API key.
    pub key: bool,
    /// It has a sign-in.
    pub sign_in: bool,
    /// The settings to ask for with a key.
    pub settings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// The provider's id.
    pub provider: String,
    /// The provider's own id for the model.
    pub id: String,
    pub name: String,
    pub context_window: u32,
    /// USD per million tokens, in and out. `None`: the catalog has no price.
    pub price: Option<(f64, f64)>,
}

/// Something typed that nobody else may see. `Debug` never prints it.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Hidden(String);

impl Hidden {
    pub fn new(text: impl Into<String>) -> Hidden {
        Hidden(text.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Hidden(***)")
    }
}

/// What is typed to narrow a list: a row stays if each word is somewhere in its id or its name,
/// whatever the case.
pub struct Filter {
    words: Vec<String>,
    /// The words side by side, as an id and as a name would have them.
    runs: [String; 2],
}

impl Filter {
    pub fn new(typed: &str) -> Filter {
        let typed = typed.to_lowercase();
        let words: Vec<String> = typed.split_whitespace().map(str::to_owned).collect();
        Filter {
            runs: [words.join("-"), words.join(" ")],
            words,
        }
    }

    /// `text` is a row's [`Provider::searched`] or [`Model::searched`].
    pub fn keeps(&self, text: &str) -> bool {
        self.words.iter().all(|word| text.contains(word.as_str()))
    }

    /// Whether the words stand in `text` side by side, as typed: "opus 5" is in `claude-opus-5-5`,
    /// and only scattered over `claude-opus-4-5`. Such rows belong first.
    pub fn exact(&self, text: &str) -> bool {
        self.runs.iter().any(|run| text.contains(run.as_str()))
    }
}

/// One text, with a break no word can span.
fn searched(id: &str, name: &str) -> String {
    format!("{id}\n{name}").to_lowercase()
}

impl Provider {
    pub fn searched(&self) -> String {
        searched(&self.id, &self.name)
    }
}

impl Model {
    pub fn searched(&self) -> String {
        searched(&self.id, &self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_side_by_side_are_told_from_scattered_ones() {
        let filter = Filter::new("Opus 5");
        for (id, exact) in [
            ("claude-opus-5-5", true),
            ("claude-opus-4-5", false),
            ("anthropic/claude opus 5", true),
        ] {
            assert!(filter.keeps(id), "{id}");
            assert_eq!(filter.exact(id), exact, "{id}");
        }
        assert!(Filter::new("").exact("anything"));
    }
}
