//! Application Default Credentials for Vertex AI, where no API key is set: the service account or
//! user file, exchanged for an access token.
//!
//! A token is kept in the process until shortly before it expires, under the file's own content, so
//! a new sign-in never meets the old token. Requests that need the same token at once wait for one
//! exchange.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::{digest, rand, rsa, signature};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{Credential, Env, Secret};
use crate::error::AiError;

const FILE_VAR: &str = "GOOGLE_APPLICATION_CREDENTIALS";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";
/// How long before its end a token is replaced.
const RENEW_EARLY: Duration = Duration::from_secs(300);
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(30);
const EXCHANGE_RETRIES: u32 = 2;

/// A credential file, read.
struct Adc {
    grant: Grant,
    token_url: String,
    /// The project the file's owner wants billed for quota.
    quota_project: Option<String>,
    source: &'static str,
    /// Names the content, so tokens can be kept by it.
    digest: Vec<u8>,
}

enum Grant {
    ServiceAccount {
        email: String,
        key: Secret,
    },
    User {
        client_id: String,
        client_secret: Secret,
        refresh_token: Secret,
    },
}

/// Where credentials would come from, for people; `None`: there are none. Reads no network. A
/// credential file alone reaches nothing: the call also names a project and a location.
pub(super) fn present(env: &Env) -> Option<String> {
    set(env, "GOOGLE_CLOUD_PROJECT").or_else(|| set(env, "GCLOUD_PROJECT"))?;
    set(env, "GOOGLE_CLOUD_LOCATION")?;
    load(env).ok().map(|adc| adc.source.to_owned())
}

/// There are Application Default Credentials, whether or not they work.
pub(super) fn found(env: &Env) -> bool {
    load(env).is_ok()
}

/// The project a token's requests are counted against, where the user or the file names one.
pub(super) fn quota_project(env: &Env) -> Option<String> {
    set(env, "GOOGLE_CLOUD_QUOTA_PROJECT").or_else(|| load(env).ok()?.quota_project)
}

/// The credential and where it came from.
pub(super) async fn credentials(
    env: &Env,
    http: &reqwest::Client,
    cancel: &CancellationToken,
) -> Result<(Credential, String), AiError> {
    let adc = load(env)?;
    let token = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(AiError::Aborted),
        token = access_token(&adc, http) => token?,
    };
    Ok((Credential::Bearer(token), adc.source.to_owned()))
}

fn set(env: &Env, name: &str) -> Option<String> {
    env(name).filter(|value| !value.is_empty())
}

fn auth(message: impl Into<String>) -> AiError {
    AiError::Auth {
        message: message.into(),
    }
}

/// The file the environment names, else the one `gcloud auth application-default login` writes.
fn locate(env: &Env) -> Option<(PathBuf, &'static str)> {
    if let Some(path) = set(env, FILE_VAR) {
        return Some((path.into(), FILE_VAR));
    }
    let config = match set(env, "CLOUDSDK_CONFIG") {
        Some(dir) => PathBuf::from(dir),
        None if cfg!(windows) => Path::new(&set(env, "APPDATA")?).join("gcloud"),
        None => Path::new(&set(env, "HOME")?).join(".config/gcloud"),
    };
    let path = config.join("application_default_credentials.json");
    path.exists()
        .then_some((path, "gcloud application default credentials"))
}

fn load(env: &Env) -> Result<Adc, AiError> {
    let (path, source) = locate(env).ok_or_else(|| {
        auth("no Google Cloud credentials: set GOOGLE_CLOUD_API_KEY, or run `gcloud auth application-default login`")
    })?;
    let at = path.display();
    let text = std::fs::read_to_string(&path).map_err(|e| auth(format!("{at}: {e}")))?;
    // Fields are taken by hand: a typed parse quotes what it cannot read, and that may be a key.
    let file: Value =
        serde_json::from_str(&text).map_err(|_| auth(format!("{at} is not valid JSON")))?;
    let optional = |name: &str| file[name].as_str().filter(|value| !value.is_empty());
    let field = |name: &str| {
        optional(name)
            .map(str::to_owned)
            .ok_or_else(|| auth(format!("{at} has no {name}")))
    };
    if optional("universe_domain").is_some_and(|domain| domain != "googleapis.com") {
        return Err(auth(format!(
            "{at} is for a cloud other than googleapis.com"
        )));
    }
    let grant = match optional("type") {
        Some("service_account") => Grant::ServiceAccount {
            email: field("client_email")?,
            key: Secret::new(field("private_key")?),
        },
        Some("authorized_user") => Grant::User {
            client_id: field("client_id")?,
            client_secret: Secret::new(field("client_secret")?),
            refresh_token: Secret::new(field("refresh_token")?),
        },
        _ => {
            return Err(auth(format!(
                "{at} is neither a service_account nor an authorized_user file"
            )));
        }
    };
    Ok(Adc {
        grant,
        token_url: optional("token_uri").unwrap_or(TOKEN_URL).to_owned(),
        quota_project: optional("quota_project_id").map(str::to_owned),
        source,
        digest: digest::digest(&digest::SHA256, text.as_bytes())
            .as_ref()
            .to_vec(),
    })
}

