//! The credential store, refresh and sign-in, against local servers that play the providers.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::Url;
use serde_json::{Value, json};
use theseus_ai::{
    Access, AiError, Auth, CancellationToken, Catalog, Client, Context, Credential, Keyring, Model,
    Options, Provider, ProviderId, Secret, SignInEvent, Standing,
};
use theseus_lang::Phrase;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::unbounded_channel;

// ---- a provider's server ----

#[derive(Clone, Debug)]
struct Hit {
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Hit {
    fn header(&self, name: &str) -> &str {
        let found = self
            .headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name));
        found.map_or("", |(_, value)| value)
    }

    /// A field of a form body.
    fn field(&self, name: &str) -> String {
        query(&format!("http://x/?{}", self.body), name)
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

fn query(url: &str, name: &str) -> String {
    let url = Url::parse(url).unwrap();
    let found = url.query_pairs().find(|(key, _)| key == name);
    found
        .map(|(_, value)| value.into_owned())
        .unwrap_or_default()
}

struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Value,
    after: Duration,
}

fn reply(status: u16, body: Value) -> Reply {
    Reply {
        status,
        headers: Vec::new(),
        body,
        after: Duration::ZERO,
    }
}

struct Server {
    url: String,
    hits: Arc<Mutex<Vec<Hit>>>,
}

impl Server {
    /// Answers every request with what `answer` makes of it and its number.
    async fn start(answer: impl Fn(&Hit, usize) -> Reply + Send + Sync + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(Mutex::new(Vec::new()));
        let (log, answer) = (hits.clone(), Arc::new(answer));
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(serve(socket, log.clone(), answer.clone()));
            }
        });
        Server { url, hits }
    }

    fn hits(&self) -> Vec<Hit> {
        self.hits.lock().unwrap().clone()
    }
}

async fn serve(
    mut socket: TcpStream,
    log: Arc<Mutex<Vec<Hit>>>,
    answer: Arc<impl Fn(&Hit, usize) -> Reply>,
) {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    let (head, mut body) = loop {
        let n = socket.read(&mut chunk).await.unwrap_or(0);
        if n == 0 {
            return;
        }
        bytes.extend_from_slice(&chunk[..n]);
        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8(bytes[..at].to_vec()).unwrap();
            break (head, bytes[at + 4..].to_vec());
        }
    };
    let mut lines = head.lines();
    let path = lines.next().unwrap().split(' ').nth(1).unwrap().to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    let mut hit = Hit {
        path,
        headers,
        body: String::new(),
    };
    let length: usize = hit.header("content-length").parse().unwrap_or(0);
    while body.len() < length {
        let n = socket.read(&mut chunk).await.unwrap();
        body.extend_from_slice(&chunk[..n]);
    }
    hit.body = String::from_utf8(body).unwrap();
    let reply = {
        let mut log = log.lock().unwrap();
        log.push(hit.clone());
        answer(&hit, log.len())
    };
    tokio::time::sleep(reply.after).await;
    let body = reply.body.to_string();
    let mut text = format!(
        "HTTP/1.1 {} X\r\ncontent-length: {}\r\nconnection: close\r\n",
        reply.status,
        body.len()
    );
    for (name, value) in reply.headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    let _ = socket
        .write_all(format!("{text}\r\n{body}").as_bytes())
        .await;
    let _ = socket.shutdown().await;
}

/// A token endpoint that rotates: each refresh token works once, and `r0` is the first.
fn rotating(after: Duration) -> impl Fn(&Hit, usize) -> Reply + Send + Sync + 'static {
    let issued = AtomicUsize::new(0);
    move |hit, _| {
        let last = issued.load(Ordering::SeqCst);
        if hit.field("refresh_token") != format!("r{last}") {
            return reply(400, json!({"error": "invalid_grant"}));
        }
        issued.store(last + 1, Ordering::SeqCst);
        let mut fresh = reply(200, tokens(last + 1));
        fresh.after = after;
        fresh
    }
}

fn tokens(n: usize) -> Value {
    json!({"access_token": format!("a{n}"), "refresh_token": format!("r{n}"), "expires_in": 3600})
}

// ---- a home directory and its keyring ----

/// A config directory of its own, removed at the end.
struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

