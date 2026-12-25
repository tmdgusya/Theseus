//! The Responses API with server-sent events: `openai-responses` (OpenAI and the servers that
//! speak its protocol), `azure-openai-responses`, and `openai-codex-responses` (the ChatGPT
//! backend a plan signs in to).
//!
//! Nothing is stored on the server: every request carries the whole conversation, with the
//! model's encrypted reasoning handed back as it came.

mod request;
mod wire;

use reqwest::Url;
use serde_json::{Value, json};

use crate::adapter::{Adapter, Request};
use crate::auth::Credential;
use crate::azure;
use crate::error::AiError;
use crate::headers;
use crate::http::{HttpCall, bearer};
use crate::model::{Model, SessionFormat};
use crate::project::apply_extra;
use crate::types::ApiId;

use request::{Dialect, cache_key, request_body};
use wire::ResponsesWire;

const COPILOT: &str = "github-copilot";
const CLOUDFLARE_GATEWAY: &str = "cloudflare-ai-gateway";

pub(crate) struct OpenAiResponses;

impl Adapter for OpenAiResponses {
    const ID: ApiId = ApiId::OPENAI_RESPONSES;
    type Wire = ResponsesWire;

    fn call(&self, r: &Request<'_>, warnings: &mut Vec<String>) -> Result<HttpCall, AiError> {
        let provider = r.model.provider.0.as_str();
        let dialect = Dialect {
            model: &r.model.id,
            // Copilot reads a tool without `strict` as a strict one and fills in arguments the model
            // left out, so whoever takes the field is told. The others are not known to take it.
            strict: matches!(provider, "openai" | COPILOT | CLOUDFLARE_GATEWAY)
                .then_some(json!(false)),
            output_cap: !chatgpt_sign_in(r),
            thinking_off: provider != COPILOT,
        };
        let mut body = request_body(r, &dialect, warnings);
        apply_extra(&mut body, r.options, &Self::ID, warnings);
        let mut defaults = session_headers(r);
        defaults.extend(headers::copilot(r.model, r.context));
        HttpCall::new(
            r.access,
            "/responses",
            headers::key(r.model, bearer),
            &defaults,
            &body,
        )
    }

    fn wire(&self, _: &Model) -> ResponsesWire {
        ResponsesWire::default()
    }
}

pub(crate) struct AzureOpenAiResponses;

impl Adapter for AzureOpenAiResponses {
    const ID: ApiId = ApiId::AZURE_OPENAI_RESPONSES;
    type Wire = ResponsesWire;

    fn call(&self, r: &Request<'_>, warnings: &mut Vec<String>) -> Result<HttpCall, AiError> {
        let dialect = Dialect {
            model: azure::deployment(r.access, &r.model.id).unwrap_or(&r.model.id),
            strict: Some(json!(false)),
            output_cap: true,
            thinking_off: true,
        };
        let mut body = request_body(r, &dialect, warnings);
        apply_extra(&mut body, r.options, &Self::ID, warnings);
        let mut call = HttpCall::new(r.access, "", |key| ("api-key", key.to_owned()), &[], &body)?;
        let version = r.access.vars.get("AZURE_OPENAI_API_VERSION");
        call.url = azure_url(&r.access.base_url, version.map_or("v1", String::as_str))?;
        Ok(call)
    }

    fn wire(&self, _: &Model) -> ResponsesWire {
        ResponsesWire::default()
    }
}

pub(crate) struct OpenAiCodexResponses;

impl Adapter for OpenAiCodexResponses {
    const ID: ApiId = ApiId::OPENAI_CODEX_RESPONSES;
    type Wire = ResponsesWire;

