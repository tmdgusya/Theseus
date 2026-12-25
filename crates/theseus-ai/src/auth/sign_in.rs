//! Signing in: one table of the providers' flows, and the few steps they are made of.
//!
//! Ported from pi (`packages/ai/src/auth/oauth`, MIT). Anthropic's sign-in is Claude Code's
//! client, as pi's is: a Claude Pro/Max subscription, not an API key.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::Secret;
use super::loopback::{Loopback, pasted};
use super::proof::{ProofKey, claims, random, sha256};
use super::store::{Stored, StoredKey, Token, now};
use super::web::{Body, Reply, Web, trusted};
use crate::error::AiError;

/// What a sign-in wants shown or answered. Nothing in it is secret but what the user types.
#[derive(Debug)]
pub enum SignInEvent {
    /// Open this address in a browser. The sign-in goes on by itself once the browser is done.
    Open { url: String },
    /// Open `url` on any device and enter `code` there.
    Code {
        url: String,
        code: String,
        expires_in: Duration,
    },
    /// A question. If the sign-in ends or goes on without the answer, `answer` closes. Dropping
    /// `answer` means there will be none.
    Ask {
        question: Question,
        answer: oneshot::Sender<String>,
    },
    /// Something to tell the user meanwhile.
    Notice { message: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub message: String,
    /// The answers to pick from, as (answer, label), the usual one first. Empty: free text.
    pub options: Vec<(String, String)>,
    /// Do not echo what is typed.
    pub secret: bool,
}

/// How long a browser sign-in waits. Some providers put a checkout in between.
const BROWSER_LIMIT: Duration = Duration::from_secs(15 * 60);
/// For replies that do not say how long a device code lives.
const DEVICE_LIFETIME: f64 = 15.0 * 60.0;
/// RFC 8628: the interval when the server names none, and what `slow_down` adds to it.
const DEVICE_INTERVAL: f64 = 5.0;
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// Meta does not say how long a key it mints lives; it is about a day.
const META_KEY_LIFETIME: u64 = 24 * 60 * 60;
/// The Claude Code build the subscription endpoint expects. pi pins the same one.
const CLAUDE_CODE_VERSION: &str = "2.1.322";
/// Where Anthropic shows a code to copy, instead of redirecting to this machine.
const ANTHROPIC_CODE_PAGE: &str = "https://platform.claude.com/oauth/code/callback";
const GOOGLE_QUOTA_SCOPE: &str = "https://www.googleapis.com/auth/generative-language.peruserquota";
const COPILOT_BASE_URL: &str = "https://api.individual.githubcopilot.com";
const COPILOT_HEADERS: [(&str, &str); 4] = [
    ("user-agent", "GitHubCopilotChat/0.35.0"),
    ("editor-version", "vscode/1.107.0"),
    ("editor-plugin-version", "copilot-chat/0.35.0"),
    ("copilot-integration-id", "vscode-chat"),
];

pub(super) struct Flow {
    /// `login` in the catalog.
    login: &'static str,
    /// For people.
    name: &'static str,
    issuer: Issuer,
    /// Empty: the user brings a client of their own, or none is needed.
    client_id: &'static str,
    scope: &'static str,
    /// The token endpoint, on the issuer.
    token: &'static str,
    /// The device authorization endpoint, on the issuer.
    device: Option<&'static str>,
    browser: Option<Browser>,
    /// More fields for the first request.
    extra: &'static [(&'static str, &'static str)],
    kind: Kind,
}

/// Who issues the tokens: the only origin they are refreshed at.
enum Issuer {
    Fixed(&'static str),
    /// The gateway that serves the models.
    Gateway,
    /// github.com, or the GitHub Enterprise host the user names.
    GitHub,
}

struct Browser {
    /// On the issuer unless absolute. Empty: the issuer names it.
    authorize: &'static str,
    /// The host in the redirect address, as registered with the provider.
    host: &'static str,
    /// Tried in turn; 0 is any free port.
    ports: &'static [u16],
    path: &'static str,
    /// The provider may show a code to paste without its address.
    bare_code: bool,
}

/// Where a provider leaves the standard road.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    /// The GitHub token buys a Copilot token that lives for minutes.
    Copilot,
    /// A device flow of its own, and tokens that must name an account.
    Codex,
    /// Ends with an API key for good.
    OpenRouter,
    /// The identity token mints an API key that lives for a day.
    Meta,
    /// The user's own client, and tokens bound to a key pair (DPoP).
    Google,
    /// PKCE whose state is the verifier, a JSON token endpoint, and Claude Code's headers.
    Anthropic,
}

/// The client ids are those pi signs in with. Radius's is pi's own; the others belong to the
/// vendors' own apps. Anthropic's is Claude Code's.
static FLOWS: [Flow; 9] = [
    Flow {
        login: "github-copilot",
        name: "GitHub Copilot",
        issuer: Issuer::GitHub,
        client_id: "Iv1.b507a08c87ecfe98",
        scope: "read:user",
        token: "/login/oauth/access_token",
        device: Some("/login/device/code"),
        browser: None,
        extra: &[],
        kind: Kind::Copilot,
    },
    Flow {
        login: "openai-codex",
        name: "OpenAI (ChatGPT plan)",
        issuer: Issuer::Fixed("https://auth.openai.com"),
        client_id: "app_EMoamEEZ73f0CkXaXp7hrann",
        scope: "openid profile email offline_access",
        token: "/oauth/token",
        device: Some("/api/accounts/deviceauth/usercode"),
        browser: Some(Browser {
            authorize: "/oauth/authorize",
            host: "localhost",
            ports: &[1455],
            path: "/auth/callback",
            bare_code: true,
        }),
        extra: &[
            ("id_token_add_organizations", "true"),
            ("codex_cli_simplified_flow", "true"),
            ("originator", "theseus"),
        ],
        kind: Kind::Codex,
    },
    Flow {
        login: "openrouter",
        name: "OpenRouter",
        issuer: Issuer::Fixed("https://openrouter.ai"),
        client_id: "",
        scope: "",
        token: "/api/v1/auth/keys",
        device: None,
        browser: Some(Browser {
            authorize: "/auth",
            host: "127.0.0.1",
            ports: &[0],
            path: "/oauth/callback/",
            bare_code: true,
        }),
        extra: &[],
        kind: Kind::OpenRouter,
    },
    Flow {
        login: "kimi-coding",
        name: "Kimi Code",
        issuer: Issuer::Fixed("https://auth.kimi.com"),
        client_id: "17e5f671-d194-4dfb-9706-5516cb48c098",
        scope: "",
        token: "/api/oauth/token",
        device: Some("/api/oauth/device_authorization"),
        browser: None,
        extra: &[],
        kind: Kind::Plain,
    },
    Flow {
        login: "meta",
        name: "Meta",
        issuer: Issuer::Fixed("https://auth.meta.com"),
        client_id: "1031625952748946",
        scope: "",
        token: "/oidc/device/token/",
        device: Some("/oidc/device/authorization/"),
        browser: None,
        extra: &[],
        kind: Kind::Meta,
    },
    Flow {
        login: "xai",
        name: "xAI",
        issuer: Issuer::Fixed("https://auth.x.ai"),
        client_id: "b1a00492-073a-47ea-816f-4c329264a828",
        scope: "openid profile email offline_access grok-cli:access api:access",
        token: "/oauth2/token",
        device: Some("/oauth2/device/code"),
        browser: None,
        extra: &[("referrer", "theseus")],
        kind: Kind::Plain,
    },
    Flow {
        login: "radius",
        name: "Radius",
        issuer: Issuer::Gateway,
        client_id: "pi-gateway",
        scope: "gateway offline_access",
        token: "/v1/oauth/token",
        device: Some("/v1/oauth/device"),
        browser: Some(Browser {
            authorize: "",
            host: "127.0.0.1",
            ports: &[1456, 0],
            path: "/oauth/callback",
            bare_code: false,
        }),
        extra: &[],
        kind: Kind::Plain,
    },
    Flow {
        login: "google-ai-ultra",
        name: "Google AI Ultra",
        issuer: Issuer::Fixed("https://oauth2.googleapis.com"),
        client_id: "",
        scope: "openid email profile https://www.googleapis.com/auth/generative-language.peruserquota",
        token: "/token",
        device: None,
        browser: Some(Browser {
            authorize: "https://accounts.google.com/o/oauth2/v2/auth",
            host: "127.0.0.1",
            ports: &[0],
            path: "/oauth2callback",
            bare_code: false,
        }),
        extra: &[],
        kind: Kind::Google,
    },
    Flow {
        login: "anthropic",
        name: "Anthropic (Claude Pro/Max)",
        issuer: Issuer::Fixed("https://platform.claude.com"),
        client_id: "9d1c250a-e61b-44d9-88ed-5944d1962f5e",
        scope: "org:create_api_key user:profile user:inference user:sessions:claude_code user:mcp_servers user:file_upload",
        token: "/v1/oauth/token",
        device: None,
        browser: Some(Browser {
            authorize: "https://claude.ai/oauth/authorize",
            host: "localhost",
            ports: &[53692, 0],
            path: "/callback",
            bare_code: true,
        }),
        extra: &[("code", "true")],
        kind: Kind::Anthropic,
    },
];

/// What a sign-in may use.
pub(super) struct Session<'a> {
    pub web: &'a Web,
    pub events: &'a UnboundedSender<SignInEvent>,
    /// Where the provider's models are served.
    pub base_url: &'a str,
    pub var: &'a (dyn Fn(&str) -> Option<String> + Sync),
}