impl Home {
    fn new() -> Home {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let name = format!("theseus-ai-auth-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        Home(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("theseus/auth.json")
    }

    fn write(&self, text: &str) {
        std::fs::create_dir_all(self.0.join("theseus")).unwrap();
        std::fs::write(self.file(), text).unwrap();
    }

    fn stored(&self, provider: &str) -> Value {
        let text = std::fs::read(self.file()).unwrap_or_else(|_| b"{}".to_vec());
        serde_json::from_slice::<Value>(&text).unwrap()[provider].take()
    }

    /// Stores xAI tokens that expired a minute ago.
    fn stale_xai(&self) {
        self.write(&json!({"xai": oauth("a0", "r0", "https://auth.x.ai", now() - 60)}).to_string());
    }

    /// A keyring over this directory and `env` alone.
    fn keyring(&self, env: &[(&str, &str)]) -> Keyring {
        keyring(&self.0, env)
    }
}

fn keyring(dir: &Path, env: &[(&str, &str)]) -> Keyring {
    let mut env: BTreeMap<String, String> = env
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    env.insert("XDG_CONFIG_HOME".into(), dir.to_str().unwrap().into());
    Keyring::with_env(move |name| env.get(name).cloned())
}

fn oauth(access: &str, refresh: &str, issuer: &str, expires: u64) -> Value {
    json!({"type": "oauth", "access": access, "refresh": refresh, "issuer": issuer, "expires": expires})
}

fn provider(id: &str) -> Provider {
    let catalog = Catalog::load("").unwrap();
    let found = catalog.providers().find(|provider| provider.id.0 == id);
    found.unwrap().clone()
}

fn model(provider: &str) -> Model {
    let catalog = Catalog::load("").unwrap();
    let found = catalog.models().find(|model| model.provider.0 == provider);
    found.unwrap().clone()
}

async fn access(keyring: &Keyring, provider: &str) -> Result<Access, AiError> {
    keyring
        .access(&model(provider), &CancellationToken::new())
        .await
}

fn bearer(token: &str) -> Credential {
    Credential::Bearer(Secret::new(token))
}

async fn until(what: &str, holds: impl Fn() -> bool) {
    for _ in 0..500 {
        if holds() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

// ---- refresh ----

const CHILD: &str = "THESEUS_AI_TEST_CHILD";

/// Four processes with eight requests each find the same stale token, twice over.
#[test]
fn many_processes_refresh_a_stale_token_once() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    if let Ok(server) = std::env::var(CHILD) {
        let dir = PathBuf::from(std::env::var("XDG_CONFIG_HOME").unwrap());
        let keyring = keyring(&dir, &[]).reach("https://auth.x.ai", &server);
        let model = model("xai");
        runtime.block_on(async {
            let cancel = CancellationToken::new();
            let requests = (0..8).map(|_| keyring.access(&model, &cancel));
            for got in futures_util::future::join_all(requests).await {
                match got.unwrap().credential {
                    Credential::Bearer(token) => println!("\nchild got {}", token.expose()),
                    other => panic!("{other:?}"),
                }
            }
        });
        return;
    }
    let home = Home::new();
    let server = runtime.block_on(Server::start(rotating(Duration::from_millis(500))));
    home.stale_xai();
    for round in 1..=2 {
        let children: Vec<_> = (0..4)
            .map(|_| {
                Command::new(std::env::current_exe().unwrap())
                    .args(["many_processes_refresh_a_stale_token_once", "--exact"])
                    .arg("--nocapture")
                    .env(CHILD, &server.url)
                    .env("XDG_CONFIG_HOME", &home.0)
                    .stdout(std::process::Stdio::piped())
                    .spawn()
                    .unwrap()
            })
            .collect();
        for child in children {
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success());
            let output = String::from_utf8(output.stdout).unwrap();
            let got: Vec<&str> = output
                .lines()
                .filter_map(|line| line.strip_prefix("child got "))
                .collect();
            assert_eq!(got, vec![format!("a{round}"); 8]);
        }
        assert_eq!(server.hits().len(), round, "one refresh a round");
        let mut stored = home.stored("xai");
        assert_eq!(stored["refresh"], json!(format!("r{round}")));
        stored["expires"] = json!(now() - 60);
        home.write(&json!({"xai": stored}).to_string());
    }
}

#[tokio::test]
async fn a_started_exchange_outlives_its_request() {
    for dropped in [false, true] {
        let home = Home::new();
        home.stale_xai();
        let server = Server::start(rotating(Duration::from_millis(400))).await;
        let keyring = home.keyring(&[]).reach("https://auth.x.ai", &server.url);
        let (model, cancel) = (model("xai"), CancellationToken::new());
        let mut request = Box::pin(keyring.access(&model, &cancel));
        tokio::select! {
            _ = &mut request => panic!("the exchange takes longer"),
            _ = until("the exchange starts", || server.hits().len() == 1) => {}
        }
        if dropped {
            drop(request);
        } else {
            cancel.cancel();
            let quick = tokio::time::timeout(Duration::from_millis(200), request).await;
            assert_eq!(quick.unwrap(), Err(AiError::Aborted));
        }
        assert_eq!(home.stored("xai")["refresh"], json!("r0"));
        until("the new token is stored", || {
            home.stored("xai")["refresh"] == json!("r1")
        })
        .await;
        let got = access(&keyring, "xai").await.unwrap();
        assert_eq!(got.credential, bearer("a1"));
        assert_eq!(server.hits().len(), 1);
    }
}

#[tokio::test]
async fn a_request_waits_for_the_lock_and_can_be_cancelled_there() {
    let home = Home::new();
    home.stale_xai();
    let server = Server::start(rotating(Duration::ZERO)).await;
    let keyring = home.keyring(&[]).reach("https://auth.x.ai", &server.url);
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.0.join("theseus/auth.lock"))
        .unwrap();
    lock.lock().unwrap();
    let (model, cancel) = (model("xai"), CancellationToken::new());
    let mut request = Box::pin(keyring.access(&model, &cancel));
    let waited = tokio::time::timeout(Duration::from_millis(200), &mut request).await;
    assert!(waited.is_err(), "{waited:?}");
    cancel.cancel();
    let quick = tokio::time::timeout(Duration::from_millis(200), request).await;
    assert_eq!(quick.unwrap(), Err(AiError::Aborted));

    // While another process holds the lock, it stores a new token: that one is used.
    let second = access(&keyring, "xai");
    let release = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let theirs = oauth("theirs", "r9", "https://auth.x.ai", now() + 3600);
        home.write(&json!({"xai": theirs}).to_string());
        lock.unlock().unwrap();
    };
    let (got, ()) = tokio::join!(second, release);
    assert_eq!(got.unwrap().credential, bearer("theirs"));
    assert_eq!(server.hits().len(), 0);
}

#[tokio::test]
async fn a_rejected_refresh_never_falls_back_to_the_environment() {
    let home = Home::new();
    home.stale_xai();
    let before = std::fs::read(home.file()).unwrap();
    // This provider repeats the token it was sent.
    let server = Server::start(|hit, _| {
        let message = format!("no such token {}", hit.field("refresh_token"));
        reply(
            400,
            json!({"error": "invalid_grant", "error_description": message}),
        )
    })
    .await;
    let keyring = home
        .keyring(&[("XAI_API_KEY", "from-the-environment")])
        .reach("https://auth.x.ai", &server.url);
    assert_eq!(keyring.standing(&provider("xai")), Ok(Standing::Stale));
    let error = access(&keyring, "xai").await.unwrap_err();
    assert!(matches!(error, AiError::Auth { .. }), "{error:?}");
    let message = error.to_string();
    assert!(
        message.contains("invalid_grant: no such token ***") && !message.contains("r0"),
        "{message}"
    );
    assert_eq!(std::fs::read(home.file()).unwrap(), before);
    assert!(matches!(
        keyring.standing(&provider("xai")),
        Ok(Standing::SignInAgain { .. })
    ));

    // Signed out, the environment is used again.
    let cancel = CancellationToken::new();
    let xai = ProviderId("xai".into());
    assert_eq!(keyring.forget(&xai, &cancel).await, Ok(true));
    assert_eq!(keyring.forget(&xai, &cancel).await, Ok(false));
    let got = access(&keyring, "xai").await.unwrap();
    assert_eq!(got.source, "XAI_API_KEY");
}

