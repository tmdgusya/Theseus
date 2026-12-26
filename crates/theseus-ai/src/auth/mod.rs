//! Who a request is made as.
//!
//! An [`Endpoint`](crate::Endpoint) says how its provider may be keyed; the [`Keyring`] turns that
//! into [`Access`] for one request. The rules are `spec/Connection.tla`: a stored credential owns
//! its provider, and the environment is read only when nothing is stored. [`machine`] is that
//! spec's request, [`store`] carries it out on `auth.json`, and [`sign_in`] is how credentials get
//! there.

pub(crate) mod aws;
mod gcp;
mod loopback;
mod machine;
mod proof;
mod sign_in;
mod store;
mod web;

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use theseus_lang::{Lang, Phrase};
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use crate::azure;
use crate::catalog::Provider;
use crate::error::AiError;
use crate::model::{Endpoint, Model};
use crate::types::ProviderId;
use machine::{Found, Held};
use sign_in::{Flow, Session};
pub use sign_in::{Question, SignInEvent};
use store::{Rejected, Store, Stored, StoredKey, Token};
use web::Web;

/// A credential's text. `Debug` never prints it, and it has no `Display`. It serializes, because
/// the credential store writes it to its private file.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Secret(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// How a provider may be keyed when nothing is stored for it.
#[derive(Clone, Debug, PartialEq)]
pub enum Auth {
    /// Local or ambient endpoints.
    None,
    /// Read the key at request time from the first of these variables that is set.
    Env(Vec<String>),
    /// Written in the user's catalog.
    Key(Secret),
    /// A bearer key from these variables, else AWS credentials (environment, then profile).
    Aws(Vec<String>),
    /// An API key from these variables, else Application Default Credentials.
    Gcp(Vec<String>),
}

/// What a request proves itself with. Each adapter puts a key where its protocol wants it.
#[derive(Clone, Debug, PartialEq)]
pub enum Credential {
    None,
    /// An API key.
    Key(Secret),
    /// An OAuth access token: always `authorization: Bearer`.
    Bearer(Secret),
    /// AWS keys, for a SigV4 signature.
    Aws {
        access_key: String,
        secret_key: Secret,
        session_token: Option<Secret>,
    },
}

/// An endpoint made ready for one request.
#[derive(Clone, Debug, PartialEq)]
pub struct Access {
    pub base_url: String,
    pub credential: Credential,
    /// Request headers from the catalog and the credential.
    pub headers: BTreeMap<String, String>,
    /// The provider's settings that are set (`GOOGLE_CLOUD_PROJECT`, ...).
    pub vars: BTreeMap<String, String>,
    /// Where the credential came from, for people: a variable's name, never its value.
    pub source: String,
}

/// Whether a provider can be called, without calling it. Nothing here is secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Requests will carry a credential from `source` (or need none). `stored`: it is in the
    /// credential store, not the environment or the catalog.
    Ready { source: Phrase, stored: bool },
    /// Signed in. The token is stale, and the next request renews it first.
    Stale,
    /// Signed in once, but only signing in again helps now.
    SignInAgain { why: Phrase },
    /// Nothing is stored, or a setting is missing beside it: these are the settings to set.
    /// `login`: signing in would do instead of the key.
    Missing { wants: Vec<String>, login: bool },
}

/// Reads one setting.
pub(crate) type Env = dyn Fn(&str) -> Option<String> + Send + Sync;

/// Finds the credential for each request, and keeps the stored ones.
pub struct Keyring {
    env: Arc<Env>,
    /// For the cloud providers' token exchanges, never for model requests.
    http: reqwest::Client,
    store: Store,
    web: Web,
    rejected: Rejected,
}

impl Default for Keyring {
    /// Reads the process's environment. All of these in a process know the sign-ins any of them
    /// was refused, so what a crew's request learns shows in [`Keyring::standing`] elsewhere.
    fn default() -> Self {
        static REJECTED: LazyLock<Rejected> = LazyLock::new(Rejected::default);
        Keyring {
            rejected: REJECTED.clone(),
            ..Keyring::with_env(|name| std::env::var(name).ok())
        }
    }
}