impl Session<'_> {
    fn show(&self, event: SignInEvent) -> Result<(), AiError> {
        // Nobody is watching any more.
        self.events.send(event).map_err(|_| AiError::Aborted)
    }

    /// `None`: there will be no answer.
    async fn ask(&self, question: Question) -> Result<Option<String>, AiError> {
        let (answer, answered) = oneshot::channel();
        self.show(SignInEvent::Ask { question, answer })?;
        Ok(answered.await.ok())
    }

    /// An answer without which there is nothing to do.
    async fn need(&self, question: Question) -> Result<String, AiError> {
        self.ask(question).await?.ok_or(AiError::Aborted)
    }
}

fn asking(message: &str) -> Question {
    Question {
        message: message.to_owned(),
        options: Vec::new(),
        secret: false,
    }
}

/// The OAuth client a flow signs in with.
struct Client {
    id: String,
    secret: Option<String>,
}

enum Poll {
    Done(Reply),
    Pending,
    /// Ask less often: this many seconds apart, if the server says.
    SlowDown(Option<f64>),
}

/// Asks until the user has answered on their device (RFC 8628).
async fn poll<F>(
    interval: Option<f64>,
    lifetime: f64,
    ask: impl Fn() -> F,
) -> Result<Reply, AiError>
where
    F: Future<Output = Result<Poll, AiError>>,
{
    let seconds = |s: f64| Duration::from_secs_f64(s.clamp(1.0, 24.0 * 3600.0));
    let deadline = Instant::now() + seconds(lifetime);
    let mut interval = seconds(interval.unwrap_or(DEVICE_INTERVAL));
    loop {
        if Instant::now() + interval >= deadline {
            return Err(AiError::Auth {
                message: "the code expired before the sign-in was finished".into(),
            });
        }
        tokio::time::sleep(interval).await;
        match ask().await? {
            Poll::Done(reply) => return Ok(reply),
            Poll::Pending => {}
            Poll::SlowDown(Some(s)) => interval = seconds(s),
            Poll::SlowDown(None) => interval += seconds(DEVICE_INTERVAL),
        }
    }
}

