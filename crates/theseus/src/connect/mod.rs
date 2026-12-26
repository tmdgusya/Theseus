//! Connecting models, for the bridge (`/models`, [`desk`]) and the command line (`theseus models`,
//! `model`, `login`, `logout`, [`cli`]) alike: the catalog with the user's `models.toml`, how each
//! provider stands, and naming the model of an alias.

pub mod cli;
pub mod desk;

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use theseus_ai::{
    Auth, CancellationToken, Catalog, Keyring, Model, Provider, ProviderId, Secret, SignInEvent,
    Standing,
};
use theseus_crew::{Reach, Unreachable};
use theseus_host::ledger::files;
use tokio::sync::mpsc::unbounded_channel;
use toml_edit::{DocumentMut, Item, Table, Value};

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
    Catalog(String),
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
    SignInAgain(String),
    /// The credential store cannot be read.
    Store(String),
}

impl fmt::Display for Lack {
    /// In two or three words.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Lack::Key => f.write_str("no key"),
            Lack::SignIn => f.write_str("not signed in"),
            Lack::Settings(names) => write!(f, "needs {}", names.join(", ")),
            Lack::SignInAgain(_) => f.write_str("sign in again"),
            Lack::Store(_) => f.write_str("auth.json unreadable"),
        }
    }
}

impl Trouble {
    /// In two or three words.
    pub fn words(&self) -> String {
        match self {
            Trouble::Catalog(_) => "models.toml unreadable".into(),
            Trouble::Unset { .. } => "no model".into(),
            Trouble::Unknown { .. } => "unknown model".into(),
            Trouble::Provider { lack, .. } => lack.to_string(),
        }
    }

    /// What is wrong, and what helps on the bridge.
    pub fn on_the_bridge(&self) -> String {
        match self {
            Trouble::Catalog(_) => self.to_string(),
            // `deep` and `fast` mean nothing to someone who has not seen /models
            Trouble::Unset { .. } => "no model is connected yet; /models connects one".into(),
            _ => format!("{self}; /models connects one"),
        }
    }

