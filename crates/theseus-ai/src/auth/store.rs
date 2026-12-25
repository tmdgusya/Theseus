//! The credential store: `auth.json` beside `models.toml`, one credential per provider.
//!
//! Every write happens under a lock that all processes share, and replaces the file at once, so a
//! reader never needs the lock and never sees half a file. A file that cannot be read is an error
//! that names it; it is never taken for an empty store and never written over.

use std::collections::BTreeMap;
use std::fs::{DirBuilder, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::Secret;
use super::machine::{Event, Found, Held, Request};
use crate::error::AiError;

/// What is stored for one provider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(super) enum Stored {
    Key(StoredKey),
    OAuth(Token),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct StoredKey {
    pub key: Secret,
    /// The provider's settings that go with the key (`CLOUDFLARE_ACCOUNT_ID`, ...). They win over
    /// the environment.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vars: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Token {
    pub access: Secret,
    pub refresh: Secret,
    /// Unix seconds.
    pub expires: u64,
    /// The origin that issued the tokens. They are never refreshed anywhere else.
    pub issuer: String,
    /// Where this account's models are served, if not where the catalog says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// What else the sign-in needs for its next refresh.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Secret>,
}

/// A token is refreshed this long before it expires, so none dies on the way.
const MARGIN: u64 = 5 * 60;
/// How long an exchange may hold the lock.
const EXCHANGE_LIMIT: Duration = Duration::from_secs(30);
/// Longer than any exchange: whoever still holds the lock then is stuck.
const LOCK_LIMIT: Duration = Duration::from_secs(90);
const LOCK_POLL: Duration = Duration::from_millis(20);

pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

impl From<Option<Stored>> for Held<StoredKey, Token> {
    fn from(stored: Option<Stored>) -> Self {
        match stored {
            None => Held::Nothing,
            Some(Stored::Key(key)) => Held::Key(key),
            Some(Stored::OAuth(token)) => Held::OAuth {
                fresh: token.expires > now() + MARGIN,
                token,
            },
        }
    }
}

#[derive(Clone)]
pub(super) struct Store {
    /// `None`: this system has no config directory, so nothing is stored.
    path: Option<PathBuf>,
}

/// The right to write the store. Dropping it, or dying, lets it go.
pub(super) struct Lock {
    _file: File,
    path: PathBuf,
}

impl Store {
    pub(super) fn new(path: Option<PathBuf>) -> Store {
        Store { path }
    }

    pub(super) fn get(&self, provider: &str) -> Result<Option<Stored>, AiError> {
        match &self.path {
            Some(path) => Ok(read(path)?.remove(provider)),
            None => Ok(None),
        }
    }

    /// Waits for the lock, off the runtime's threads and cancellable.
    pub(super) async fn lock(&self, cancel: &CancellationToken) -> Result<Lock, AiError> {
        let path = self.path.clone().ok_or_else(|| {
            AiError::config("no home directory, so there is nowhere to store credentials")
        })?;
        let lock_path = path.with_extension("lock");
        let failed = |e: std::io::Error| AiError::config(format!("{}: {e}", lock_path.display()));
        if let Some(dir) = path.parent() {
            let mut builder = DirBuilder::new();
            builder
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(|e| AiError::config(format!("{}: {e}", dir.display())))?;
        }
        // The lock is on a file of its own, because auth.json is replaced by every write.
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&lock_path)
            .map_err(failed)?;
        let deadline = tokio::time::Instant::now() + LOCK_LIMIT;
        // `File::lock` would block a thread that nothing can cancel, so this asks again and again.
        loop {
            if cancel.is_cancelled() {
                return Err(AiError::Aborted);
            }
            match file.try_lock() {
                Ok(()) => return Ok(Lock { _file: file, path }),
                Err(TryLockError::WouldBlock) if tokio::time::Instant::now() >= deadline => {
                    return Err(AiError::config(format!(
                        "another process has held {} for too long",
                        lock_path.display()
                    )));
                }
                Err(TryLockError::WouldBlock) => {
                    tokio::select! {
                        _ = cancel.cancelled() => {}
                        _ = tokio::time::sleep(LOCK_POLL) => {}
                    }
                }
                Err(TryLockError::Error(e)) => return Err(failed(e)),
            }
        }
    }

    /// The credential `provider`'s next request goes out with, refreshed first if it is stale:
    /// [`Request`]'s steps, carried out. An error on the way out of a state that holds the lock is
    /// the spec's `Crash`.
    ///
    /// `cancel` stops it until an exchange has started. Run it in a task of its own: dropping it
    /// during an exchange would lose the new token.
    pub(super) async fn find<F>(
        &self,
        provider: &str,
        ambient: bool,
        refresh: impl Fn(Token) -> F,
        cancel: &CancellationToken,
    ) -> Result<Option<Found<StoredKey, Token>>, AiError>
    where
        F: Future<Output = Result<Token, AiError>>,
    {
        let mut request: Request<StoredKey, Token, AiError> = Request::Idle;
        let mut lock = None;
        loop {
            if cancel.is_cancelled() && request.may_quit() {
                return Err(AiError::Aborted);
            }
            let event = match &request {
                Request::Idle | Request::Holding => Event::Read {
                    held: self.get(provider)?.into(),
                    ambient,
                },
                Request::Waiting => {
                    lock = Some(self.lock(cancel).await?);
                    Event::Locked
                }
                Request::Exchanging(stale) => {
                    let exchange = tokio::time::timeout(EXCHANGE_LIMIT, refresh(stale.clone()));
                    Event::Exchanged(exchange.await.unwrap_or_else(|_| {
                        Err(AiError::Transport {
                            message: format!("refreshing the sign-in for {provider} timed out"),
                        })
                    }))
                }
                Request::Persisting(token) => {
                    let lock = lock.take().expect("a request that persists holds the lock");
                    lock.put(provider, Some(Stored::OAuth(token.clone())))
                        .await?;
                    Event::Persisted
                }
                Request::Ready(_) | Request::Refused(_) => break,
            };
            request = request
                .next(event)
                .expect("each state is fed the event it waits for");
            if !request.holds_lock() {
                lock = None;
            }
        }
        match request {
            Request::Ready(found) => Ok(Some(found)),
            Request::Refused(Some(error)) => Err(error),
            _ => Ok(None),
        }
    }
}