#[tokio::test]
async fn a_busy_provider_is_asked_again() {
    let home = Home::new();
    home.stale_xai();
    let server = Server::start(|_, n| match n {
        1 => reply(503, json!({})),
        // xAI leaves the refresh token out when it did not rotate it.
        _ => reply(200, json!({"access_token": "a1", "expires_in": 3600})),
    })
    .await;
    let keyring = home.keyring(&[]).reach("https://auth.x.ai", &server.url);
    let got = access(&keyring, "xai").await.unwrap();
    assert_eq!(got.credential, bearer("a1"));
    assert_eq!(home.stored("xai")["refresh"], json!("r0"));
    let hits = server.hits();
    assert_eq!((hits.len(), hits[1].path.as_str()), (2, "/oauth2/token"));
    assert_eq!(hits[1].field("grant_type"), "refresh_token");
    assert_eq!(
        hits[1].field("client_id"),
        "b1a00492-073a-47ea-816f-4c329264a828"
    );
}

/// On a paused clock: a provider that never answers holds the lock for half a minute, not forever.
#[tokio::test(start_paused = true)]
async fn an_exchange_is_bounded_in_time() {
    let home = Home::new();
    home.stale_xai();
    let server = Server::start(|_, _| Reply {
        after: Duration::from_secs(24 * 3600),
        ..reply(200, tokens(1))
    })
    .await;
    let keyring = home.keyring(&[]).reach("https://auth.x.ai", &server.url);
    let start = tokio::time::Instant::now();
    let error = access(&keyring, "xai").await.unwrap_err();
    assert!(matches!(error, AiError::Transport { .. }), "{error:?}");
    assert!(start.elapsed() < Duration::from_secs(31));
    assert_eq!(home.stored("xai")["refresh"], json!("r0"));
    let cancel = CancellationToken::new();
    let key = Secret::new("sk");
    let xai = ProviderId("xai".into());
    let set = keyring.set_key(&xai, key, BTreeMap::new(), &cancel).await;
    assert_eq!(set, Ok(()), "the lock is free again");
}

#[tokio::test]
async fn tokens_go_only_to_whom_issued_them() {
    let home = Home::new();
    let server = Server::start(|_, _| reply(200, tokens(1))).await;
    let foreign = oauth("a0", "r0", "https://evil.example", now() - 60);
    home.write(&json!({"xai": foreign}).to_string());
    let keyring = home
        .keyring(&[])
        .reach("https://auth.x.ai", &server.url)
        .reach("https://evil.example", &server.url);
    let error = access(&keyring, "xai").await.unwrap_err();
    assert!(matches!(error, AiError::Auth { .. }), "{error:?}");
    assert!(matches!(
        keyring.standing(&provider("xai")),
        Ok(Standing::SignInAgain { .. })
    ));

    // A Radius token belongs to one gateway, even while it is fresh.
    let radius = oauth("a0", "r0", "https://radius.pi.dev", now() + 3600);
    home.write(&json!({"radius": radius}).to_string());
    let got = access(&keyring, "radius").await.unwrap();
    assert_eq!(got.credential, bearer("a0"));
    let mut elsewhere = model("radius");
    elsewhere.endpoint.base_url = "https://gateway.example/v1".into();
    let got = keyring.access(&elsewhere, &CancellationToken::new()).await;
    assert!(matches!(got, Err(AiError::Auth { .. })), "{got:?}");
    assert_eq!(server.hits().len(), 0);

    // A redirect is not followed: it would carry the refresh token along.
    let other = Server::start(|_, _| reply(200, tokens(1))).await;
    let to = format!("{}/oauth2/token", other.url);
    let redirecting = Server::start(move |_, _| Reply {
        headers: vec![("location", to.clone())],
        ..reply(307, json!({}))
    })
    .await;
    home.stale_xai();
    let keyring = home
        .keyring(&[])
        .reach("https://auth.x.ai", &redirecting.url);
    assert!(access(&keyring, "xai").await.is_err());
    assert_eq!((redirecting.hits().len(), other.hits().len()), (1, 0));
}

// ---- the store ----

#[tokio::test]
async fn a_corrupt_store_is_an_error_and_is_left_alone() {
    let home = Home::new();
    let cancel = CancellationToken::new();
    for text in [
        "",
        "{\"xai\": ",
        "{\"xai\": \"sk-very-secret\"}",
        "{\"xai\": {\"type\": \"sk-very-secret\"}}",
        "{\"xai\": {\"type\": \"key\", \"key\": {\"sk-very-secret\": 1}}}",
    ] {
        home.write(text);
        let keyring = home.keyring(&[("XAI_API_KEY", "k")]);
        let xai = ProviderId("xai".into());
        let errors = [
            access(&keyring, "xai").await.unwrap_err(),
            keyring.standing(&provider("xai")).unwrap_err(),
            keyring.forget(&xai, &cancel).await.unwrap_err(),
            keyring
                .set_key(&xai, Secret::new("new"), BTreeMap::new(), &cancel)
                .await
                .unwrap_err(),
        ];
        for error in errors {
            let message = error.to_string();
            assert!(message.contains(home.file().to_str().unwrap()), "{message}");
            assert!(!message.contains("secret"), "{message}");
        }
        assert_eq!(std::fs::read_to_string(home.file()).unwrap(), text);
    }
}