    fn call(&self, r: &Request<'_>, warnings: &mut Vec<String>) -> Result<HttpCall, AiError> {
        let account = |name: &String| name.eq_ignore_ascii_case("chatgpt-account-id");
        if !r.access.headers.keys().any(account) {
            return Err(AiError::Auth {
                message: "no ChatGPT account id came with the credential; sign in again".into(),
            });
        }
        let dialect = Dialect {
            model: &r.model.id,
            strict: Some(Value::Null),
            output_cap: true,
            thinking_off: true,
        };
        let mut body = request_body(r, &dialect, warnings);
        body["text"] = json!({"verbosity": "low"});
        body["tool_choice"] = json!("auto");
        body["parallel_tool_calls"] = json!(true);
        apply_extra(&mut body, r.options, &Self::ID, warnings);

        let mut headers = vec![
            ("originator", "theseus".to_owned()),
            (
                "user-agent",
                concat!("theseus/", env!("CARGO_PKG_VERSION")).to_owned(),
            ),
            ("openai-beta", "responses=experimental".to_owned()),
        ];
        let session = r.options.session.as_deref().map(cache_key);
        if let Some(session) = session {
            headers.extend([
                ("session-id", session.clone()),
                ("x-client-request-id", session),
            ]);
        }
        let base = r.access.base_url.trim_end_matches('/');
        let path = if base.ends_with("/codex/responses") {
            ""
        } else if base.ends_with("/codex") {
            "/responses"
        } else {
            "/codex/responses"
        };
        HttpCall::new(r.access, path, bearer, &headers, &body)
    }

    fn wire(&self, _: &Model) -> ResponsesWire {
        ResponsesWire::default()
    }
}

/// Whether this goes to OpenAI with a "Sign in with ChatGPT" token, which takes fewer fields. An
/// API key starts with `sk-`.
fn chatgpt_sign_in(r: &Request<'_>) -> bool {
    r.model.provider.0 == "openai"
        && r.access.base_url.trim_end_matches('/') == "https://api.openai.com/v1"
        && match &r.access.credential {
            Credential::Bearer(_) => true,
            Credential::Key(key) => !key.expose().starts_with("sk-"),
            Credential::None | Credential::Aws { .. } => false,
        }
}

/// The headers that keep a conversation on one server. This protocol always sends them, and
/// spells the session one with a dash.
fn session_headers(r: &Request<'_>) -> Vec<(&'static str, String)> {
    let Some(session) = &r.options.session else {
        return Vec::new();
    };
    let default = if r.access.base_url.contains("openrouter.ai") {
        SessionFormat::OpenRouter
    } else {
        SessionFormat::OpenAi
    };
    let format = r.model.compat.session_format.unwrap_or(default);
    let mut names = match format {
        SessionFormat::OpenRouter => vec!["x-session-id"],
        SessionFormat::OpenAi => vec!["session-id", "x-client-request-id"],
        SessionFormat::OpenAiNoSession | SessionFormat::OpenCode => vec!["x-client-request-id"],
        SessionFormat::Affinity => vec!["x-session-affinity"],
    };
    // OpenCode routes by a header of its own, beside whichever ones its models name.
    if matches!(r.model.provider.0.as_str(), "opencode" | "opencode-go") {
        names.push("x-opencode-session");
    }
    names
        .into_iter()
        .map(|name| (name, session.clone()))
        .collect()
}

