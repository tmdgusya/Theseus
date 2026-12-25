//! A picture in a user message, in the form each provider documents, by protocol. The answer does
//! not matter here, so the server keeps every request and answers with nothing.
//!
//! The forms, as documented on 2026-12-25:
//! - Anthropic: platform.claude.com/docs/en/build-with-claude/vision
//! - OpenAI, for Responses, Codex, Azure and Chat Completions: developers.openai.com/api/docs/guides/images-vision
//! - Google: ai.google.dev/gemini-api/docs/image-understanding, for Vertex and Interactions too
//! - Bedrock: docs.aws.amazon.com/bedrock/latest/APIReference/API_runtime_ImageBlock.html
//! - Mistral: docs.mistral.ai/capabilities/vision
//! - pi-messages: pi's own protocol

mod support;

use std::sync::Arc;

use serde_json::{Value, json};
use support::{Reply, Server, collect, no_retries};
use theseus_ai::{
    Auth, Catalog, Client, Context, Keyring, Message, Modality, Model, Secret, StreamEvent,
    UserContent,
};

const TAG: &str = "[Image 1: error.png]";
const ASKED: &str = "What went wrong here?";

fn look() -> Context {
    let text = |text: &str| UserContent::Text { text: text.into() };
    let image = UserContent::Image {
        mime_type: "image/png".into(),
        data: "aW1n".into(),
    };
    Context {
        system: "You are terse.".into(),
        messages: vec![Message::from(vec![text(TAG), image, text(ASKED)])],
        tools: Vec::new(),
    }
}

/// The first bundled model of this api that takes pictures, at `base_url`.
fn model(api: &str, base_url: &str) -> Model {
    let catalog = Catalog::load("").unwrap();
    let mut model = catalog
        .models()
        .find(|m| m.api.as_str() == api && m.accepts_images())
        .unwrap_or_else(|| panic!("no {api} model takes pictures"))
        .clone();
    model.endpoint.base_url = base_url.into();
    model.endpoint.base_url_env = None;
    model.endpoint.auth = Auth::Key(Secret::new("test-key"));
    // which ChatGPT account, for Codex; no other host minds it
    model
        .endpoint
        .headers
        .insert("chatgpt-account-id".into(), "acct-1".into());
    model
}

/// What was sent, and what was warned about.
async fn sent(api: &str, see: bool) -> (Value, Vec<String>) {
    let server = Server::start(vec![Reply::Stream(String::new())]).await;
    let mut model = model(api, &server.base_url);
    if !see {
        model.input = vec![Modality::Text];
    }
    let client = Client::with_keyring(Arc::new(Keyring::with_env(|name| {
        (name == "GOOGLE_CLOUD_PROJECT" || name == "GOOGLE_CLOUD_LOCATION")
            .then(|| "test".to_owned())
    })));
    let events = collect(&client, &model, &look(), &no_retries(), None).await;
    let warnings = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Warning { message } => Some(message.clone()),
            _ => None,
        })
        .collect();
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "{api}: {events:?}");
    (requests[0].body.clone(), warnings)
}

fn protocols() -> Vec<(&'static str, &'static str, Value)> {
    let responses = json!([
        {"type": "input_text", "text": TAG},
        {"type": "input_image", "detail": "auto", "image_url": "data:image/png;base64,aW1n"},
        {"type": "input_text", "text": ASKED},
    ]);
    let google = json!([
        {"text": TAG},
        {"inlineData": {"mimeType": "image/png", "data": "aW1n"}},
        {"text": ASKED},
    ]);
    vec![
        (
            "anthropic-messages",
            "/messages/0/content",
            json!([
                {"type": "text", "text": TAG},
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "aW1n"}},
                {"type": "text", "text": ASKED},
            ]),
        ),
        (
            "openai-completions",
            "/messages/1/content",
            json!([
                {"type": "text", "text": TAG},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,aW1n"}},
                {"type": "text", "text": ASKED},
            ]),
        ),
        ("openai-responses", "/input/1/content", responses.clone()),
        (
            "azure-openai-responses",
            "/input/1/content",
            responses.clone(),
        ),
        ("openai-codex-responses", "/input/1/content", responses),
        ("google-generative-ai", "/contents/0/parts", google.clone()),
        ("google-vertex", "/contents/0/parts", google),
        (
            "google-interactions",
            "/input/0/content",
            json!([
                {"type": "text", "text": TAG},
                {"type": "image", "data": "aW1n", "mime_type": "image/png"},
                {"type": "text", "text": ASKED},
            ]),
        ),
        (
            "bedrock-converse-stream",
            "/messages/0/content",
            json!([
                {"text": TAG},
                {"image": {"format": "png", "source": {"bytes": "aW1n"}}},
                {"text": ASKED},
            ]),
        ),
        (
            "mistral-conversations",
            "/messages/1/content",
            json!([
                {"type": "text", "text": TAG},
                {"type": "image_url", "image_url": "data:image/png;base64,aW1n"},
                {"type": "text", "text": ASKED},
            ]),
        ),
        (
            "pi-messages",
            "/context/messages/1/content",
            json!([
                {"type": "text", "text": TAG},
                {"type": "image", "data": "aW1n", "mimeType": "image/png"},
                {"type": "text", "text": ASKED},
            ]),
        ),
    ]
}

/// `block` without what a protocol adds to any block: where its prompt cache ends.
fn plain(mut content: Value) -> Value {
    for block in content.as_array_mut().into_iter().flatten() {
        if let Some(block) = block.as_object_mut() {
            block.remove("cache_control");
        }
    }
    content.as_array_mut().into_iter().for_each(|blocks| {
        blocks.retain(|b| b.get("cachePoint").is_none());
    });
    content
}

#[tokio::test]
async fn every_protocol_sends_a_picture_as_its_provider_documents() {
    for (api, at, wanted) in protocols() {
        let (body, warnings) = sent(api, true).await;
        let content = body.pointer(at).cloned().unwrap_or_default();
        assert_eq!(plain(content), wanted, "{api}: {body:#}");
        assert_eq!(warnings, Vec::<String>::new(), "{api}");
    }
    let catalog = Catalog::load("").unwrap();
    for model in catalog.models() {
        let api = model.api.as_str();
        assert!(
            protocols().iter().any(|p| p.0 == api),
            "{api} is not tested"
        );
    }
}

/// The crew never lets it come to this; an adapter still says so rather than send something the
/// model cannot read.
#[tokio::test]
async fn a_model_without_eyes_is_told_and_so_is_the_caller() {
    for (api, ..) in protocols() {
        let (body, warnings) = sent(api, false).await;
        let body = body.to_string();
        assert!(!body.contains("aW1n"), "{api}: {body}");
        assert!(body.contains("[image omitted]"), "{api}: {body}");
        assert!(
            warnings.iter().any(|w| w.contains("no image input")),
            "{api}"
        );
    }
}