#[tokio::test]
async fn the_store_is_private_and_replaced_at_once() {
    let home = Home::new();
    let keyring = home.keyring(&[]);
    let cancel = CancellationToken::new();
    let set = async |provider: &str| {
        let id = ProviderId(provider.into());
        keyring
            .set_key(&id, Secret::new("sk"), BTreeMap::new(), &cancel)
            .await
            .unwrap();
        std::fs::metadata(home.file()).unwrap()
    };
    let first = set("xai").await;
    assert_eq!(first.permissions().mode() & 0o777, 0o600);
    let open = std::fs::Permissions::from_mode(0o644);
    std::fs::set_permissions(home.file(), open).unwrap();
    // A process died while it wrote.
    std::fs::write(home.0.join("theseus/auth.json.new"), "{\"half").unwrap();
    let reader = std::fs::File::open(home.file()).unwrap();
    let second = set("groq").await;
    assert_eq!(second.permissions().mode() & 0o777, 0o600);
    assert_ne!(reader.metadata().unwrap().ino(), second.ino());
    for provider in ["xai", "groq"] {
        assert_eq!(home.stored(provider), json!({"type": "key", "key": "sk"}));
    }
    let mut names: Vec<_> = std::fs::read_dir(home.0.join("theseus"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["auth.json", "auth.lock"]);
}

#[tokio::test]
async fn a_stored_key_brings_its_settings() {
    let home = Home::new();
    let keyring = home.keyring(&[
        ("CLOUDFLARE_API_KEY", "env-key"),
        ("CLOUDFLARE_ACCOUNT_ID", "env-account"),
        ("CLOUDFLARE_GATEWAY_ID", "env-gateway"),
    ]);
    let id = "cloudflare-ai-gateway";
    let cloudflare = ProviderId(id.into());
    let before = access(&keyring, id).await.unwrap();
    assert!(before.base_url.contains("/env-account/env-gateway/"));
    let vars = BTreeMap::from([("CLOUDFLARE_ACCOUNT_ID".to_owned(), "mine".to_owned())]);
    let key = Secret::new("stored-key");
    let cancel = CancellationToken::new();
    let set = keyring.set_key(&cloudflare, key.clone(), vars.clone(), &cancel);
    set.await.unwrap();
    let after = access(&keyring, id).await.unwrap();
    assert!(
        after.base_url.contains("/mine/env-gateway/"),
        "{}",
        after.base_url
    );
    assert_eq!(after.credential, Credential::Key(key));
    assert_eq!(after.vars, vars);
}

#[test]
fn every_provider_has_a_standing_with_and_without_its_settings() {
    let catalog = Catalog::load("").unwrap();
    let mut seen = 0;
    for provider in catalog.providers() {
        seen += 1;
        let (id, endpoint) = (&provider.id.0, &provider.endpoint);
        let home = Home::new();
        let names = match &endpoint.auth {
            Auth::Env(names) | Auth::Aws(names) | Auth::Gcp(names) => names.clone(),
            Auth::None | Auth::Key(_) => Vec::new(),
        };
        let settings: Vec<String> = endpoint
            .base_url
            .split('{')
            .skip(1)
            .map(|rest| rest.split_once('}').unwrap().0.to_owned())
            .collect();

        let bare = home.keyring(&[]).standing(provider).unwrap();
        if endpoint.auth == Auth::None {
            assert!(matches!(bare, Standing::Ready { .. }), "{id}: {bare:?}");
        } else {
            let mut wants = settings.clone();
            wants.extend(names.first().cloned());
            let login = endpoint.login.is_some();
            assert!(!wants.is_empty() || login, "{id} says no way in");
            assert_eq!(bare, Standing::Missing { wants, login }, "{id}");
        }

        for name in &names {
            let mut env = vec![(name.as_str(), "v")];
            env.extend(settings.iter().map(|name| (name.as_str(), "v")));
            let source = name.as_str().into();
            let ready = Standing::Ready {
                source,
                stored: false,
            };
            assert_eq!(home.keyring(&env).standing(provider), Ok(ready), "{id}");
        }

        let vars: serde_json::Map<String, Value> = settings
            .iter()
            .map(|name| (name.clone(), json!("v")))
            .collect();
        let mut all = serde_json::Map::new();
        all.insert(id.clone(), json!({"type": "key", "key": "k", "vars": vars}));
        home.write(&Value::Object(all).to_string());
        let stored = home.keyring(&[]).standing(provider).unwrap();
        assert!(
            matches!(stored, Standing::Ready { stored: true, .. }),
            "{id}: {stored:?}"
        );
    }
    assert_eq!(seen, 44);
}

// ---- signing in ----

/// Signs in, giving each event to `on`.
async fn sign_in(
    keyring: &Keyring,
    id: &str,
    mut on: impl FnMut(SignInEvent),
) -> Result<(), AiError> {
    let (events, mut shown) = unbounded_channel();
    let (provider, cancel) = (provider(id), CancellationToken::new());
    let ui = async {
        while let Some(event) = shown.recv().await {
            on(event);
        }
    };
    let (result, ()) = tokio::join!(keyring.sign_in(&provider, events, &cancel), ui);
    result
}

/// A user who picks `way`, and pastes what `paste` makes of the page that was opened.
fn user(way: &'static str, paste: impl Fn(&str) -> String) -> impl FnMut(SignInEvent) {
    let mut page = String::new();
    move |event| match event {
        SignInEvent::Open { url } => page = url,
        SignInEvent::Ask { question, answer } if !question.options.is_empty() => {
            assert!(question.options.iter().any(|(id, _)| id == way));
            answer.send(way.into()).unwrap();
        }
        SignInEvent::Ask { answer, .. } => {
            answer.send(paste(&page)).unwrap();
        }
        SignInEvent::Code { .. } | SignInEvent::Notice { .. } => {}
    }
}

fn jwt(claims: Value) -> String {
    let part = URL_SAFE_NO_PAD.encode(claims.to_string());
    format!("e30.{part}.sig")
}

fn jwt_claims(jwt: &str) -> Value {
    let part = jwt.split('.').nth(1).unwrap();
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap()
}

fn challenge(verifier: &str) -> String {
    let hash = ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(hash)
}

#[tokio::test]
async fn xai_signs_in_by_device_code() {
    let home = Home::new();
    let server = Server::start(|hit, n| match (hit.path.as_str(), n) {
        ("/oauth2/device/code", _) => reply(
            200,
            json!({"device_code": "dc", "user_code": "AB-12", "interval": 1, "expires_in": 600,
                "verification_uri": "https://x.ai/device",
                "verification_uri_complete": "https://x.ai/device?code=AB-12"}),
        ),
        (_, 2) => reply(400, json!({"error": "authorization_pending"})),
        (_, 3) => reply(400, json!({"error": "slow_down", "interval": 1})),
        _ => reply(200, tokens(1)),
    })
    .await;
    let keyring = home.keyring(&[]).reach("https://auth.x.ai", &server.url);
    let mut shown = Vec::new();
    let result = sign_in(&keyring, "xai", |event| match event {
        SignInEvent::Code {
            url,
            code,
            expires_in,
        } => shown.push((url, code, expires_in.as_secs())),
        other => panic!("{other:?}"),
    })
    .await;
    assert_eq!(result, Ok(()));
    let page = "https://x.ai/device?code=AB-12".to_owned();
    assert_eq!(shown, [(page, "AB-12".to_owned(), 600)]);
    let hits = server.hits();
    assert_eq!(hits.len(), 4);
    assert!(hits[0].field("scope").contains("offline_access"));
    assert_eq!(hits[3].path, "/oauth2/token");
    assert_eq!(hits[3].field("device_code"), "dc");
    let got = access(&keyring, "xai").await.unwrap();
    assert_eq!(got.credential, bearer("a1"));
    assert_eq!(
        keyring.standing(&provider("xai")),
        Ok(Standing::Ready {
            source: Phrase::of(|l| l.sign.signed_in),
            stored: true
        })
    );
}

#[tokio::test]
async fn kimi_signs_in_by_device_code_and_a_refusal_stores_nothing() {
    let home = Home::new();
    let answer = |hit: &Hit, last: Reply| match hit.path.as_str() {
        "/api/oauth/device_authorization" => reply(
            200,
            json!({"device_code": "dc", "user_code": "K1", "interval": 1,
                "verification_uri": "https://kimi.com/d",
                "verification_uri_complete": "https://kimi.com/d?c=K1"}),
        ),
        "/api/oauth/token" => last,
        other => panic!("{other}"),
    };
    let refusing =
        Server::start(move |hit, _| answer(hit, reply(400, json!({"error": "access_denied"}))))
            .await;
    let origin = "https://auth.kimi.com";
    let keyring = home.keyring(&[]).reach(origin, &refusing.url);
    let result = sign_in(&keyring, "kimi-coding", drop).await;
    assert!(matches!(result, Err(AiError::Auth { .. })), "{result:?}");
    assert_eq!(home.stored("kimi-coding"), Value::Null);

    let server = Server::start(move |hit, _| answer(hit, reply(200, tokens(1)))).await;
    let keyring = home.keyring(&[]).reach(origin, &server.url);
    assert_eq!(sign_in(&keyring, "kimi-coding", drop).await, Ok(()));
    assert_eq!(home.stored("kimi-coding")["issuer"], json!(origin));
    let got = access(&keyring, "kimi-coding").await.unwrap();
    assert_eq!(got.credential, bearer("a1"));
}

#[tokio::test]
async fn copilot_trades_the_github_token_and_follows_the_account() {
    let home = Home::new();
    let server = Server::start(|hit, _| match hit.path.as_str() {
        "/login/device/code" => reply(
            200,
            json!({"device_code": "dc", "user_code": "G1", "interval": 1, "expires_in": 60,
                "verification_uri": "https://github.com/login/device"}),
        ),
        "/login/oauth/access_token" => reply(200, json!({"access_token": "gho"})),
        "/copilot_internal/v2/token" => {
            assert_eq!(hit.header("authorization"), "Bearer gho");
            assert_eq!(hit.header("copilot-integration-id"), "vscode-chat");
            reply(
                200,
                json!({"token": "tid=1;proxy-ep=proxy.business.githubcopilot.com;x=1",
                    "expires_at": now() + 1500}),
            )
        }
        "/models" => {
            let model = |id: &str, picked: bool, state: &str| {
                json!({"id": id, "model_picker_enabled": picked, "policy": {"state": state},
                    "capabilities": {"supports": {"tool_calls": true}}})
            };
            reply(
                200,
                json!({"data": [
                    model("claude-fable-5.1", true, "unconfigured"),
                    model("unknown-to-theseus", true, "unconfigured"),
                    model("gpt-5.6-luna", true, "enabled"),
                ]}),
            )
        }
        "/models/claude-fable-5.1/policy" => {
            assert_eq!(hit.json(), json!({"state": "enabled"}));
            reply(200, json!({}))
        }
        other => panic!("{other}"),
    })
    .await;
    let mut keyring = home.keyring(&[]);
    for origin in [
        "https://github.com",
        "https://api.github.com",
        "https://api.business.githubcopilot.com",
    ] {
        keyring = keyring.reach(origin, &server.url);
    }
    let result = sign_in(&keyring, "github-copilot", user("", |_| String::new())).await;
    assert_eq!(result, Ok(()));
    let paths: Vec<String> = server.hits().into_iter().map(|hit| hit.path).collect();
    assert_eq!(paths.last().unwrap(), "/models/claude-fable-5.1/policy");
    let got = access(&keyring, "github-copilot").await.unwrap();
    assert_eq!(got.base_url, "https://api.business.githubcopilot.com");
    assert!(matches!(got.credential, Credential::Bearer(_)));

    // The GitHub token stays, and buys the next Copilot token.
    let mut stored = home.stored("github-copilot");
    assert_eq!(stored["refresh"], json!("gho"));
    stored["expires"] = json!(now() - 60);
    home.write(&json!({"github-copilot": stored}).to_string());
    access(&keyring, "github-copilot").await.unwrap();
    assert_eq!(server.hits().len(), paths.len() + 1);
}

#[tokio::test]
async fn copilot_signs_in_at_an_enterprise_host() {
    let home = Home::new();
    let server = Server::start(|hit, _| match hit.path.as_str() {
        "/login/device/code" => reply(
            200,
            json!({"device_code": "dc", "user_code": "G1", "interval": 1, "expires_in": 60,
                "verification_uri": "https://acme.ghe.com/login/device"}),
        ),
        "/login/oauth/access_token" => reply(200, json!({"access_token": "gho"})),
        "/copilot_internal/v2/token" => {
            reply(200, json!({"token": "plain", "expires_at": now() + 1500}))
        }
        _ => reply(500, json!({})),
    })
    .await;
    let mut keyring = home.keyring(&[]);
    for origin in [
        "https://acme.ghe.com",
        "https://api.acme.ghe.com",
        "https://copilot-api.acme.ghe.com",
    ] {
        keyring = keyring.reach(origin, &server.url);
    }
    let mut notices = 0;
    let result = sign_in(&keyring, "github-copilot", |event| match event {
        SignInEvent::Ask { answer, .. } => answer.send("https://acme.ghe.com/x".into()).unwrap(),
        SignInEvent::Notice { .. } => notices += 1,
        _ => {}
    })
    .await;
    assert_eq!(result, Ok(()));
    assert_eq!(notices, 1, "that no model was switched on is told");
    let got = access(&keyring, "github-copilot").await.unwrap();
    assert_eq!(got.base_url, "https://copilot-api.acme.ghe.com");
    assert_eq!(
        home.stored("github-copilot")["issuer"],
        json!("https://acme.ghe.com")
    );
}

#[tokio::test]
async fn meta_mints_a_key_from_the_identity_token() {
    let home = Home::new();
    let server = Server::start(|hit, n| match hit.path.as_str() {
        "/oidc/device/authorization/" => reply(
            200,
            json!({"device_code": "dc", "user_code": "M1", "interval": 1,
                "verification_uri": "https://meta.com/d"}),
        ),
        "/oidc/device/token/" => reply(200, json!({"access_token": "identity"})),
        "/muse-code/key" => {
            assert_eq!(hit.header("authorization"), "Bearer identity");
            assert_eq!(hit.header("x-api-version"), "1.0.0");
            reply(200, json!({"api_key": format!("key{n}")}))
        }
        other => panic!("{other}"),
    })
    .await;
    let keyring = home
        .keyring(&[])
        .reach("https://auth.meta.com", &server.url)
        .reach("https://api.meta.ai", &server.url);
    assert_eq!(sign_in(&keyring, "meta", drop).await, Ok(()));
    let got = access(&keyring, "meta").await.unwrap();
    assert_eq!(got.credential, bearer("key3"));
    let mut stored = home.stored("meta");
    stored["expires"] = json!(now() - 60);
    home.write(&json!({"meta": stored}).to_string());
    let got = access(&keyring, "meta").await.unwrap();
    assert_eq!(got.credential, bearer("key4"));
}

#[tokio::test]
async fn codex_signs_in_with_a_pasted_address_or_a_device_code() {
    let home = Home::new();
    let account = jwt(json!({"https://api.openai.com/auth": {"chatgpt_account_id": "acc"}}));
    let body = json!({"access_token": account, "refresh_token": "r1", "expires_in": 3600});
    let server = Server::start(move |hit, _| match hit.path.as_str() {
        "/api/accounts/deviceauth/usercode" => reply(
            200,
            json!({"device_auth_id": "id", "user_code": "C1", "interval": "1"}),
        ),
        "/api/accounts/deviceauth/token" => {
            assert_eq!(
                hit.json(),
                json!({"device_auth_id": "id", "user_code": "C1"})
            );
            reply(
                200,
                json!({"authorization_code": "device-code", "code_verifier": "device-verifier"}),
            )
        }
        "/oauth/token" => reply(200, body.clone()),
        "/backend-api/codex/responses" => reply(400, json!({})),
        other => panic!("{other}"),
    })
    .await;
    let keyring = home
        .keyring(&[])
        .reach("https://auth.openai.com", &server.url);
    let page = Arc::new(Mutex::new(String::new()));
    let seen = page.clone();
    let browser = user("browser", move |url| {
        *seen.lock().unwrap() = url.to_owned();
        let state = query(url, "state");
        format!("http://localhost:1455/auth/callback?code=c1&state={state}")
    });
    assert_eq!(sign_in(&keyring, "openai-codex", browser).await, Ok(()));
    let page = page.lock().unwrap().clone();
    assert!(page.starts_with("https://auth.openai.com/oauth/authorize?"));
    assert_eq!(query(&page, "originator"), "theseus");
    let hit = server.hits().pop().unwrap();
    assert_eq!(hit.field("code"), "c1");
    assert_eq!(
        hit.field("redirect_uri"),
        "http://localhost:1455/auth/callback"
    );
    assert_eq!(
        challenge(&hit.field("code_verifier")),
        query(&page, "code_challenge")
    );
    let got = access(&keyring, "openai-codex").await.unwrap();
    assert!(matches!(got.credential, Credential::Bearer(_)));

    let device = user("device", |_| panic!("nothing to paste"));
    assert_eq!(sign_in(&keyring, "openai-codex", device).await, Ok(()));
    let hit = server.hits().pop().unwrap();
    assert_eq!(hit.field("code"), "device-code");
    assert_eq!(hit.field("code_verifier"), "device-verifier");
    assert_eq!(
        hit.field("redirect_uri"),
        "https://auth.openai.com/deviceauth/callback"
    );

    // What signing in stored is all the adapter needs.
    let mut model = model("openai-codex");
    model.endpoint.base_url = format!("{}/backend-api", server.url);
    let options = Options {
        max_retries: Some(0),
        ..Options::default()
    };
    Client::with_keyring(Arc::new(keyring))
        .complete(
            &model,
            &Context::default(),
            &options,
            CancellationToken::new(),
        )
        .await;
    let hit = server.hits().pop().unwrap();
    assert_eq!(hit.path, "/backend-api/codex/responses");
    assert_eq!(hit.header("chatgpt-account-id"), "acc");
}

fn anthropic_server() -> impl Fn(&Hit, usize) -> Reply + Send + Sync + 'static {
    |hit, _| match hit.path.as_str() {
        "/v1/oauth/token" => reply(
            200,
            json!({
                "access_token": "sk-ant-oat01",
                "refresh_token": "r-ant",
                "expires_in": 3600
            }),
        ),
        "/v1/messages" => reply(400, json!({})),
        other => panic!("{other}"),
    }
}