impl Lock {
    /// Stores `value` for `provider`, or removes what is stored, and lets the lock go. Says
    /// whether something was stored before. Runs to its end even if the caller stops waiting.
    pub(super) async fn put(self, provider: &str, value: Option<Stored>) -> Result<bool, AiError> {
        let provider = provider.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut all = read(&self.path)?;
            let before = match value {
                Some(value) => all.insert(provider, value),
                None => all.remove(&provider),
            };
            self.replace(&all)
                .map_err(|e| AiError::config(format!("{}: {e}", self.path.display())))?;
            Ok(before.is_some())
        })
        .await
        .map_err(|_| AiError::config("writing the credential store did not finish"))?
    }

    fn replace(&self, all: &BTreeMap<String, Stored>) -> std::io::Result<()> {
        let new = self.path.with_extension("json.new");
        // Left by a process that died here. Created anew, so it has this mode from the start.
        match std::fs::remove_file(&new) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new)?;
        file.write_all(&serde_json::to_vec_pretty(all)?)?;
        file.sync_all()?;
        std::fs::rename(&new, &self.path)?;
        // The new file is in place. Where a directory cannot be synced, that is no failure.
        if let Some(dir) = self.path.parent() {
            let _ = File::open(dir).and_then(|dir| dir.sync_all());
        }
        Ok(())
    }
}

fn read(path: &PathBuf) -> Result<BTreeMap<String, Stored>, AiError> {
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(AiError::config(format!("{}: {e}", path.display()))),
    };
    // serde's own message may quote the file, and the file is all secrets.
    serde_json::from_slice(&text).map_err(|e| {
        AiError::config(format!(
            "{} is not a credential store (line {}, column {}); repair it or move it away",
            path.display(),
            e.line(),
            e.column()
        ))
    })
}

/// Refresh tokens a provider has turned down, by provider. In memory only: the store stays as it
/// is when a refresh fails, so this is how a UI learns that signing in again is the way out.
#[derive(Clone, Default)]
pub(super) struct Rejected(Arc<Mutex<BTreeMap<String, Secret>>>);

impl Rejected {
    pub(super) fn note(&self, provider: &str, token: &Token) {
        let mut rejected = self.0.lock().unwrap_or_else(|e| e.into_inner());
        rejected.insert(provider.to_owned(), token.refresh.clone());
    }

    pub(super) fn has(&self, provider: &str, token: &Token) -> bool {
        let rejected = self.0.lock().unwrap_or_else(|e| e.into_inner());
        rejected.get(provider) == Some(&token.refresh)
    }
}