/// The account an OpenAI token is for. The ChatGPT backend wants it named beside the token.
fn chatgpt_account(access: &str) -> Option<String> {
    let claims = claims(access)?;
    let account = claims["https://api.openai.com/auth"]["chatgpt_account_id"].as_str()?;
    (!account.is_empty()).then(|| account.to_owned())
}

/// A positive number, which some servers send as text.
fn number(value: &Value) -> Option<f64> {
    let number = match value {
        Value::String(text) => text.trim().parse().ok(),
        value => value.as_f64(),
    };
    number.filter(|n: &f64| n.is_finite() && *n > 0.0)
}

fn origin(url: &str) -> Result<String, AiError> {
    let url = trusted(url)
        .ok_or_else(|| AiError::config(format!("sign-in: {url} is not an https address")))?;
    Ok(url.origin().ascii_serialization())
}

/// `path` on `origin`, unless it is a whole address.
fn at(origin: &str, path: &str) -> String {
    if path.starts_with("https://") {
        path.to_owned()
    } else {
        format!("{origin}{path}")
    }
}

impl Flow {
    pub(super) fn named(login: &str) -> Option<&'static Flow> {
        FLOWS.iter().find(|flow| flow.login == login)
    }

    /// Fails unless `token` was issued by whom this provider's tokens must come from, given where
    /// its models are served.
    pub(super) fn check(&self, base_url: &str, token: &Token) -> Result<(), AiError> {
        let expected = match self.issuer {
            Issuer::Fixed(issuer) => issuer.to_owned(),
            Issuer::Gateway => origin(base_url)?,
            Issuer::GitHub => origin(&token.issuer)?,
        };
        if token.issuer == expected {
            return Ok(());
        }
        Err(AiError::Auth {
            message: format!(
                "the stored {} sign-in is from {}, not {expected}: sign in again",
                self.name, token.issuer
            ),
        })
    }

    /// What a request must say besides carrying `token`.
    pub(super) fn request_headers(&self, token: &Token) -> Vec<(String, String)> {
        match self.kind {
            Kind::Codex => chatgpt_account(token.access.expose())
                .map(|account| ("chatgpt-account-id".to_owned(), account))
                .into_iter()
                .collect(),
            // The subscription endpoint accepts the token only as Claude Code.
            Kind::Anthropic => vec![
                (
                    "user-agent".to_owned(),
                    format!("claude-cli/{CLAUDE_CODE_VERSION}"),
                ),
                ("x-app".to_owned(), "cli".to_owned()),
                (
                    "anthropic-beta".to_owned(),
                    "claude-code-20250219,oauth-2025-04-20".to_owned(),
                ),
            ],
            _ => Vec::new(),
        }
    }

    /// Runs the whole sign-in and returns what to store.
    pub(super) async fn sign_in(&self, session: &Session<'_>) -> Result<Stored, AiError> {
        let issuer = match self.issuer {
            Issuer::Fixed(issuer) => issuer.to_owned(),
            Issuer::Gateway => origin(session.base_url)?,
            Issuer::GitHub => github_host(session).await?,
        };
        let client = match self.kind {
            Kind::Google => own_client(session).await?,
            _ => Client {
                id: self.client_id.to_owned(),
                secret: None,
            },
        };
        if self.kind == Kind::Anthropic {
            return self.anthropic(session, &issuer, &client).await;
        }
        let by_device = match (&self.browser, self.device) {
            (Some(_), Some(_)) => {
                let options = [
                    ("browser", "Sign in with a browser on this machine"),
                    ("device", "Enter a code on another device"),
                ];
                let answer = session
                    .need(Question {
                        options: options.map(|(id, label)| (id.into(), label.into())).into(),
                        ..asking(&format!("How do you want to sign in to {}?", self.name))
                    })
                    .await?;
                match answer.as_str() {
                    "browser" => false,
                    "device" => true,
                    _ => return Err(AiError::config("sign-in: choose `browser` or `device`")),
                }
            }
            (None, _) => true,
            (Some(_), None) => false,
        };
        match (&self.browser, self.device) {
            (Some(browser), _) if !by_device => {
                self.browse(session, browser, &issuer, &client).await
            }
            (_, Some(device)) => {
                let reply = match self.kind {
                    Kind::Codex => self.codex_device(session, &issuer, device).await?,
                    _ => self.device(session, &issuer, device).await?,
                };
                self.settle(session, &issuer, &reply).await
            }
            _ => Err(AiError::config("sign-in: this flow has no way in")),
        }
    }

    /// The device flow of RFC 8628.
    async fn device(
        &self,
        session: &Session<'_>,
        issuer: &str,
        path: &str,
    ) -> Result<Reply, AiError> {
        let mut fields = vec![("client_id", self.client_id)];
        if !self.scope.is_empty() {
            fields.push(("scope", self.scope));
        }
        fields.extend(self.extra);
        let headers = self.headers();
        let start = session
            .web
            .call(&at(issuer, path), headers, Body::Form(&fields))
            .await?;
        if !start.ok() {
            return Err(start.failure(&format!("{} gave no code", self.name)));
        }
        let page = start
            .text("verification_uri_complete")
            .or(start.text("verification_uri"))
            .and_then(trusted)
            .ok_or_else(|| {
                AiError::protocol("sign-in: the reply names no https page to enter the code at")
            })?;
        let device_code = start.need("device_code")?;
        let lifetime = number(&start.body["expires_in"]).unwrap_or(DEVICE_LIFETIME);
        session.show(SignInEvent::Code {
            url: page.into(),
            code: start.need("user_code")?.to_owned(),
            expires_in: Duration::from_secs(lifetime as u64),
        })?;
        let url = at(issuer, self.token);
        let fields = [
            ("client_id", self.client_id),
            ("device_code", device_code),
            ("grant_type", DEVICE_GRANT),
        ];
        poll(number(&start.body["interval"]), lifetime, async || {
            let reply = session.web.call(&url, headers, Body::Form(&fields)).await?;
            Ok(match reply.error() {
                "" if reply.ok() => Poll::Done(reply),
                "authorization_pending" => Poll::Pending,
                "slow_down" => Poll::SlowDown(number(&reply.body["interval"])),
                _ => {
                    let what = format!("{} did not sign you in", self.name);
                    return Err(reply.failure(&what));
                }
            })
        })
        .await
    }

    /// OpenAI's own device flow: it ends with an authorization code and the verifier for it.
    async fn codex_device(
        &self,
        session: &Session<'_>,
        issuer: &str,
        path: &str,
    ) -> Result<Reply, AiError> {
        let body = Body::Json(json!({"client_id": self.client_id}));
        let start = session.web.call(&at(issuer, path), &[], body).await?;
        if !start.ok() {
            return Err(start.failure("OpenAI gave no code (try the browser)"));
        }
        let (id, code) = (start.need("device_auth_id")?, start.need("user_code")?);
        session.show(SignInEvent::Code {
            url: at(issuer, "/codex/device"),
            code: code.to_owned(),
            expires_in: Duration::from_secs(DEVICE_LIFETIME as u64),
        })?;
        let url = at(issuer, "/api/accounts/deviceauth/token");
        let granted = poll(
            number(&start.body["interval"]),
            DEVICE_LIFETIME,
            async || {
                let body = Body::Json(json!({"device_auth_id": id, "user_code": code}));
                let reply = session.web.call(&url, &[], body).await?;
                let error = reply.body["error"]["code"]
                    .as_str()
                    .unwrap_or(reply.error());
                Ok(match (reply.status, error) {
                    (200..=299, _) => Poll::Done(reply),
                    (403 | 404, _) | (_, "deviceauth_authorization_pending") => Poll::Pending,
                    (_, "slow_down") => Poll::SlowDown(None),
                    _ => return Err(reply.failure("OpenAI did not sign you in")),
                })
            },
        )
        .await?;
        self.trade(
            session.web,
            issuer,
            granted.need("authorization_code")?,
            granted.need("code_verifier")?,
            &at(issuer, "/deviceauth/callback"),
        )
        .await
    }

    /// The authorization code flow with PKCE, through a browser.
    async fn browse(
        &self,
        session: &Session<'_>,
        browser: &Browser,
        issuer: &str,
        client: &Client,
    ) -> Result<Stored, AiError> {
        let (verifier, nonce) = (random()?, random()?);
        // OpenRouter sends no state back, so there the address itself is the secret.
        // Anthropic's token exchange wants the verifier back as the state.
        let (path, state) = match self.kind {
            Kind::OpenRouter => (format!("{}{}", browser.path, random()?), None),
            Kind::Anthropic => (browser.path.to_owned(), Some(verifier.clone())),
            _ => (browser.path.to_owned(), Some(random()?)),
        };
        let authorize = match browser.authorize {
            "" => {
                let reply = session
                    .web
                    .call(&at(issuer, "/v1/oauth"), &[], Body::None)
                    .await?;
                if !reply.ok() {
                    return Err(reply.failure(&format!("{} has no sign-in to offer", self.name)));
                }
                reply.need("authorizationEndpoint")?.to_owned()
            }
            path => at(issuer, path),
        };
        let loopback = Loopback::start(browser.ports, &path).await;
        let port = loopback.as_ref().and_then(Loopback::port);
        let redirect = format!(
            "http://{}:{}{path}",
            browser.host,
            port.unwrap_or(browser.ports[0])
        );
        let challenge = sha256(&verifier);
        let url = self.authorize_page(
            &authorize,
            &client.id,
            &redirect,
            &challenge,
            state.as_deref(),
            (self.kind == Kind::Google).then_some(nonce.as_str()),
        )?;
        session.show(SignInEvent::Open { url })?;
        if self.kind == Kind::Google {
            session.show(SignInEvent::Notice {
                message: "Requests on the Google AI Ultra plan follow Google's Unpaid Services terms: Google may log and review prompts and responses. https://ai.google.dev/gemini-api/terms#unpaid-services".into(),
            })?;
        }

        let from_browser = async {
            match &loopback {
                Some(loopback) => loopback.code(state.as_deref()).await,
                None => std::future::pending().await,
            }
        };
        let from_user = async {
            let question = asking(
                "Finish in the browser. If it runs on another machine, paste the address it ends on here:",
            );
            match session.ask(question).await? {
                Some(text) => pasted(&text, state.as_deref(), browser.bare_code),
                None if loopback.is_some() => std::future::pending().await,
                None => Err(AiError::Aborted),
            }
        };
        let (code, waiting) = tokio::select! {
            came = from_browser => came.map(|(code, browser)| (code, Some(browser)))?,
            typed = from_user => (typed?, None),
            _ = tokio::time::sleep(BROWSER_LIMIT) => {
                return Err(AiError::Auth {
                    message: "the browser did not come back in time".into(),
                });
            }
        };
        let traded = async {
            match self.kind {
                Kind::Google => {
                    google_trade(session.web, client, &code, &verifier, &redirect, &nonce).await
                }
                Kind::OpenRouter => {
                    let body = Body::Json(json!({
                        "code": code,
                        "code_verifier": verifier,
                        "code_challenge_method": "S256",
                    }));
                    let reply = session.web.call(&at(issuer, self.token), &[], body).await?;
                    self.settle(session, issuer, &reply).await
                }
                Kind::Anthropic => {
                    let reply = self
                        .anthropic_exchange(session.web, issuer, &code, &verifier, &redirect)
                        .await?;
                    self.settle(session, issuer, &reply).await
                }
                _ => {
                    let reply = self
                        .trade(session.web, issuer, &code, &verifier, &redirect)
                        .await?;
                    self.settle(session, issuer, &reply).await
                }
            }
        }
        .await;
        if let Some(mut browser) = waiting {
            browser.done(traded.is_ok()).await;
        }
        traded
    }

    /// Browser, or a code copied from Anthropic's own page when nothing here can listen.
    async fn anthropic(
        &self,
        session: &Session<'_>,
        issuer: &str,
        client: &Client,
    ) -> Result<Stored, AiError> {
        let browser = self
            .browser
            .as_ref()
            .ok_or_else(|| AiError::config("sign-in: this flow has no way in"))?;
        let way = session
            .need(Question {
                options: [
                    ("browser", "Sign in with a browser on this machine"),
                    ("copy_code", "Copy a code from the browser"),
                ]
                .map(|(id, label)| (id.to_owned(), label.to_owned()))
                .into(),
                ..asking(&format!("How do you want to sign in to {}?", self.name))
            })
            .await?;
        match way.as_str() {
            "browser" => self.browse(session, browser, issuer, client).await,
            "copy_code" => self.anthropic_copy(session, issuer).await,
            _ => Err(AiError::config("sign-in: choose `browser` or `copy_code`")),
        }
    }

    /// Anthropic shows the code itself. There is no redirect to this machine.
    async fn anthropic_copy(&self, session: &Session<'_>, issuer: &str) -> Result<Stored, AiError> {
        let verifier = random()?;
        let challenge = sha256(&verifier);
        let url = self.authorize_page(
            "https://claude.ai/oauth/authorize",
            self.client_id,
            ANTHROPIC_CODE_PAGE,
            &challenge,
            Some(&verifier),
            None,
        )?;
        session.show(SignInEvent::Open { url })?;
        session.show(SignInEvent::Notice {
            message: "Sign in, then paste the code the page shows.".into(),
        })?;
        let text = session.need(asking("Paste the code here:")).await?;
        let code = pasted(&text, Some(&verifier), true)?;
        let reply = self
            .anthropic_exchange(session.web, issuer, &code, &verifier, ANTHROPIC_CODE_PAGE)
            .await?;
        self.settle(session, issuer, &reply).await
    }

    /// Trades an authorization code at Anthropic's token endpoint. The body is JSON, and `state`
    /// is the verifier.
    async fn anthropic_exchange(
        &self,
        web: &Web,
        issuer: &str,
        code: &str,
        verifier: &str,
        redirect: &str,
    ) -> Result<Reply, AiError> {
        let body = Body::Json(json!({
            "grant_type": "authorization_code",
            "client_id": self.client_id,
            "code": code,
            "state": verifier,
            "redirect_uri": redirect,
            "code_verifier": verifier,
        }));
        web.call(&at(issuer, self.token), &[], body).await
    }

    /// The page a browser sign-in opens. `state` is omitted for a provider that sends none back.
    fn authorize_page(
        &self,
        authorize: &str,
        client_id: &str,
        redirect: &str,
        challenge: &str,
        state: Option<&str>,
        nonce: Option<&str>,
    ) -> Result<String, AiError> {
        let mut page = trusted(authorize)
            .ok_or_else(|| AiError::protocol("sign-in: the page to open is not an https one"))?;
        let mut query = vec![
            ("code_challenge", challenge),
            ("code_challenge_method", "S256"),
        ];
        if let Some(state) = state {
            query.extend([
                ("response_type", "code"),
                ("client_id", client_id),
                ("redirect_uri", redirect),
                ("scope", self.scope),
                ("state", state),
            ]);
        } else {
            query.push(("callback_url", redirect));
        }
        if let Some(nonce) = nonce {
            query.push(("nonce", nonce));
        }
        query.extend(self.extra);
        page.query_pairs_mut().clear().extend_pairs(query);
        Ok(page.into())
    }

    /// Trades an authorization code at the token endpoint.
    async fn trade(
        &self,
        web: &Web,
        issuer: &str,
        code: &str,
        verifier: &str,
        redirect: &str,
    ) -> Result<Reply, AiError> {
        let fields = [
            ("grant_type", "authorization_code"),
            ("client_id", self.client_id),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect),
        ];
        web.call(&at(issuer, self.token), &[], Body::Form(&fields))
            .await
    }

    /// Turns the token endpoint's reply to a sign-in into what is stored.
    async fn settle(
        &self,
        session: &Session<'_>,
        issuer: &str,
        reply: &Reply,
    ) -> Result<Stored, AiError> {
        if !reply.ok() {
            return Err(reply.failure(&format!("{} did not sign you in", self.name)));
        }
        let token = match self.kind {
            Kind::OpenRouter => {
                return Ok(Stored::Key(StoredKey {
                    key: Secret::new(reply.need("key")?),
                    vars: BTreeMap::new(),
                }));
            }
            Kind::Copilot => {
                let github = Secret::new(reply.need("access_token")?);
                let token = copilot_token(session.web, issuer, github).await?;
                enable_copilot_models(session, &token).await?;
                token
            }
            Kind::Meta => {
                let identity = Secret::new(reply.need("access_token")?);
                meta_key(session.web, issuer, identity).await?
            }
            Kind::Codex => {
                if chatgpt_account(reply.need("access_token")?).is_none() {
                    return Err(AiError::Auth {
                        message: "OpenAI's token names no ChatGPT account".into(),
                    });
                }
                tokens(issuer, reply, None)?
            }
            Kind::Plain | Kind::Google | Kind::Anthropic => tokens(issuer, reply, None)?,
        };
        Ok(Stored::OAuth(token))
    }

    /// Trades a stale token for a new one, once. `Auth` means that signing in again is the only
    /// way on.
    pub(super) async fn refresh(
        &self,
        web: &Web,
        base_url: &str,
        stale: &Token,
    ) -> Result<Token, AiError> {
        self.check(base_url, stale)?;
        let issuer = stale.issuer.as_str();
        match self.kind {
            Kind::Plain | Kind::Codex => {
                let fields = [
                    ("grant_type", "refresh_token"),
                    ("client_id", self.client_id),
                    ("refresh_token", stale.refresh.expose()),
                ];
                let reply = web
                    .call(&at(issuer, self.token), &[], Body::Form(&fields))
                    .await?;
                if !reply.ok() {
                    return Err(reply.failure(&self.refused()));
                }
                tokens(issuer, &reply, Some(stale))
            }
            Kind::Copilot => copilot_token(web, issuer, stale.refresh.clone()).await,
            Kind::Meta => meta_key(web, issuer, stale.refresh.clone()).await,
            Kind::Google => google_refresh(web, stale, &self.refused()).await,
            Kind::OpenRouter => Err(AiError::config("an OpenRouter key is never refreshed")),
            Kind::Anthropic => {
                let body = Body::Json(json!({
                    "grant_type": "refresh_token",
                    "client_id": self.client_id,
                    "refresh_token": stale.refresh.expose(),
                }));
                let reply = web.call(&at(issuer, self.token), &[], body).await?;
                if !reply.ok() {
                    return Err(reply.failure(&self.refused()));
                }
                tokens(issuer, &reply, Some(stale))
            }
        }
    }

    fn refused(&self) -> String {
        format!("the {} sign-in could not be renewed", self.name)
    }

    fn headers(&self) -> &'static [(&'static str, &'static str)] {
        match self.kind {
            Kind::Copilot => &COPILOT_HEADERS[..1],
            _ => &[],
        }
    }
}