/// How often a refresh is tried when the provider could not be reached or was busy.
const REFRESH_TRIES: u32 = 3;

impl Keyring {
    /// A keyring that reads settings through `env`, so callers and tests choose the source. The
    /// credential store is where `env` puts the config directory: `$XDG_CONFIG_HOME/theseus`, else
    /// `$HOME/.config/theseus`.
    pub fn with_env(env: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Self {
        let dir = |name: &str| env(name).filter(|dir| !dir.is_empty()).map(PathBuf::from);
        let config = dir("XDG_CONFIG_HOME").or_else(|| Some(dir("HOME")?.join(".config")));
        Keyring {
            store: Store::new(config.map(|dir| dir.join("theseus").join("auth.json"))),
            env: Arc::new(env),
            http: reqwest::Client::new(),
            web: Web::new(),
            rejected: Rejected::default(),
        }
    }

    /// Reaches the sign-in endpoints on `origin` at `instead`: a test's local server.
    pub fn reach(mut self, origin: &str, instead: &str) -> Self {
        self.web.reach(origin, instead);
        self
    }

    fn var(&self, name: &str) -> Option<String> {
        (self.env)(name).filter(|value| !value.is_empty())
    }

    /// The first of these variables that is set.
    fn key(&self, names: &[String]) -> Option<(Credential, String)> {
        names
            .iter()
            .find_map(|name| Some((Credential::Key(Secret(self.var(name)?)), name.clone())))
    }

    /// Access for one request to `model`. Where a key or a sign-in is missing, the error names the
    /// command that connects the provider.
    pub async fn access(
        &self,
        model: &Model,
        cancel: &CancellationToken,
    ) -> Result<Access, AiError> {
        // A cloud login of the user's own that fails is mended where it was made.
        let theirs = match &model.endpoint.auth {
            Auth::Aws(_) => aws::present(&*self.env).is_some(),
            Auth::Gcp(_) => gcp::found(&*self.env),
            _ => false,
        };
        match self.find_access(model, cancel).await {
            Err(AiError::Auth { message }) if !theirs => Err(AiError::Auth {
                message: Phrase::with(|lang| {
                    lang.sign.connects(&message.is(lang), &model.provider)
                }),
            }),
            access => access,
        }
    }

    async fn find_access(
        &self,
        model: &Model,
        cancel: &CancellationToken,
    ) -> Result<Access, AiError> {
        let endpoint = &model.endpoint;
        let ambient = match &endpoint.auth {
            Auth::None | Auth::Key(_) => true,
            Auth::Env(names) => self.key(names).is_some(),
            // Their own modules say best what is missing.
            Auth::Aws(_) | Auth::Gcp(_) => true,
        };
        let none = BTreeMap::new();
        match self
            .find(&model.provider, endpoint, ambient, cancel)
            .await?
        {
            Some(Found::Key(StoredKey { key, vars })) => {
                let base_url = self.base_url(endpoint, &vars)?;
                let credential = Credential::Key(key);
                Ok(self.open(
                    endpoint,
                    base_url,
                    credential,
                    &vars,
                    Lang::En.sign.stored_key,
                ))
            }
            Some(Found::Token(token)) => {
                let base_url = self.base_url(endpoint, &none)?;
                flow(endpoint)?.check(&base_url, &token)?;
                let headers = flow(endpoint)?.request_headers(&token);
                let base_url = token.base_url.unwrap_or(base_url);
                let credential = Credential::Bearer(token.access);
                let mut access = self.open(
                    endpoint,
                    base_url,
                    credential,
                    &none,
                    Lang::En.sign.signed_in,
                );
                access.headers.extend(headers);
                Ok(access)
            }
            Some(Found::Ambient) => {
                let (credential, source) = self.ambient(endpoint, cancel).await?;
                let base_url = self.base_url(endpoint, &none)?;
                let mut access = self.open(endpoint, base_url, credential, &none, &source);
                if let (Auth::Gcp(_), Credential::Bearer(_)) = (&endpoint.auth, &access.credential)
                    && let Some(project) = gcp::quota_project(&*self.env)
                {
                    let header = access.headers.entry("x-goog-user-project".into());
                    header.or_insert(project);
                }
                Ok(access)
            }
            None => Err(match &endpoint.auth {
                Auth::Env(names) => unset(names),
                _ => unset(&[]),
            }),
        }
    }

    /// What the spec's request ends with. It runs in a task of its own, so that dropping or
    /// cancelling this one never interrupts an exchange: that would lose the new token.
    async fn find(
        &self,
        provider: &ProviderId,
        endpoint: &Endpoint,
        ambient: bool,
        cancel: &CancellationToken,
    ) -> Result<Option<Found<StoredKey, Token>>, AiError> {
        let provider = provider.0.clone();
        let (store, web, rejected) = (self.store.clone(), self.web.clone(), self.rejected.clone());
        // Both are only needed, and only fail, if a token has to be refreshed.
        let (flow, base_url) = (flow(endpoint), self.base_url(endpoint, &BTreeMap::new()));
        let quit = cancel.child_token();
        let _quit_when_dropped = quit.clone().drop_guard();
        let task = tokio::spawn(async move {
            let renew = async |stale: Token| {
                let (flow, base_url) = (flow.clone()?, base_url.clone()?);
                let fresh = refresh(flow, &web, &base_url, &stale).await;
                if matches!(fresh, Err(AiError::Auth { .. })) {
                    rejected.note(&provider, &stale);
                }
                fresh
            };
            store.find(&provider, ambient, renew, &quit).await
        });
        tokio::select! {
            biased;
            found = task => found.map_err(|_| {
                AiError::config(Phrase::of(|l| l.sign.unfinished))
            })?,
            _ = cancel.cancelled() => Err(AiError::Aborted),
        }
    }

    /// The credential where nothing is stored, and where it came from.
    async fn ambient(
        &self,
        endpoint: &Endpoint,
        cancel: &CancellationToken,
    ) -> Result<(Credential, String), AiError> {
        match &endpoint.auth {
            Auth::None => Ok((Credential::None, Lang::En.sign.no_key_needed.to_owned())),
            Auth::Key(key) => Ok((Credential::Key(key.clone()), "models.toml".to_owned())),
            Auth::Env(names) | Auth::Aws(names) | Auth::Gcp(names) => {
                match (self.key(names), &endpoint.auth) {
                    (Some(found), _) => Ok(found),
                    (None, Auth::Aws(_)) => aws::credentials(&*self.env, &self.http, cancel).await,
                    (None, Auth::Gcp(_)) => gcp::credentials(&*self.env, &self.http, cancel).await,
                    (None, _) => Err(unset(names)),
                }
            }
        }
    }

    fn open(
        &self,
        endpoint: &Endpoint,
        base_url: String,
        credential: Credential,
        stored: &BTreeMap<String, String>,
        source: &str,
    ) -> Access {
        let mut vars: BTreeMap<String, String> = endpoint
            .vars
            .iter()
            .filter_map(|name| Some((name.clone(), self.var(name)?)))
            .collect();
        // An adapter reads no files, so a region kept in an AWS profile reaches it as a setting.
        if let Auth::Aws(_) = &endpoint.auth
            && let Some(region) = aws::profile_region(&*self.env)
        {
            vars.insert("AWS_REGION".into(), region);
        }
        vars.extend(stored.clone());
        Access {
            base_url,
            credential,
            headers: endpoint.headers.clone(),
            vars,
            source: source.to_owned(),
        }
    }

    /// Whether `provider` has what a request needs, without reaching the network. Fails if the
    /// credential store cannot be read.
    pub fn standing(&self, provider: &Provider) -> Result<Standing, AiError> {
        let endpoint = &provider.endpoint;
        let held = self.store.get(&provider.id.0)?.into();
        let none = BTreeMap::new();
        let stored = match &held {
            Held::Key(StoredKey { vars, .. }) => vars,
            _ => &none,
        };
        let mut wants: Vec<String> = placeholders(&self.url_template(endpoint, stored))
            .filter(|name| !stored.contains_key(*name) && self.var(name).is_none())
            .map(str::to_owned)
            .collect();
        let ready = match held {
            Held::Key(_) => Some(Standing::Ready {
                source: Phrase::of(|l| l.sign.stored_key),
                stored: true,
            }),
            Held::OAuth { token, fresh } => {
                let sound = flow(endpoint)
                    .and_then(|flow| flow.check(&self.base_url(endpoint, &none)?, &token));
                Some(match sound {
                    Err(AiError::Auth { message } | AiError::Config { message }) => {
                        Standing::SignInAgain { why: message }
                    }
                    Err(error) => return Err(error),
                    Ok(()) if fresh => Standing::Ready {
                        source: Phrase::of(|l| l.sign.signed_in),
                        stored: true,
                    },
                    Ok(()) if self.rejected.has(&provider.id.0, &token) => Standing::SignInAgain {
                        why: Phrase::of(|l| l.sign.not_accepted),
                    },
                    Ok(()) => Standing::Stale,
                })
            }
            Held::Nothing => {
                let source = match &endpoint.auth {
                    Auth::None => Some(Phrase::of(|l| l.sign.no_key_needed)),
                    Auth::Key(_) => Some("models.toml".into()),
                    Auth::Env(names) | Auth::Aws(names) | Auth::Gcp(names) => {
                        let ambient = match &endpoint.auth {
                            Auth::Aws(_) => aws::present(&*self.env),
                            Auth::Gcp(_) => gcp::present(&*self.env),
                            _ => None,
                        };
                        let source = self.key(names).map(|(_, source)| source).or(ambient);
                        if source.is_none() {
                            wants.extend(names.first().cloned());
                        }
                        source.map(Phrase::from)
                    }
                };
                source.map(|source| Standing::Ready {
                    source,
                    stored: false,
                })
            }
        };
        Ok(match ready {
            Some(ready) if wants.is_empty() => ready,
            _ => Standing::Missing {
                wants,
                login: endpoint.login.is_some(),
            },
        })
    }

    /// The settings a key stored for `provider` now must bring with it: what its address needs and
    /// the environment does not say.
    pub fn settings(&self, provider: &Provider) -> Vec<String> {
        placeholders(&self.url_template(&provider.endpoint, &BTreeMap::new()))
            .filter(|name| self.var(name).is_none())
            .map(str::to_owned)
            .collect()
    }

    /// Signs in to `provider` and stores what comes of it, in place of what was stored. `events`
    /// gets what to show and ask. Cancelling, or closing `events`, stops it and stores nothing;
    /// once the provider has let the user in, the result is stored regardless.
    pub async fn sign_in(
        &self,
        provider: &Provider,
        events: UnboundedSender<SignInEvent>,
        cancel: &CancellationToken,
    ) -> Result<(), AiError> {
        let endpoint = &provider.endpoint;
        let flow = flow(endpoint)?;
        let session = Session {
            web: &self.web,
            events: &events,
            base_url: &self.base_url(endpoint, &BTreeMap::new())?,
            var: &|name| self.var(name),
        };
        let credential = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(AiError::Aborted),
            credential = flow.sign_in(&session) => credential?,
        };
        self.put(&provider.id, Some(credential), &CancellationToken::new())
            .await?;
        Ok(())
    }

