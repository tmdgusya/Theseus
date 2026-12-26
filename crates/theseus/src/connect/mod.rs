//! Connecting models, for the bridge (`/models`, [`desk`]) and the command line (`theseus models`,
//! `model`, `login`, `logout`, [`cli`]) alike: the catalog with the user's `models.toml`, how each
//! provider stands, and naming the model of an alias.

pub mod cli;
pub mod desk;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use theseus_ai::{
    Auth, CancellationToken, Catalog, Keyring, Model, Provider, ProviderId, Secret, SignInEvent,
    Standing,
};
use theseus_crew::{Reach, Unreachable};
use theseus_lang::Phrase;
use tokio::sync::mpsc::unbounded_channel;

use crate::config::{self, Unedited, put, replace};
use crate::lock;

/// The aliases the crew's roles ask for.
pub const ALIASES: [&str; 2] = ["deep", "fast"];

/// The user's catalog and credentials.
pub struct Connector {
    /// `models.toml`. `None`: this system has no config directory.
    file: Option<PathBuf>,
    keyring: Keyring,
    /// The catalog last built, and the text it was built from.
    built: Mutex<Option<(String, Arc<Catalog>)>>,
}

/// Why a model cannot be called now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// `models.toml` cannot be read, or not changed as asked.
    Catalog(Phrase),
    /// The alias names no model.
    Unset { alias: String },
    /// Neither an alias nor a model of the catalog.
    Unknown { name: String },
    /// The provider of the model has no credential that would do.
    Provider {
        /// What was asked for, and the model that is.
        name: String,
        model: String,
        id: ProviderId,
        provider: String,
        lack: Lack,
    },
}

/// What a provider lacks to be called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lack {
    Key,
    SignIn,
    Settings(Vec<String>),
    /// Signed in once, but only signing in again helps.
    SignInAgain(Phrase),
    /// The credential store cannot be read.
    Store(Phrase),
}

impl Lack {
    /// In two or three words.
    pub fn words(&self) -> Phrase {
        Phrase::of(|l| match self {
            Lack::Key => l.connect.no_key.to_owned(),
            Lack::SignIn => l.connect.not_signed_in.to_owned(),
            Lack::Settings(names) => l.connect.needs(&names.join(", ")),
            Lack::SignInAgain(_) => l.connect.sign_in_again.to_owned(),
            Lack::Store(_) => l.connect.store_unreadable.to_owned(),
        })
    }
}

impl Trouble {
    /// In two or three words.
    pub fn words(&self) -> Phrase {
        match self {
            Trouble::Catalog(_) => Phrase::of(|l| l.connect.file_unreadable),
            Trouble::Unset { .. } => Phrase::of(|l| l.connect.no_model),
            Trouble::Unknown { .. } => Phrase::of(|l| l.connect.unknown_model),
            Trouble::Provider { lack, .. } => lack.words(),
        }
    }

    /// What is wrong, and what helps on the bridge.
    pub fn on_the_bridge(&self) -> Phrase {
        match self {
            Trouble::Catalog(why) => why.clone(),
            // `deep` and `fast` mean nothing to someone who has not seen /models
            Trouble::Unset { .. } => Phrase::of(|l| l.connect.none_yet),
            _ => {
                let why = self.said();
                Phrase::with(|lang| lang.connect.connects(&why.is(lang)))
            }
        }
    }

    /// What is wrong, and which command helps.
    pub fn on_the_command_line(&self) -> Phrase {
        self.with_command().into()
    }

    fn with_command(&self) -> String {
        match self {
            Trouble::Catalog(_) => self.to_string(),
            Trouble::Unset { alias: name } | Trouble::Unknown { name } => {
                format!("{self}; {}", theseus_crew::remedy(name))
            }
            Trouble::Provider { id, .. } => format!("{self}; `theseus login {id}` connects it"),
        }
    }
}

impl Trouble {
    /// What is wrong.
    pub fn said(&self) -> Phrase {
        Phrase::with(|lang| {
            let t = &lang.connect;
            match self {
                Trouble::Catalog(why) => why.is(lang).to_owned(),
                Trouble::Unset { alias } => t.names_none(alias),
                Trouble::Unknown { name } => t.no_such(name),
                Trouble::Provider {
                    name,
                    model,
                    provider,
                    lack,
                    ..
                } => {
                    let why = match lack {
                        Lack::Key => t.has_no_key(provider),
                        Lack::SignIn => t.is_not_signed_in(provider),
                        Lack::Settings(names) => t.it_needs(provider, &names.join(", ")),
                        Lack::SignInAgain(why) => t.new_sign_in(provider, &why.is(lang)),
                        Lack::Store(why) => why.is(lang).to_owned(),
                    };
                    match name == model {
                        true => why,
                        false => t.is_and(name, model, &why),
                    }
                }
            }
        })
    }
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.said().en())
    }
}