    /// What is wrong, and which command helps.
    pub fn on_the_command_line(&self) -> String {
        match self {
            Trouble::Catalog(_) => self.to_string(),
            Trouble::Unset { alias: name } | Trouble::Unknown { name } => {
                format!("{self}; {}", theseus_crew::remedy(name))
            }
            Trouble::Provider { id, .. } => format!("{self}; `theseus login {id}` connects it"),
        }
    }
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Trouble::Catalog(why) => f.write_str(why),
            Trouble::Unset { alias } => write!(f, "`{alias}` names no model yet"),
            Trouble::Unknown { name } => write!(f, "there is no model `{name}`"),
            Trouble::Provider {
                name,
                model,
                provider,
                lack,
                ..
            } => {
                if name != model {
                    write!(f, "`{name}` is {model}, and ")?;
                }
                match lack {
                    Lack::Key => write!(f, "{provider} has no key"),
                    Lack::SignIn => write!(f, "{provider} is not signed in"),
                    Lack::Settings(names) => write!(f, "{provider} needs {}", names.join(", ")),
                    Lack::SignInAgain(why) => write!(f, "{provider} wants a new sign-in: {why}"),
                    Lack::Store(why) => f.write_str(why),
                }
            }
        }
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
    fn text(&self) -> Result<String, String> {
        let Some(file) = &self.file else {
            return Ok(String::new());
        };
        match files::read_to_string(file) {
            Ok(text) => Ok(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(format!("{}: {e}", file.display())),
        }
    }

    /// `text` of the user's file as a catalog; a mistake is named with the file and the line.
    fn load(&self, text: &str) -> Result<Catalog, String> {
        let file = self.file.as_deref().unwrap_or(Path::new("models.toml"));
        Catalog::load_from(&file.display().to_string(), text).map_err(theseus_crew::flaw)
    }

    pub fn catalog(&self) -> Result<Arc<Catalog>, String> {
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
    pub fn standing(&self, provider: &Provider) -> Result<String, Lack> {
        match self.keyring.standing(provider) {
            Ok(Standing::Ready { source, .. }) => Ok(source),
            // The next request renews it first.
            Ok(Standing::Stale) => Ok("signed in".into()),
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
            Err(error) => Err(Lack::Store(error.to_string())),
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

    /// What a crew asks before it records anything; `words` says it for where the sovereign is.
    pub fn reach(self: &Arc<Self>, words: fn(&Trouble) -> String) -> Reach {
        let connector = self.clone();
        Arc::new(move |name| match connector.trouble(name) {
            None => Ok(()),
            Some(trouble) => Err(Unreachable {
                why: words(&trouble),
                unknown: !matches!(trouble, Trouble::Provider { .. }),
            }),
        })
    }

    /// Lets `alias` name `model` (`provider/id`), if its provider can be called right now. The
    /// first model for `deep` is `fast`'s too, while that names none. Returns the aliases set.
    pub fn set_alias(&self, alias: &str, model: &str) -> Result<Vec<String>, Box<Trouble>> {
        let catalog = |why: String| Box::new(Trouble::Catalog(why));
        if alias.is_empty() || alias.contains(['/', ':']) || alias.contains(char::is_whitespace) {
            return Err(catalog(format!("{alias:?} is no name for an alias")));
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
            .ok_or_else(|| catalog("no home directory: pass --catalog <file>".into()))?;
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
        replace(file, &new).map_err(|e| catalog(format!("{}: {e}", file.display())))?;
        Ok(set)
    }

    /// Signs in to `provider`; `show` gets what to show and ask.
    pub async fn sign_in(
        &self,
        provider: &Provider,
        cancel: &CancellationToken,
        mut show: impl FnMut(SignInEvent),
    ) -> Result<(), String> {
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
                    return done.map_err(|e| e.to_string());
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
    ) -> Result<(), String> {
        let settings: BTreeMap<String, String> = settings.into_iter().collect();
        let stored = self.keyring.set_key(provider, key, settings, cancel);
        stored.await.map_err(|e| e.to_string())
    }
}

/// USD per million tokens, in and out; `None` where the catalog has no price.
fn price(model: &Model) -> Option<(f64, f64)> {
    let (input, output) = (model.pricing.input, model.pricing.output);
    (input > 0.0 || output > 0.0).then_some((input, output))
}

fn provider<'a>(catalog: &'a Catalog, id: &str) -> Result<&'a Provider, String> {
    catalog
        .providers()
        .find(|provider| provider.id.0 == id)
        .ok_or_else(|| format!("there is no provider `{id}`; `theseus login` lists them"))
}

/// `text` with `aliases` naming `model`, and everything else in it as the user wrote it.
fn name_model(text: &str, aliases: &[String], model: &str) -> Result<String, String> {
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|_| "models.toml cannot be edited".to_owned())?;
    let table = doc
        .entry("aliases")
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .ok_or("models.toml: `aliases` is not a table")?;
    for alias in aliases {
        let mut value = Value::from(model);
        // A comment behind the old value stays behind the new one.
        if let Some(old) = table.get(alias).and_then(Item::as_value) {
            *value.decor_mut() = old.decor().clone();
        }
        match table.get_mut(alias) {
            Some(item) => *item = Item::Value(value),
            None => {
                table.insert(alias, Item::Value(value));
            }
        }
    }
    Ok(doc.to_string())
}

/// Puts `text` in `file`'s place at once. A new file is for the user alone, since it may come to
/// hold keys; one that exists keeps its mode, and a link to it stays a link.
pub(crate) fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    let (file, permissions) = match std::fs::canonicalize(file) {
        Ok(real) => {
            let permissions = std::fs::metadata(&real)?.permissions();
            (real, Some(permissions))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (file.to_path_buf(), None),
        Err(e) => return Err(e),
    };
    let dir = file
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let mut name = std::ffi::OsString::from(".");
    name.push(file.file_name().unwrap_or_default());
    name.push(format!(".{}.new", std::process::id()));
    let new = dir.join(name);
    let written = (|| {
        let mut out = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&new)?;
        out.write_all(text.as_bytes())?;
        if let Some(permissions) = permissions {
            out.set_permissions(permissions)?;
        }
        out.sync_all()?;
        std::fs::rename(&new, &file)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
        return written;
    }
    // The new file is in place. Where a directory cannot be synced, that is no failure.
    let _ = File::open(dir).and_then(|dir| dir.sync_all());
    Ok(())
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
        assert_eq!(unset.words(), "no model");
        assert_eq!(
            unset.on_the_bridge(),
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
        assert_eq!(lack("ollama"), Ok("no key needed".into()));
    }
}
