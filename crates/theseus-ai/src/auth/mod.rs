//! Who a request is made as.
//!
//! An [`Endpoint`](crate::Endpoint) says how its provider may be keyed; the [`Keyring`] turns that
//! into [`Access`] for one request. The rules are `spec/Connection.tla`: a stored credential owns
//! its provider, and the environment is read only when nothing is stored.

pub(crate) mod aws;
mod gcp;

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::azure;
use crate::error::AiError;
use crate::model::{Endpoint, Model};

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
    /// Requests will carry a credential from `source` (or need none).
    Ready { source: String },
    /// These settings are missing. `login`: signing in would do as well.
    Missing { wants: Vec<String>, login: bool },
}

/// Reads one setting.
pub(crate) type Env = dyn Fn(&str) -> Option<String> + Send + Sync;

/// Finds the credential for each request.
pub struct Keyring {
    env: Arc<Env>,
    /// For token exchanges, never for model requests.
    http: reqwest::Client,
}

impl Default for Keyring {
    fn default() -> Self {
        Keyring::with_env(|name| std::env::var(name).ok())
    }
}

impl Keyring {
    /// A keyring that reads settings through `env`, so callers and tests choose the source.
    pub fn with_env(env: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Self {
        Keyring {
            env: Arc::new(env),
            http: reqwest::Client::new(),
        }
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

    /// Access for one request to `model`.
    pub async fn access(
        &self,
        model: &Model,
        cancel: &CancellationToken,
    ) -> Result<Access, AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Aborted);
        }
        let endpoint = &model.endpoint;
        let (credential, source) = match &endpoint.auth {
            Auth::None => (Credential::None, "no key needed".to_owned()),
            Auth::Key(key) => (Credential::Key(key.clone()), "models.toml".to_owned()),
            Auth::Env(names) | Auth::Aws(names) | Auth::Gcp(names) => {
                match (self.key(names), &endpoint.auth) {
                    (Some(found), _) => found,
                    (None, Auth::Aws(_)) => {
                        aws::credentials(&*self.env, &self.http, cancel).await?
                    }
                    (None, Auth::Gcp(_)) => {
                        gcp::credentials(&*self.env, &self.http, cancel).await?
                    }
                    (None, _) => return Err(unset(names)),
                }
            }
        };
        let mut headers = endpoint.headers.clone();
        if matches!(
            (&endpoint.auth, &credential),
            (Auth::Gcp(_), Credential::Bearer(_))
        ) && let Some(project) = gcp::quota_project(&*self.env)
        {
            headers
                .entry("x-goog-user-project".into())
                .or_insert(project);
        }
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
        Ok(Access {
            base_url: self.base_url(endpoint)?,
            credential,
            headers,
            vars,
            source,
        })
    }

    /// Whether `endpoint` has what a request needs, without reaching the network.
    pub fn standing(&self, endpoint: &Endpoint) -> Standing {
        let mut wants: Vec<String> = placeholders(&self.url_template(endpoint))
            .filter(|name| self.var(name).is_none())
            .map(str::to_owned)
            .collect();
        let source = match &endpoint.auth {
            Auth::None => "no key needed".to_owned(),
            Auth::Key(_) => "models.toml".to_owned(),
            Auth::Env(names) | Auth::Aws(names) | Auth::Gcp(names) => {
                let ambient = match &endpoint.auth {
                    Auth::Aws(_) => aws::present(&*self.env),
                    Auth::Gcp(_) => gcp::present(&*self.env),
                    _ => None,
                };
                match self.key(names).map(|(_, source)| source).or(ambient) {
                    Some(source) => source,
                    None => {
                        wants.extend(names.first().cloned());
                        String::new()
                    }
                }
            }
        };
        if wants.is_empty() && !source.is_empty() {
            Standing::Ready { source }
        } else {
            Standing::Missing {
                wants,
                login: endpoint.login.is_some(),
            }
        }
    }

    fn base_url(&self, endpoint: &Endpoint) -> Result<String, AiError> {
        let mut url = self.url_template(endpoint);
        let names: Vec<String> = placeholders(&url).map(str::to_owned).collect();
        for name in names {
            let Some(value) = self.var(&name) else {
                let whole = endpoint.base_url_env.iter();
                let unread = whole.filter(|name| self.var(name).is_none());
                return Err(unset(&unread.chain([&name]).cloned().collect::<Vec<_>>()));
            };
            url = url.replace(&format!("{{{name}}}"), &value);
        }
        Ok(azure::api_root(&url).unwrap_or(url))
    }

    /// The base URL before its `{NAME}`s are filled in.
    fn url_template(&self, endpoint: &Endpoint) -> String {
        endpoint
            .base_url_env
            .as_deref()
            .and_then(|name| self.var(name))
            .unwrap_or_else(|| endpoint.base_url.clone())
    }
}

/// The `{NAME}`s in a base URL.
fn placeholders(url: &str) -> impl Iterator<Item = &str> {
    url.split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}').map(|(name, _)| name))
}

fn unset(names: &[String]) -> AiError {
    AiError::Auth {
        message: match names {
            [] => "no key is set, and this provider takes none from the environment".into(),
            [name] => format!("environment variable {name} is not set"),
            names => format!(
                "none of the environment variables {} is set",
                names.join(", ")
            ),
        },
    }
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
        let e = endpoint("https://{ACCOUNT}.example", Auth::Env(vec!["KEY".into()]));
        assert_eq!(
            keyring(&[]).standing(&e),
            Standing::Missing {
                wants: vec!["ACCOUNT".into(), "KEY".into()],
                login: false
            }
        );
        assert_eq!(
            keyring(&[("ACCOUNT", "a"), ("KEY", "k")]).standing(&e),
            Standing::Ready {
                source: "KEY".into()
            }
        );
        assert_eq!(
            keyring(&[("BASE", "https://proxy.example"), ("KEY", "k")]).standing(&e),
            Standing::Ready {
                source: "KEY".into()
            },
            "a base URL of the user's own needs no account"
        );
    }

    #[tokio::test]
    async fn secrets_never_print() {
        let e = endpoint("http://x", Auth::Key(Secret::new("sk-very-secret")));
        let printed = format!("{e:?} {:?}", access(e.clone(), &[]).await.unwrap());
        assert!(!printed.contains("sk-very-secret"), "{printed}");
    }
}