/// A provider takes an API key.
fn takes_key(provider: &Provider) -> bool {
    match &provider.endpoint.auth {
        Auth::None => false,
        Auth::Key(_) => true,
        Auth::Env(names) | Auth::Aws(names) | Auth::Gcp(names) => !names.is_empty(),
    }
}

impl Connector {
    /// The user's own: `catalog` (`--catalog`) or the default `models.toml`, the environment, and
    /// the credential store.
    pub fn new(catalog: Option<&Path>) -> Connector {
        Connector::with(theseus_crew::catalog_path(catalog), Keyring::default())
    }

    pub fn with(file: Option<PathBuf>, keyring: Keyring) -> Connector {
        Connector {
            file,
            keyring,
            built: Mutex::default(),
        }
    }

    /// The user's `models.toml`; empty where there is none yet.
    fn text(&self) -> Result<String, Phrase> {
        let Some(file) = &self.file else {
            return Ok(String::new());
        };
        config::text(file).map_err(|e| Phrase::at(file.display(), e))
    }

    /// `text` of the user's file as a catalog; a mistake is named with the file and the line.
    fn load(&self, text: &str) -> Result<Catalog, Phrase> {
        let file = self.file.as_deref().unwrap_or(Path::new("models.toml"));
        Catalog::load_from(&file.display().to_string(), text).map_err(theseus_crew::flaw)
    }

    pub fn catalog(&self) -> Result<Arc<Catalog>, Phrase> {
        let text = self.text()?;
        let mut built = lock(&self.built);
        if let Some((from, catalog)) = &*built
            && *from == text
        {
            return Ok(catalog.clone());
        }
        let catalog = Arc::new(self.load(&text)?);
        *built = Some((text, catalog.clone()));
        Ok(catalog)
    }

    /// Where the credential of `provider` comes from, if it can be called now.
    pub fn standing(&self, provider: &Provider) -> Result<Phrase, Lack> {
        match self.keyring.standing(provider) {
            Ok(Standing::Ready { source, .. }) => Ok(source),
            // The next request renews it first.
            Ok(Standing::Stale) => Ok(Phrase::of(|l| l.sign.signed_in)),
            Ok(Standing::SignInAgain { why }) => Err(Lack::SignInAgain(why)),
            Ok(Standing::Missing { wants, login }) => Err(match &provider.endpoint.auth {
                Auth::Env(names) | Auth::Aws(names) | Auth::Gcp(names)
                    if names.first().is_some_and(|key| wants.contains(key)) =>
                {
                    Lack::Key
                }
                _ if !wants.is_empty() => Lack::Settings(wants),
                _ if login => Lack::SignIn,
                _ => Lack::Key,
            }),
            Err(error) => Err(Lack::Store(Phrase::with(|lang| error.said(lang)))),
        }
    }

    /// Why `name` (an alias, or `provider/id`) cannot be called now.
    pub fn trouble(&self, name: &str) -> Option<Trouble> {
        let catalog = match self.catalog() {
            Ok(catalog) => catalog,
            Err(why) => return Some(Trouble::Catalog(why)),
        };
        let Ok(model) = catalog.resolve(name) else {
            return Some(if name.contains('/') {
                Trouble::Unknown { name: name.into() }
            } else {
                Trouble::Unset { alias: name.into() }
            });
        };
        let provider = provider(&catalog, &model.provider.0).ok()?;
        let lack = self.standing(provider).err()?;
        Some(Trouble::Provider {
            name: name.into(),
            model: format!("{}/{}", model.provider, model.id),
            id: provider.id.clone(),
            provider: provider.name.clone(),
            lack,
        })
    }

    /// What a crew asks before it records anything, told for the bridge or for the command line,
    /// wherever the sovereign is.
    pub fn reach(self: &Arc<Self>, on_the_bridge: bool) -> Reach {
        let connector = self.clone();
        Arc::new(move |name| match connector.trouble(name) {
            None => Ok(()),
            Some(trouble) => Err(Unreachable {
                why: match on_the_bridge {
                    true => trouble.on_the_bridge(),
                    false => trouble.on_the_command_line(),
                },
                unknown: !matches!(trouble, Trouble::Provider { .. }),
                // the command line names the alias instead
                none: on_the_bridge && matches!(trouble, Trouble::Unset { .. }),
            }),
        })
    }