/// The responses endpoint under `base`, whose own query (a proxy's) stays. An api version written
/// there wins.
fn azure_url(base: &str, version: &str) -> Result<String, AiError> {
    let invalid = || AiError::config("the Azure OpenAI base URL is not a URL");
    let mut url = Url::parse(base).map_err(|_| invalid())?;
    url.path_segments_mut()
        .map_err(|()| invalid())?
        .pop_if_empty()
        .push("responses");
    if !url.query_pairs().any(|(name, _)| name == "api-version") {
        url.query_pairs_mut().append_pair("api-version", version);
    }
    Ok(url.into())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::api::Options;
    use crate::auth::{Access, Auth, Keyring, Secret};
    use crate::catalog::Catalog;
    use crate::types::{Context, Message};

    fn call(
        model: &Model,
        access: &Access,
        options: &Options,
    ) -> (Result<HttpCall, AiError>, Vec<String>) {
        let context = Context {
            messages: vec![Message::user("hi")],
            ..Context::default()
        };
        let request = Request {
            model,
            access,
            context: &context,
            options,
        };
        let mut warnings = Vec::new();
        let call = match model.api.as_str() {
            "openai-responses" => OpenAiResponses.call(&request, &mut warnings),
            "azure-openai-responses" => AzureOpenAiResponses.call(&request, &mut warnings),
            "openai-codex-responses" => OpenAiCodexResponses.call(&request, &mut warnings),
            other => panic!("{other} is not a Responses api"),
        };
        (call, warnings)
    }

    fn body(call: HttpCall) -> Value {
        serde_json::from_slice(&call.body).unwrap()
    }

    #[tokio::test]
    async fn every_bundled_model_builds_its_call() {
        let keyring = Keyring::with_env(|name| {
            let set = name.ends_with("_API_KEY") || name.ends_with("_TOKEN");
            let part = name.ends_with("_ID") || name.ends_with("_NAME");
            (set || part).then(|| "fake".to_owned())
        });
        let mut counts = BTreeMap::new();
        for model in Catalog::load("").unwrap().models() {
            if !model.api.as_str().ends_with("-responses") {
                continue;
            }
            let mut model = model.clone();
            if model.api == ApiId::OPENAI_CODEX_RESPONSES {
                // What signing in provides.
                model.endpoint.auth = Auth::Key(Secret::new("fake"));
                let account = ("chatgpt-account-id".to_owned(), "acct".to_owned());
                model.endpoint.headers.extend([account]);
            }
            let name = format!("{}/{}", model.provider, model.id);
            let access = keyring.access(&model, &CancellationToken::new()).await;
            let access = access.unwrap_or_else(|e| panic!("{name}: {e}"));
            for level in model.thinking.iter().copied().map(Some).chain([None]) {
                let options = Options {
                    thinking: level,
                    session: Some("s-1".into()),
                    ..Options::default()
                };
                let (call, warnings) = call(&model, &access, &options);
                let call = call.unwrap_or_else(|e| panic!("{name}: {e}"));
                assert!(
                    Url::parse(&call.url).is_ok_and(|url| url.scheme() == "https"
                        && url.path().ends_with("/responses")
                        && !call.url.contains(['{', '}'])),
                    "{name}: {}",
                    call.url
                );
                assert!(
                    call.headers.values().any(|value| value.is_sensitive()),
                    "{name} sends no key"
                );
                let body = body(call);
                assert_eq!(
                    (&body["model"], &body["store"]),
                    (&json!(model.id), &json!(false))
                );
                let told = !warnings.is_empty();
                assert_eq!(
                    body["reasoning"]["effort"].is_string(),
                    level.is_some() && !told,
                    "{name} at {level:?}: {warnings:?}"
                );
            }
            *counts.entry(model.api.to_string()).or_insert(0) += 1;
        }
        assert_eq!(
            counts,
            BTreeMap::from([
                ("azure-openai-responses".to_owned(), 39),
                ("openai-codex-responses".to_owned(), 11),
                ("openai-responses".to_owned(), 129),
            ])
        );
    }

    #[test]
    fn a_chatgpt_token_sends_no_output_cap() {
        let catalog = Catalog::load("").unwrap();
        let mut models = catalog.models();
        let model = models.find(|model| model.provider.0 == "openai").unwrap();
        let options = Options {
            max_output: Some(1000),
            ..Options::default()
        };
        for (key, cap, warned) in [
            ("sk-proj-test", json!(1000), 0),
            ("chatgpt-token", Value::Null, 1),
        ] {
            let access = Access {
                base_url: model.endpoint.base_url.clone(),
                credential: Credential::Key(Secret::new(key)),
                headers: BTreeMap::new(),
                vars: BTreeMap::new(),
                source: String::new(),
            };
            let (call, warnings) = call(model, &access, &options);
            assert_eq!(body(call.unwrap())["max_output_tokens"], cap);
            assert_eq!(warnings.len(), warned, "{warnings:?}");
        }
    }

    #[test]
    fn an_azure_url_keeps_a_proxys_query() {
        for (base, url) in [
            (
                "https://r.openai.azure.com/openai/v1",
                "https://r.openai.azure.com/openai/v1/responses?api-version=v1",
            ),
            (
                "https://proxy.example/v1/?custom=true",
                "https://proxy.example/v1/responses?custom=true&api-version=v1",
            ),
            (
                "https://proxy.example?api-version=v2",
                "https://proxy.example/responses?api-version=v2",
            ),
        ] {
            assert_eq!(azure_url(base, "v1").unwrap(), url);
        }
        assert!(matches!(
            azure_url("not-a-url", "v1"),
            Err(AiError::Config { .. })
        ));
    }
}