#[tokio::test]
async fn a_claude_subscription_signs_in_and_the_call_carries_that_sign_in() {
    let home = Home::new();
    let server = Server::start(anthropic_server()).await;
    let keyring = home
        .keyring(&[])
        .reach("https://platform.claude.com", &server.url);
    let page = Arc::new(Mutex::new(String::new()));
    let seen = page.clone();
    let browser = user("browser", move |url| {
        *seen.lock().unwrap() = url.to_owned();
        let state = query(url, "state");
        let redirect = query(url, "redirect_uri");
        format!("{redirect}?code=c1&state={state}")
    });
    assert_eq!(sign_in(&keyring, "anthropic", browser).await, Ok(()));
    let page = page.lock().unwrap().clone();
    assert!(page.starts_with("https://claude.ai/oauth/authorize?"));
    assert_eq!(query(&page, "code"), "true");
    assert_eq!(
        query(&page, "client_id"),
        "9d1c250a-e61b-44d9-88ed-5944d1962f5e"
    );
    assert!(query(&page, "scope").contains("user:inference"));
    let hit = server.hits().pop().unwrap();
    let sent = hit.json();
    assert_eq!(sent["grant_type"], json!("authorization_code"));
    assert_eq!(sent["code"], json!("c1"));
    assert_eq!(sent["state"], sent["code_verifier"]);
    assert_eq!(sent["redirect_uri"], json!(query(&page, "redirect_uri")));
    assert_eq!(
        challenge(sent["code_verifier"].as_str().unwrap()),
        query(&page, "code_challenge")
    );
    assert_eq!(query(&page, "state"), sent["code_verifier"]);

    let got = access(&keyring, "anthropic").await.unwrap();
    assert_eq!(got.credential, bearer("sk-ant-oat01"));
    let mut model = model("anthropic");
    model.endpoint.base_url = server.url.clone();
    let options = Options {
        max_retries: Some(0),
        ..Options::default()
    };
    let context = Context {
        system: "Be brief.".into(),
        ..Default::default()
    };
    Client::with_keyring(Arc::new(keyring))
        .complete(&model, &context, &options, CancellationToken::new())
        .await;
    let hit = server.hits().pop().unwrap();
    assert_eq!(hit.path, "/v1/messages");
    assert_eq!(hit.header("authorization"), "Bearer sk-ant-oat01");
    assert_eq!(hit.header("x-api-key"), "");
    assert_eq!(hit.header("user-agent"), "claude-cli/2.1.322");
    assert_eq!(hit.header("x-app"), "cli");
    assert_eq!(
        hit.header("anthropic-beta"),
        "claude-code-20250219,oauth-2025-04-20"
    );
    assert_eq!(
        hit.json()["system"],
        json!([
            {
                "type": "text",
                "text": "You are Claude Code, Anthropic's official CLI for Claude."
            },
            {"type": "text", "text": "Be brief."}
        ])
    );
}