/// The tokens in a standard reply. A server that does not rotate the refresh token may leave it
/// out.
fn tokens(issuer: &str, reply: &Reply, stale: Option<&Token>) -> Result<Token, AiError> {
    let refresh = match (reply.text("refresh_token"), stale) {
        (Some(refresh), _) => Secret::new(refresh),
        (None, Some(stale)) => stale.refresh.clone(),
        (None, None) => Secret::new(reply.need("refresh_token")?),
    };
    Ok(Token {
        access: Secret::new(reply.need("access_token")?),
        refresh,
        expires: now() + number(&reply.body["expires_in"]).unwrap_or(3600.0) as u64,
        issuer: issuer.to_owned(),
        base_url: None,
        extra: stale.map(|stale| stale.extra.clone()).unwrap_or_default(),
    })
}

async fn github_host(session: &Session<'_>) -> Result<String, AiError> {
    let answer = session
        .need(asking(
            "Your GitHub Enterprise address, or nothing for github.com:",
        ))
        .await?;
    let answer = match answer.trim() {
        "" => "github.com",
        answer => answer.trim_start_matches("https://"),
    };
    let host = trusted(&format!("https://{answer}"))
        .and_then(|url| Some(format!("https://{}", url.host_str()?)));
    host.ok_or_else(|| AiError::config("sign-in: that is not the address of a GitHub server"))
}

