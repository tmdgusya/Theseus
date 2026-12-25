//! Request headers that depend on the host or the conversation, whatever the protocol.

use crate::api::Options;
use crate::http::bearer;
use crate::model::{Model, SessionFormat};
use crate::types::{Context, Message, UserContent};

type KeyHeader = fn(&str) -> (&'static str, String);

/// How the host takes an API key: `default` is the api's own way.
pub(crate) fn key(model: &Model, default: KeyHeader) -> KeyHeader {
    match model.provider.0.as_str() {
        "github-copilot" => bearer,
        // The gateway's own key. `authorization` would be read as the key of the provider behind it.
        "cloudflare-ai-gateway" => |key| ("cf-aig-authorization", format!("Bearer {key}")),
        _ => default,
    }
}

/// Headers that keep one conversation on one server, where the provider asks for them.
/// `default` is the api's own form.
pub(crate) fn session(
    model: &Model,
    options: &Options,
    default: SessionFormat,
) -> Vec<(&'static str, String)> {
    let Some(session) = options
        .session
        .as_ref()
        .filter(|_| model.compat.session_headers)
    else {
        return Vec::new();
    };
    let names: &[&'static str] = match model.compat.session_format.unwrap_or(default) {
        SessionFormat::OpenAi => &["session_id", "x-client-request-id", "x-session-affinity"],
        SessionFormat::OpenAiNoSession => &["x-client-request-id", "x-session-affinity"],
        SessionFormat::Affinity => &["x-session-affinity"],
        SessionFormat::OpenRouter => &["x-session-id"],
        SessionFormat::OpenCode => &["x-opencode-session"],
    };
    names.iter().map(|name| (*name, session.clone())).collect()
}

/// What GitHub Copilot wants to know of each request: who started it, and whether it has images.
pub(crate) fn copilot(model: &Model, context: &Context) -> Vec<(&'static str, String)> {
    if model.provider.0 != "github-copilot" {
        return Vec::new();
    }
    let by_user = matches!(context.messages.last(), None | Some(Message::User { .. }));
    let mut headers = vec![
        (
            "x-initiator",
            if by_user { "user" } else { "agent" }.to_owned(),
        ),
        ("openai-intent", "conversation-edits".to_owned()),
    ];
    let images = context.messages.iter().any(|message| match message {
        Message::User { content } | Message::ToolResult { content, .. } => content
            .iter()
            .any(|block| matches!(block, UserContent::Image { .. })),
        Message::Assistant(_) => false,
    });
    if images {
        headers.push(("copilot-vision-request", "true".to_owned()));
    }
    headers
}