#[tokio::test]
async fn a_claude_subscription_can_be_a_code_copied_from_anthropic() {
    let home = Home::new();
    let server = Server::start(anthropic_server()).await;
    let keyring = home
        .keyring(&[])
        .reach("https://platform.claude.com", &server.url);
    let wrong = sign_in(&keyring, "anthropic", |event| match event {
        SignInEvent::Ask { question, answer } if !question.options.is_empty() => {
            answer.send("copy_code".into()).unwrap();
        }
        SignInEvent::Ask { answer, .. } => {
            answer.send("code#not-this-sign-in".into()).unwrap();
        }
        _ => {}
    })
    .await;
    assert!(wrong.is_err(), "{wrong:?}");
    assert!(home.stored("anthropic").is_null());

    let page = Arc::new(Mutex::new(String::new()));
    let seen = page.clone();
    assert_eq!(
        sign_in(
            &keyring,
            "anthropic",
            user("copy_code", move |url| {
                *seen.lock().unwrap() = url.to_owned();
                format!("copied#{}", query(url, "state"))
            })
        )
        .await,
        Ok(())
    );
    let page = page.lock().unwrap().clone();
    assert_eq!(
        query(&page, "redirect_uri"),
        "https://platform.claude.com/oauth/code/callback"
    );
    let hit = server.hits().pop().unwrap();
    let sent = hit.json();
    assert_eq!(sent["code"], json!("copied"));
    assert_eq!(
        sent["redirect_uri"],
        json!("https://platform.claude.com/oauth/code/callback")
    );
    assert_eq!(sent["state"], sent["code_verifier"]);
}