/// A host on its own, as a token may name one.
fn is_host(text: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-';
    !text.is_empty() && text.chars().all(plain)
}

/// GitHub's own token does not expire here, so it is what refreshes the Copilot token.
async fn copilot_token(web: &Web, issuer: &str, github: Secret) -> Result<Token, AiError> {
    let host = issuer.trim_start_matches("https://");
    let bearer = format!("Bearer {}", github.expose());
    let mut headers = vec![("authorization", bearer.as_str())];
    headers.extend(COPILOT_HEADERS);
    let url = format!("https://api.{host}/copilot_internal/v2/token");
    let reply = web.call(&url, &headers, Body::None).await?;
    if !reply.ok() {
        return Err(reply.failure("GitHub gave no Copilot token"));
    }
    let access = reply.need("token")?;
    let expires = number(&reply.body["expires_at"])
        .ok_or_else(|| AiError::protocol("sign-in: the reply has no expires_at"))?;
    // The token itself says which proxy serves this account; its API is beside it.
    let served = access
        .split(';')
        .find_map(|part| part.strip_prefix("proxy-ep="))
        .filter(|proxy| is_host(proxy))
        .map(|proxy| match proxy.strip_prefix("proxy.") {
            Some(rest) => format!("https://api.{rest}"),
            None => format!("https://{proxy}"),
        });
    let base_url = served.or((host != "github.com").then(|| format!("https://copilot-api.{host}")));
    Ok(Token {
        access: Secret::new(access),
        refresh: github,
        expires: expires as u64,
        issuer: issuer.to_owned(),
        base_url,
        extra: BTreeMap::new(),
    })
}