    /// Stores an API key for `provider`, in place of what was stored. `vars` are settings that
    /// belong to the key, such as an account id; they win over the environment.
    pub async fn set_key(
        &self,
        provider: &ProviderId,
        key: Secret,
        vars: BTreeMap<String, String>,
        cancel: &CancellationToken,
    ) -> Result<(), AiError> {
        if key.expose().is_empty() {
            return Err(AiError::config(Phrase::of(|l| l.sign.empty_key)));
        }
        let stored = Stored::Key(StoredKey { key, vars });
        self.put(provider, Some(stored), cancel).await?;
        Ok(())
    }

    /// Removes what is stored for `provider`; requests then use the environment again. Says
    /// whether there was anything.
    pub async fn forget(
        &self,
        provider: &ProviderId,
        cancel: &CancellationToken,
    ) -> Result<bool, AiError> {
        if self.store.get(&provider.0)?.is_none() {
            return Ok(false);
        }
        self.put(provider, None, cancel).await
    }

    async fn put(
        &self,
        provider: &ProviderId,
        credential: Option<Stored>,
        cancel: &CancellationToken,
    ) -> Result<bool, AiError> {
        let lock = self.store.lock(cancel).await?;
        lock.put(&provider.0, credential).await
    }

    /// The endpoint's address, with its settings from `stored`, else the environment.
    fn base_url(
        &self,
        endpoint: &Endpoint,
        stored: &BTreeMap<String, String>,
    ) -> Result<String, AiError> {
        let var = |name: &str| stored.get(name).cloned().or_else(|| self.var(name));
        let mut url = self.url_template(endpoint, stored);
        let names: Vec<String> = placeholders(&url).map(str::to_owned).collect();
        for name in names {
            let Some(value) = var(&name) else {
                // The whole address would do as well.
                let whole = endpoint.base_url_env.iter();
                return Err(unset(&whole.chain([&name]).cloned().collect::<Vec<_>>()));
            };
            url = url.replace(&format!("{{{name}}}"), &value);
        }
        Ok(azure::api_root(&url).unwrap_or(url))
    }