#[tokio::test]
async fn a_stale_claude_subscription_is_renewed_and_a_key_is_not_a_subscription() {
    let home = Home::new();
    let server = Server::start(|hit, n| match hit.path.as_str() {
        "/v1/oauth/token" => {
            assert_eq!(hit.json()["grant_type"], json!("refresh_token"));
            assert_eq!(hit.json()["refresh_token"], json!("r0"));
            reply(200, tokens(n))
        }
        "/v1/messages" => reply(400, json!({})),
        other => panic!("{other}"),
    })
    .await;
    home.write(
        &json!({
            "anthropic": oauth("a0", "r0", "https://platform.claude.com", now() - 60)
        })
        .to_string(),
    );
    let keyring = home
        .keyring(&[])
        .reach("https://platform.claude.com", &server.url);
    let got = access(&keyring, "anthropic").await.unwrap();
    assert_eq!(got.credential, bearer("a1"));
    assert_eq!(
        got.headers.get("user-agent").map(String::as_str),
        Some("claude-cli/2.1.322")
    );

    let key_home = Home::new();
    let keyed = key_home.keyring(&[("ANTHROPIC_API_KEY", "sk-ant-api")]);
    let mut model = model("anthropic");
    model.endpoint.base_url = server.url.clone();
    Client::with_keyring(Arc::new(keyed))
        .complete(
            &model,
            &Context::default(),
            &Options {
                max_retries: Some(0),
                ..Options::default()
            },
            CancellationToken::new(),
        )
        .await;
    let hit = server.hits().pop().unwrap();
    assert_eq!(hit.header("x-api-key"), "sk-ant-api");
    assert_eq!(hit.header("authorization"), "");
    assert_eq!(hit.header("x-app"), "");
    assert!(!hit.header("user-agent").starts_with("claude-cli/"));
    assert!(hit.json()["system"].is_null());
}

/// GETs `url` as a browser would, and returns the status.
async fn visit(url: String) -> u16 {
    reqwest::get(url).await.unwrap().status().as_u16()
}

#[tokio::test]
async fn openrouter_brings_a_key_through_the_browser() {
    let home = Home::new();
    let server = Server::start(|_, _| reply(200, json!({"key": "sk-or"}))).await;
    let keyring = home
        .keyring(&[("OPENROUTER_API_KEY", "env")])
        .reach("https://openrouter.ai", &server.url);
    let page = Arc::new(Mutex::new(String::new()));
    let seen = page.clone();
    let (mut open_question, mut browser) = (None, None);
    let result = sign_in(&keyring, "openrouter", |event| match event {
        SignInEvent::Open { url } => {
            let callback = query(&url, "callback_url");
            *seen.lock().unwrap() = url;
            browser = Some(tokio::spawn(async move {
                let nowhere = Url::parse(&callback).unwrap().join("/other").unwrap();
                assert_eq!(visit(nowhere.into()).await, 404);
                assert_eq!(visit(format!("{callback}?code=c1")).await, 200);
            }));
        }
        SignInEvent::Ask { answer, .. } => open_question = Some(answer),
        other => panic!("{other:?}"),
    })
    .await;
    assert_eq!(result, Ok(()));
    browser.unwrap().await.unwrap();
    assert!(open_question.unwrap().is_closed(), "nobody waits for it");
    let sent = server.hits()[0].json();
    assert_eq!(sent["code"], json!("c1"));
    assert_eq!(
        challenge(sent["code_verifier"].as_str().unwrap()),
        query(&page.lock().unwrap(), "code_challenge")
    );
    // It is an API key like any other, for good.
    let got = access(&keyring, "openrouter").await.unwrap();
    assert_eq!(got.credential, Credential::Key(Secret::new("sk-or")));
}