    /// Lets `alias` name `model` (`provider/id`), if its provider can be called right now. The
    /// first model for `deep` is `fast`'s too, while that names none. Returns the aliases set.
    pub fn set_alias(&self, alias: &str, model: &str) -> Result<Vec<String>, Box<Trouble>> {
        let catalog = |why: Phrase| Box::new(Trouble::Catalog(why));
        if alias.is_empty() || alias.contains(['/', ':']) || alias.contains(char::is_whitespace) {
            return Err(catalog(Phrase::of(|l| l.connect.no_alias(&alias))));
        }
        // An alias of an alias would name nothing.
        if !model.contains('/') {
            let name = model.to_owned();
            return Err(Box::new(Trouble::Unknown { name }));
        }
        if let Some(trouble) = self.trouble(model) {
            return Err(Box::new(trouble));
        }
        let file = self
            .file
            .as_deref()
            .ok_or_else(|| catalog(Phrase::of(|l| l.connect.no_place)))?;
        let text = self.text().map_err(catalog)?;
        let known = self.load(&text).map_err(catalog)?;
        let [deep, fast] = ALIASES;
        let mut set = vec![alias.to_owned()];
        if alias == deep && !ALIASES.iter().any(|a| known.aliases().contains_key(*a)) {
            set.push(fast.to_owned());
        }
        let new = name_model(&text, &set, model).map_err(catalog)?;
        // Never leave a catalog behind that does not load.
        self.load(&new).map_err(catalog)?;
        replace(file, &new).map_err(|e| catalog(Phrase::at(file.display(), e)))?;
        Ok(set)
    }

    /// Signs in to `provider`; `show` gets what to show and ask.
    pub async fn sign_in(
        &self,
        provider: &Provider,
        cancel: &CancellationToken,
        mut show: impl FnMut(SignInEvent),
    ) -> Result<(), Phrase> {
        let (events, mut shown) = unbounded_channel();
        let signing_in = self.keyring.sign_in(provider, events, cancel);
        tokio::pin!(signing_in);
        loop {
            tokio::select! {
                biased;
                Some(event) = shown.recv() => show(event),
                done = &mut signing_in => {
                    while let Ok(event) = shown.try_recv() {
                        show(event);
                    }
                    return done.map_err(|e| Phrase::with(|lang| e.said(lang)));
                }
            }
        }
    }

    /// Stores a key for `provider`, with the settings that belong to it.
    pub async fn store_key(
        &self,
        provider: &ProviderId,
        key: Secret,
        settings: Vec<(String, String)>,
        cancel: &CancellationToken,
    ) -> Result<(), Phrase> {
        let settings: BTreeMap<String, String> = settings.into_iter().collect();
        let stored = self.keyring.set_key(provider, key, settings, cancel);
        let stored = stored.await;
        stored.map_err(|e| Phrase::with(|lang| e.said(lang)))
    }
}

/// USD per million tokens, in and out; `None` where the catalog has no price.
fn price(model: &Model) -> Option<(f64, f64)> {
    let (input, output) = (model.pricing.input, model.pricing.output);
    (input > 0.0 || output > 0.0).then_some((input, output))
}

/// How a provider stands that can be called, by where its credential comes from.
fn ready(source: &Phrase) -> Phrase {
    Phrase::with(|lang| lang.connect.ready(&source.is(lang)))
}

fn provider<'a>(catalog: &'a Catalog, id: &str) -> Result<&'a Provider, Phrase> {
    catalog
        .providers()
        .find(|provider| provider.id.0 == id)
        .ok_or_else(|| Phrase::of(|l| l.connect.no_provider(&id)))
}