/// Some Copilot models answer only once their policy is accepted. The sign-in holds without them,
/// so a failure here is only told.
async fn enable_copilot_models(session: &Session<'_>, token: &Token) -> Result<(), AiError> {
    let base_url = token.base_url.as_deref().unwrap_or(COPILOT_BASE_URL);
    let bearer = format!("Bearer {}", token.access.expose());
    let mut headers = vec![("authorization", bearer.as_str())];
    headers.extend(COPILOT_HEADERS);
    headers.push(("x-github-api-version", "2026-06-01"));
    let url = format!("{base_url}/models");
    let listed = match session.web.call(&url, &headers, Body::None).await {
        Ok(reply) if reply.ok() => reply.body,
        _ => {
            return session.show(SignInEvent::Notice {
                message: "Copilot did not list its models, so none was switched on. Some may have to be switched on at github.com.".into(),
            });
        }
    };
    let models: Vec<&Value> = listed["data"].as_array().into_iter().flatten().collect();
    let models = models
        .into_iter()
        .filter(|model| model["capabilities"]["supports"]["tool_calls"] != json!(false));
    let models: Vec<&Value> = models.collect();
    let picked = |model: &Value| model["model_picker_enabled"] == json!(true);
    // Some individual accounts have every model unpicked, though their policies are fine.
    let any = base_url == COPILOT_BASE_URL
        && !models
            .iter()
            .any(|model| picked(model) && model["policy"]["state"] != json!("disabled"));
    let known = crate::Catalog::load("")?;
    let wanted = models.iter().filter_map(|model| {
        let id = model["id"].as_str()?;
        let open = model["policy"]["state"] == json!("unconfigured") && (any || picked(model));
        (open && known.resolve(&format!("github-copilot/{id}")).is_ok()).then_some(id)
    });
    headers.pop();
    headers.extend([
        ("openai-intent", "chat-policy"),
        ("x-interaction-type", "chat-policy"),
    ]);
    let mut left = Vec::new();
    for id in wanted {
        let url = format!("{base_url}/models/{id}/policy");
        let body = Body::Json(json!({"state": "enabled"}));
        match session.web.call(&url, &headers, body).await {
            Ok(reply) if reply.ok() => {}
            _ => left.push(id),
        }
    }
    if left.is_empty() {
        return Ok(());
    }
    session.show(SignInEvent::Notice {
        message: format!(
            "Copilot did not switch on {}. Accept their terms at github.com to use them.",
            left.join(", ")
        ),
    })
}