#[tokio::test]
async fn radius_takes_only_the_redirect_it_waits_for() {
    let home = Home::new();
    let server = Server::start(|hit, _| match hit.path.as_str() {
        "/v1/oauth" => reply(
            200,
            json!({"authorizationEndpoint": "https://radius.pi.dev/authorize"}),
        ),
        "/v1/oauth/token" => reply(200, tokens(1)),
        other => panic!("{other}"),
    })
    .await;
    let keyring = home
        .keyring(&[])
        .reach("https://radius.pi.dev", &server.url);
    // Held, not dropped: the question stays open while the browser is on its way.
    let (mut open_question, mut browser) = (None, None);
    let result = sign_in(&keyring, "radius", |event| match event {
        SignInEvent::Ask { question, answer } if !question.options.is_empty() => {
            answer.send("browser".into()).unwrap();
        }
        SignInEvent::Ask { answer, .. } => open_question = Some(answer),
        SignInEvent::Open { url } => {
            let (to, state) = (query(&url, "redirect_uri"), query(&url, "state"));
            browser = Some(tokio::spawn(async move {
                assert_eq!(visit(format!("{to}?code=c0&state=other")).await, 400);
                assert_eq!(visit(format!("{to}?code=c1&state={state}")).await, 200);
            }));
        }
        other => panic!("{other:?}"),
    })
    .await;
    assert_eq!(result, Ok(()));
    browser.unwrap().await.unwrap();
    let hits = server.hits();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[1].field("code"), "c1");
    assert_eq!(hits[1].field("client_id"), "pi-gateway");
    assert_eq!(
        home.stored("radius")["issuer"],
        json!("https://radius.pi.dev")
    );
}

#[tokio::test]
async fn google_binds_its_tokens_to_a_key_pair() {
    const DATE: &str = "Wed, 25 Nov 2026 12:00:00 GMT";
    let home = Home::new();
    let nonce = Arc::new(Mutex::new(String::new()));
    let expected = nonce.clone();
    let server = Server::start(move |hit, n| {
        let secret = hit.field("client_secret");
        assert_eq!(
            (hit.field("client_id"), secret),
            ("my-id".into(), "my-secret".into())
        );
        let error = |error: &str| Reply {
            headers: vec![("dpop-nonce", "n1".into()), ("date", DATE.into())],
            ..reply(400, json!({"error": error}))
        };
        match n {
            1 => reply(
                200,
                json!({"access_token": "a1", "refresh_token": "r1", "expires_in": 3599,
                "scope": "openid https://www.googleapis.com/auth/generative-language.peruserquota",
                "id_token": jwt(json!({"iss": "https://accounts.google.com", "aud": "my-id",
                    "exp": now() + 60, "nonce": *expected.lock().unwrap()}))}),
            ),
            2 => error("use_dpop_nonce"),
            3 => error("invalid_dpop_proof"),
            _ => reply(200, json!({"access_token": "a2", "expires_in": 3599})),
        }
    })
    .await;
    let token_origin = "https://oauth2.googleapis.com";
    let keyring = home
        .keyring(&[("GOOGLE_AI_ULTRA_CLIENT_ID", "my-id")])
        .reach(token_origin, &server.url);
    let mut page = String::new();
    let result = sign_in(&keyring, "google-ai-ultra", |event| match event {
        SignInEvent::Ask { question, answer } if question.secret => {
            answer.send("my-secret".into()).unwrap();
        }
        SignInEvent::Ask { answer, .. } => {
            let (to, state) = (query(&page, "redirect_uri"), query(&page, "state"));
            answer
                .send(format!("{to}?state={state}&code=4%2F0A"))
                .unwrap();
        }
        SignInEvent::Open { url } => {
            *nonce.lock().unwrap() = query(&url, "nonce");
            page = url;
        }
        SignInEvent::Notice { message } => assert!(message.en().contains("Unpaid Services")),
        other => panic!("{other:?}"),
    })
    .await;
    assert_eq!(result, Ok(()));
    let exchange = &server.hits()[0];
    assert_eq!(exchange.field("code"), "4/0A");
    let proof = jwt_claims(exchange.header("dpop"));
    assert_eq!(proof["jti"], json!(challenge("4/0A")));
    assert_eq!(proof["htu"], json!("https://oauth2.googleapis.com/token"));

    // The client was typed in, so it is stored: the refresh needs no environment.
    let mut stored = home.stored("google-ai-ultra");
    stored["expires"] = json!(now() - 60);
    home.write(&json!({"google-ai-ultra": stored}).to_string());
    let keyring = home.keyring(&[]).reach(token_origin, &server.url);
    let got = access(&keyring, "google-ai-ultra").await.unwrap();
    assert_eq!(got.credential, bearer("a2"));
    let last = jwt_claims(server.hits()[3].header("dpop"));
    assert_eq!(
        (&last["nonce"], &last["iat"]),
        (&json!("n1"), &json!(1_795_608_000))
    );
    assert_eq!(
        home.stored("google-ai-ultra")["extra"]["nonce"],
        json!("n1")
    );
    let printed = format!("{got:?}");
    assert!(
        !printed.contains("a2") && !printed.contains("my-secret"),
        "{printed}"
    );
}

#[tokio::test]
async fn a_sign_in_can_be_cancelled_and_stores_nothing() {
    let home = Home::new();
    let before = json!({"openrouter": {"type": "key", "key": "old"}}).to_string();
    home.write(&before);
    let keyring = home.keyring(&[]);
    let (events, mut shown) = unbounded_channel();
    let (openrouter, cancel) = (provider("openrouter"), CancellationToken::new());
    let user = async {
        while let Some(event) = shown.recv().await {
            if let SignInEvent::Open { .. } = event {
                cancel.cancel();
            }
        }
    };
    let (result, ()) = tokio::join!(keyring.sign_in(&openrouter, events, &cancel), user);
    assert_eq!(result, Err(AiError::Aborted));

    let (events, shown) = unbounded_channel();
    drop(shown);
    let result = keyring
        .sign_in(&openrouter, events, &CancellationToken::new())
        .await;
    assert_eq!(result, Err(AiError::Aborted), "nobody watches");

    let foreign = sign_in(&keyring, "openrouter", |event| match event {
        SignInEvent::Ask { answer, .. } => {
            let text = "http://127.0.0.1/oauth/callback?error=access_denied";
            answer.send(text.into()).unwrap();
        }
        SignInEvent::Open { .. } => {}
        other => panic!("{other:?}"),
    })
    .await;
    assert!(matches!(foreign, Err(AiError::Auth { .. })), "{foreign:?}");
    let none = keyring
        .sign_in(
            &provider("ollama"),
            unbounded_channel().0,
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(none, Err(AiError::Config { .. })), "{none:?}");
    assert_eq!(std::fs::read_to_string(home.file()).unwrap(), before);
}