    /// The base URL before its `{NAME}`s are filled in.
    fn url_template(&self, endpoint: &Endpoint, stored: &BTreeMap<String, String>) -> String {
        endpoint
            .base_url_env
            .as_deref()
            .and_then(|name| stored.get(name).cloned().or_else(|| self.var(name)))
            .unwrap_or_else(|| endpoint.base_url.clone())
    }
}

/// The sign-in that keys this endpoint.
fn flow(endpoint: &Endpoint) -> Result<&'static Flow, AiError> {
    let Some(login) = endpoint.login.as_deref() else {
        return Err(AiError::config(Phrase::of(|l| l.sign.no_sign_in)));
    };
    Flow::named(login).ok_or_else(|| AiError::config(format!("unknown sign-in `{login}`")))
}

/// Tries again only when the provider did not answer or was busy, never after a rejection.
async fn refresh(flow: &Flow, web: &Web, base_url: &str, stale: &Token) -> Result<Token, AiError> {
    let mut tries = 1;
    loop {
        match flow.refresh(web, base_url, stale).await {
            Err(error) if error.is_retryable() && tries < REFRESH_TRIES => {
                tokio::time::sleep(Duration::from_secs(1 << (tries - 1))).await;
                tries += 1;
            }
            result => return result,
        }
    }
}