/// Meta's identity token opens no model, but mints a key that does. It cannot be renewed itself.
async fn meta_key(web: &Web, issuer: &str, identity: Secret) -> Result<Token, AiError> {
    let bearer = format!("Bearer {}", identity.expose());
    let headers = [
        ("authorization", bearer.as_str()),
        ("x-api-version", "1.0.0"),
    ];
    let url = "https://api.meta.ai/muse-code/key";
    let reply = web.call(url, &headers, Body::Json(json!({}))).await?;
    if !reply.ok() {
        return Err(reply.failure("Meta gave no key"));
    }
    let Some(key) = reply.text("api_key") else {
        let setup = reply.text("action_url").and_then(trusted);
        let setup = setup.map_or(String::new(), |url| format!(": finish the setup at {url}"));
        return Err(AiError::Auth {
            message: format!("Meta gave no key{setup}"),
        });
    };
    Ok(Token {
        access: Secret::new(key),
        refresh: identity,
        expires: now() + META_KEY_LIFETIME,
        issuer: issuer.to_owned(),
        base_url: None,
        extra: BTreeMap::new(),
    })
}

/// Google approves each app's client on its own, so there is none to ship.
async fn own_client(session: &Session<'_>) -> Result<Client, AiError> {
    let mut parts = Vec::new();
    for (name, what, secret) in [
        ("GOOGLE_AI_ULTRA_CLIENT_ID", "client id", false),
        ("GOOGLE_AI_ULTRA_CLIENT_SECRET", "client secret", true),
    ] {
        let value = match (session.var)(name) {
            Some(value) => value,
            None => {
                let question = Question {
                    secret,
                    ..asking(&format!(
                        "The {what} of your own Google desktop app, approved for the AI Ultra plan ({name}):"
                    ))
                };
                session.need(question).await?.trim().to_owned()
            }
        };
        if value.is_empty() {
            return Err(AiError::Auth {
                message: format!("Google AI Ultra needs a {what} of your own ({name})"),
            });
        }
        parts.push(value);
    }
    let secret = parts.pop();
    Ok(Client {
        id: parts.pop().unwrap_or_default(),
        secret,
    })
}