struct Token {
    secret: Secret,
    /// On the wall clock: a monotonic one stands still while the machine sleeps.
    renew_at: SystemTime,
}

/// One token per credential. Its lock is held through an exchange.
type Slot = Arc<tokio::sync::Mutex<Option<Token>>>;

static TOKENS: LazyLock<Mutex<HashMap<Vec<u8>, Slot>>> = LazyLock::new(Mutex::default);

async fn access_token(adc: &Adc, http: &reqwest::Client) -> Result<Secret, AiError> {
    let slot = TOKENS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .entry(adc.digest.clone())
        .or_default()
        .clone();
    let mut held = slot.lock().await;
    if let Some(token) = held.as_ref()
        && SystemTime::now() < token.renew_at
    {
        return Ok(token.secret.clone());
    }
    let mut attempt = 0;
    let token = loop {
        match exchange(adc, http).await {
            Err(error) if error.is_retryable() && attempt < EXCHANGE_RETRIES => {
                tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
                attempt += 1;
            }
            result => break result?,
        }
    };
    let secret = token.secret.clone();
    *held = Some(token);
    Ok(secret)
}

/// Asks the token endpoint once.
async fn exchange(adc: &Adc, http: &reqwest::Client) -> Result<Token, AiError> {
    let now = SystemTime::now();
    let form = match &adc.grant {
        Grant::ServiceAccount { email, key } => vec![
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:jwt-bearer".to_owned(),
            ),
            ("assertion", assertion(email, key, &adc.token_url, now)?),
        ],
        Grant::User {
            client_id,
            client_secret,
            refresh_token,
        } => vec![
            ("grant_type", "refresh_token".to_owned()),
            ("client_id", client_id.clone()),
            ("client_secret", client_secret.expose().to_owned()),
            ("refresh_token", refresh_token.expose().to_owned()),
        ],
    };
    let lost = |error: reqwest::Error| AiError::Transport {
        message: format!("google token exchange: {}", error.without_url()),
    };
    let response = http
        .post(&adc.token_url)
        .timeout(EXCHANGE_TIMEOUT)
        .form(&form)
        .send()
        .await
        .map_err(lost)?;
    let status = response.status();
    let bytes = response.bytes().await.map_err(lost)?;
    let reply: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    if !status.is_success() {
        let said = [&reply["error"], &reply["error_description"]]
            .into_iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(": ");
        let message = format!("google token exchange: http {} {said}", status.as_u16());
        let message = message.trim_end().to_owned();
        return Err(if status.is_server_error() || status.as_u16() == 429 {
            AiError::Http {
                status: status.as_u16(),
                message,
            }
        } else {
            AiError::Auth { message }
        });
    }
    let secret = reply["access_token"]
        .as_str()
        .filter(|token| !token.is_empty())
        .ok_or_else(|| auth("google token exchange: the reply has no access_token"))?;
    let lifetime = Duration::from_secs(reply["expires_in"].as_u64().unwrap_or_default());
    Ok(Token {
        secret: Secret::new(secret),
        renew_at: now + lifetime.saturating_sub(RENEW_EARLY),
    })
}

/// The signed statement (RS256 JWT) a service account trades for a token.
fn assertion(
    email: &str,
    key: &Secret,
    audience: &str,
    now: SystemTime,
) -> Result<String, AiError> {
    let issued = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let claims = json!({
        "iss": email,
        "scope": SCOPE,
        "aud": audience,
        "iat": issued,
        "exp": issued + 3600,
    });
    let part = |value: Value| URL_SAFE_NO_PAD.encode(value.to_string());
    let signed = format!(
        "{}.{}",
        part(json!({"alg": "RS256", "typ": "JWT"})),
        part(claims)
    );
    let key = private_key(key.expose())
        .ok_or_else(|| auth("the service account's private_key is not an RSA key in PEM form"))?;
    let mut signature = vec![0; key.public().modulus_len()];
    key.sign(
        &signature::RSA_PKCS1_SHA256,
        &rand::SystemRandom::new(),
        signed.as_bytes(),
        &mut signature,
    )
    .map_err(|_| auth("the service account's private_key cannot sign"))?;
    Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

fn private_key(pem: &str) -> Option<rsa::KeyPair> {
    let body: String = pem
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("-----"))
        .collect();
    let der = STANDARD.decode(body).ok()?;
    if pem.contains("BEGIN RSA PRIVATE KEY") {
        rsa::KeyPair::from_der(&der).ok()
    } else {
        rsa::KeyPair::from_pkcs8(&der).ok()
    }
}