/// The `{NAME}`s in a base URL.
fn placeholders(url: &str) -> impl Iterator<Item = &str> {
    url.split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}').map(|(name, _)| name))
}

fn unset(names: &[String]) -> AiError {
    let message = match names {
        [] => Phrase::of(|l| l.sign.nothing_stored).to_owned(),
        [name] => Phrase::of(|l| l.sign.unset(&name)),
        names => Phrase::of(|l| l.sign.none_set(&names.join(", "))),
    };
    AiError::Auth { message }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(base_url: &str, auth: Auth) -> Endpoint {
        Endpoint {
            base_url: base_url.into(),
            base_url_env: Some("BASE".into()),
            auth,
            login: None,
            vars: vec!["PROJECT".into(), "UNSET".into()],
            headers: BTreeMap::new(),
        }
    }

    async fn access(endpoint: Endpoint, env: &'static [(&str, &str)]) -> Result<Access, AiError> {
        let mut model = crate::MockApi::model();
        model.endpoint = endpoint;
        keyring(env).access(&model, &CancellationToken::new()).await
    }

    fn keyring(env: &'static [(&str, &str)]) -> Keyring {
        Keyring::with_env(move |name| {
            let (_, value) = env.iter().find(|(key, _)| *key == name)?;
            Some((*value).to_owned())
        })
    }

    #[tokio::test]
    async fn the_environment_is_read_at_request_time() {
        let keys = Auth::Env(vec!["FIRST".into(), "SECOND".into()]);
        let got = access(
            endpoint("https://{ACCOUNT}.example/{ACCOUNT}", keys.clone()),
            &[
                ("FIRST", ""),
                ("SECOND", "sk"),
                ("ACCOUNT", "a1"),
                ("PROJECT", "p"),
            ],
        )
        .await
        .unwrap();
        assert_eq!(got.base_url, "https://a1.example/a1");
        assert_eq!(got.credential, Credential::Key(Secret::new("sk")));
        assert_eq!(got.source, "SECOND");
        assert_eq!(got.vars, BTreeMap::from([("PROJECT".into(), "p".into())]));

        let got = access(endpoint("http://x", Auth::None), &[("BASE", "http://y")]).await;
        assert_eq!(got.unwrap().base_url, "http://y");

        for env in [&[("FIRST", "sk")][..], &[("ACCOUNT", "a1")]] {
            let got = access(endpoint("https://{ACCOUNT}.example", keys.clone()), env).await;
            assert!(matches!(got, Err(AiError::Auth { .. })), "{got:?}");
        }
    }

    #[test]
    fn standing_names_what_is_missing() {
        let provider = Provider {
            id: ProviderId("p".into()),
            name: "P".into(),
            endpoint: endpoint("https://{ACCOUNT}.example", Auth::Env(vec!["KEY".into()])),
        };
        assert_eq!(
            keyring(&[]).standing(&provider),
            Ok(Standing::Missing {
                wants: vec!["ACCOUNT".into(), "KEY".into()],
                login: false
            })
        );
        assert_eq!(
            keyring(&[("ACCOUNT", "a"), ("KEY", "k")]).standing(&provider),
            Ok(Standing::Ready {
                source: "KEY".into(),
                stored: false
            })
        );
        assert_eq!(
            keyring(&[("BASE", "https://proxy.example"), ("KEY", "k")]).standing(&provider),
            Ok(Standing::Ready {
                source: "KEY".into(),
                stored: false
            }),
            "a base URL of the user's own needs no account"
        );
    }

    #[test]
    fn a_key_brings_the_settings_its_address_needs() {
        let provider = Provider {
            id: ProviderId("p".into()),
            name: "P".into(),
            endpoint: endpoint("https://{ACCOUNT}.example", Auth::Env(vec!["KEY".into()])),
        };
        assert_eq!(keyring(&[("KEY", "k")]).settings(&provider), ["ACCOUNT"]);
        for env in [&[("ACCOUNT", "a")][..], &[("BASE", "https://x")]] {
            assert!(keyring(env).settings(&provider).is_empty(), "{env:?}");
        }
    }

    #[test]
    fn a_refused_sign_in_is_known_to_every_keyring_of_the_process() {
        let token = Token {
            access: Secret::new("a"),
            refresh: Secret::new("r"),
            expires: 0,
            issuer: "https://issuer.example".into(),
            base_url: None,
            extra: BTreeMap::new(),
        };
        Keyring::default().rejected.note("nobody", &token);
        assert!(Keyring::default().rejected.has("nobody", &token));
        assert!(!keyring(&[]).rejected.has("nobody", &token));
    }

    #[tokio::test]
    async fn secrets_never_print() {
        let e = endpoint("http://x", Auth::Key(Secret::new("sk-very-secret")));
        let printed = format!("{e:?} {:?}", access(e.clone(), &[]).await.unwrap());
        assert!(!printed.contains("sk-very-secret"), "{printed}");
    }
}