const GOOGLE_TOKEN: &str = "https://oauth2.googleapis.com/token";

async fn google_trade(
    web: &Web,
    client: &Client,
    code: &str,
    verifier: &str,
    redirect: &str,
    nonce: &str,
) -> Result<Stored, AiError> {
    let key = ProofKey::generate()?;
    // Google wants the code's hash as this proof's id; any other burns the code.
    let proof = key.prove(GOOGLE_TOKEN, &sha256(code), None, now())?;
    let secret = client.secret.as_deref().unwrap_or_default();
    let fields = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("code_verifier", verifier),
        ("redirect_uri", redirect),
        ("client_id", &client.id),
        ("client_secret", secret),
    ];
    let reply = web
        .call(GOOGLE_TOKEN, &[("dpop", &proof)], Body::Form(&fields))
        .await?;
    if !reply.ok() {
        return Err(reply.failure("Google did not sign you in"));
    }
    let refuse = |message: &str| AiError::Auth {
        message: message.into(),
    };
    let mut scopes = reply.text("scope").unwrap_or_default().split(' ');
    if !scopes.any(|scope| scope == GOOGLE_QUOTA_SCOPE) {
        return Err(refuse(
            "Google did not grant access to the Google AI Ultra plan",
        ));
    }
    let id = claims(reply.need("id_token")?).unwrap_or(Value::Null);
    let issuer_ok = matches!(
        id["iss"].as_str(),
        Some("https://accounts.google.com" | "accounts.google.com")
    );
    let current = id["exp"].as_u64().is_some_and(|exp| exp + 60 > now());
    if !issuer_ok || id["aud"] != json!(client.id) || id["nonce"] != json!(nonce) || !current {
        return Err(refuse("Google's ID token is not for this sign-in"));
    }
    let mut token = tokens("https://oauth2.googleapis.com", &reply, None)?;
    token.extra = BTreeMap::from([
        ("client_id".into(), Secret::new(&client.id)),
        ("client_secret".into(), Secret::new(secret)),
        ("proof_key".into(), key.store()),
    ]);
    Ok(Stored::OAuth(token))
}

async fn google_refresh(web: &Web, stale: &Token, refused: &str) -> Result<Token, AiError> {
    let extra = |name: &str| {
        stale.extra.get(name).ok_or_else(|| AiError::Auth {
            message: format!("{refused}: the stored one is incomplete"),
        })
    };
    let key = ProofKey::load(extra("proof_key")?)?;
    let fields = [
        ("grant_type", "refresh_token"),
        ("refresh_token", stale.refresh.expose()),
        ("client_id", extra("client_id")?.expose()),
        ("client_secret", extra("client_secret")?.expose()),
    ];
    let mut nonce = stale.extra.get("nonce").map(|n| n.expose().to_owned());
    let mut clock = None;
    let mut tries = 0;
    loop {
        tries += 1;
        let at = clock.unwrap_or_else(now);
        let proof = key.prove(GOOGLE_TOKEN, &random()?, nonce.as_deref(), at)?;
        let reply = web
            .call(GOOGLE_TOKEN, &[("dpop", &proof)], Body::Form(&fields))
            .await?;
        // Two rejections pass when tried again: a nonce that is missing or old, and a
        // clock ahead of Google's.
        match reply.error() {
            "use_dpop_nonce" if tries < 3 && reply.nonce.is_some() && reply.nonce != nonce => {
                nonce = reply.nonce;
                continue;
            }
            "invalid_dpop_proof" if clock.is_none() && reply.date.is_some() => {
                clock = reply.date;
                continue;
            }
            _ => {}
        }
        if !reply.ok() {
            return Err(reply.failure(refused));
        }
        let mut token = tokens(&stale.issuer, &reply, Some(stale))?;
        if let Some(nonce) = reply.nonce.or(nonce) {
            token.extra.insert("nonce".into(), Secret::new(nonce));
        }
        return Ok(token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_login_in_the_catalog_has_a_flow_and_every_flow_a_provider() {
        let catalog = crate::Catalog::load("").unwrap();
        let mut logins: Vec<&str> = catalog
            .providers()
            .filter_map(|provider| provider.endpoint.login.as_deref())
            .collect();
        let mut flows: Vec<&str> = FLOWS.iter().map(|flow| flow.login).collect();
        logins.sort_unstable();
        flows.sort_unstable();
        assert_eq!(logins, flows);
    }
}