/// `text` with `aliases` naming `model`, and everything else in it as the user wrote it.
fn name_model(text: &str, aliases: &[String], model: &str) -> Result<String, Phrase> {
    let keys: Vec<&str> = aliases.iter().map(String::as_str).collect();
    put(text, "aliases", &keys, model).map_err(|e| match e {
        Unedited::Broken(_) => Phrase::of(|l| l.connect.cannot_edit),
        Unedited::NoTable => Phrase::of(|l| l.connect.no_table),
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    const OPUS: &str = "anthropic/claude-opus-5-5";
    const HAIKU: &str = "anthropic/claude-haiku-4-5";

    /// A connector on `dir/models.toml`, with these settings for an environment.
    fn connector(dir: &Path, env: &'static [(&str, &str)]) -> Connector {
        let home = dir.display().to_string();
        let keyring = Keyring::with_env(move |name| {
            if name == "HOME" {
                return Some(home.clone());
            }
            let (_, value) = env.iter().find(|(key, _)| *key == name)?;
            Some((*value).to_owned())
        });
        Connector::with(Some(dir.join("models.toml")), keyring)
    }

    const KEYED: &[(&str, &str)] = &[("ANTHROPIC_API_KEY", "k")];

    #[test]
    fn an_edit_keeps_the_users_comments_and_layout() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("models.toml");
        let before = "# my models\n[aliases]   # who does what\nfast = \"anthropic/claude-opus-5-5\" # quick\n\n[providers.local]\napi  = 'openai-completions'\nbase_url = \"http://localhost:1/v1\"\n";
        std::fs::write(&file, before).unwrap();
        let c = connector(dir.path(), KEYED);
        assert_eq!(c.set_alias("fast", HAIKU).unwrap(), ["fast"]);
        let after = std::fs::read_to_string(&file).unwrap();
        assert_eq!(after, before.replace(OPUS, HAIKU));
        // `fast` names a model already, so the first `deep` leaves it alone.
        assert_eq!(c.set_alias("deep", OPUS).unwrap(), ["deep"]);
        let catalog = c.catalog().unwrap();
        assert_eq!(catalog.aliases()["deep"], OPUS);
        assert_eq!(catalog.aliases()["fast"], HAIKU);
    }

    #[test]
    fn a_new_file_is_private_and_an_old_one_keeps_its_mode_and_its_link() {
        let dir = tempfile::tempdir().unwrap();
        let c = connector(dir.path(), KEYED);
        let mode = |file: &Path| std::fs::metadata(file).unwrap().permissions().mode() & 0o777;
        let file = dir.path().join("models.toml");
        assert_eq!(c.set_alias("deep", OPUS).unwrap(), ["deep", "fast"]);
        assert_eq!(mode(&file), 0o600);

        let real = dir.path().join("dotfiles.toml");
        std::fs::rename(&file, &real).unwrap();
        std::fs::set_permissions(&real, PermissionsExt::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&real, &file).unwrap();
        c.set_alias("deep", HAIKU).unwrap();
        assert_eq!(mode(&real), 0o640);
        assert!(file.symlink_metadata().unwrap().is_symlink());
        assert!(std::fs::read_to_string(&real).unwrap().contains(HAIKU));
        let left = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(left, 2, "nothing half-written is left behind");
    }

    #[test]
    fn an_alias_is_only_set_to_a_model_that_can_be_called_now() {
        let dir = tempfile::tempdir().unwrap();
        let c = connector(dir.path(), &[]);
        let why = c.set_alias("deep", OPUS).unwrap_err();
        assert_eq!(why.to_string(), "Anthropic has no key");
        for unknown in ["anthropic/none", "deep"] {
            let why = c.set_alias("deep", unknown).unwrap_err();
            assert!(matches!(*why, Trouble::Unknown { .. }), "{why}");
        }
        assert!(!dir.path().join("models.toml").exists());
        // A file that does not load is not written over.
        let file = dir.path().join("models.toml");
        for (bad, line) in [
            ("[aliases\n", 1),
            ("[aliases]\ndeep = [\"fake/voice\"]\n", 2),
            ("[aliases]\ndeep = \"fake/voice\"\n", 2),
        ] {
            std::fs::write(&file, bad).unwrap();
            let c = connector(dir.path(), KEYED);
            let why = c.set_alias("deep", OPUS).unwrap_err().to_string();
            let place = format!("{}, line {line}, column ", file.display());
            assert!(why.starts_with(&place), "{why}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), bad);
        }
    }

    #[test]
    fn trouble_says_what_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let c = connector(dir.path(), &[("CLOUDFLARE_API_KEY", "k")]);
        let unset = c.trouble("deep").unwrap();
        assert_eq!(unset.words().en(), "no model");
        assert_eq!(
            unset.on_the_bridge().en(),
            "no model is connected yet; /models connects one"
        );
        let lack = |id: &str| {
            let catalog = c.catalog().unwrap();
            c.standing(provider(&catalog, id).unwrap())
        };
        assert_eq!(lack("anthropic"), Err(Lack::Key));
        assert_eq!(lack("openai-codex"), Err(Lack::SignIn));
        assert_eq!(
            lack("cloudflare-workers-ai"),
            Err(Lack::Settings(vec!["CLOUDFLARE_ACCOUNT_ID".into()]))
        );
        assert_eq!(lack("ollama").unwrap().en(), "no key needed");
    }
}
