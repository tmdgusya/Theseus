//! Gemini: the Generative Language API, Vertex AI and Interactions.
//!
//! The first two speak `generateContent` and differ in where a call goes. Interactions is a
//! protocol of its own, in [`interactions`].
//!
//! Gemini signs parts of its reply (`thoughtSignature`) and wants each signature back on the same
//! part. A tool call and a thought keep theirs in `opaque`. Text has no such place, so its
//! signature follows it in an empty thinking block, which only the same model ever sees again.

mod interactions;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::adapter::{Adapter, Request};
use crate::api::Options;
use crate::auth::{Access, Credential};
use crate::error::AiError;
use crate::event::{Assembler, BlockKind, Finish};
use crate::http::{HttpCall, SseEvent, Wire};
use crate::model::{Model, SessionFormat, ThinkingFormat, ThinkingLevel};
use crate::project::{
    Replay, apply_extra, assistant_blocks, normalize_tool_id, replayable, thinking_level,
    user_blocks,
};
use crate::types::{ApiId, AssistantMessage, Context, Message, ToolCallId, UserContent};

pub(crate) use interactions::GoogleInteractions;

const MAX_TOOL_ID: usize = 64;
/// The bundled Vertex endpoint. The project's location decides the real host.
const VERTEX_URL: &str = "https://aiplatform.googleapis.com";

pub(crate) struct GoogleGenerativeAi;

impl Adapter for GoogleGenerativeAi {
    const ID: ApiId = ApiId::GOOGLE_GENERATIVE_AI;
    type Wire = GenerateContentWire;

    fn call(&self, r: &Request<'_>, warnings: &mut Vec<String>) -> Result<HttpCall, AiError> {
        let id = &r.model.id;
        let name = if id.starts_with("models/") || id.starts_with("tunedModels/") {
            id.clone()
        } else {
            format!("models/{id}")
        };
        let body = request_body(r.model, r.context, r.options, &Self::ID, warnings);
        google_call(r, &format!("/{name}:streamGenerateContent?alt=sse"), &body)
    }

    fn wire(&self, _: &Model) -> GenerateContentWire {
        GenerateContentWire::default()
    }
}

pub(crate) struct GoogleVertex;

impl Adapter for GoogleVertex {
    const ID: ApiId = ApiId::GOOGLE_VERTEX;
    type Wire = GenerateContentWire;

    fn call(&self, r: &Request<'_>, warnings: &mut Vec<String>) -> Result<HttpCall, AiError> {
        let url = vertex_url(r.access, &r.model.id)?;
        let body = request_body(r.model, r.context, r.options, &Self::ID, warnings);
        let mut call = google_call(r, "", &body)?;
        call.url = url;
        Ok(call)
    }

    fn wire(&self, _: &Model) -> GenerateContentWire {
        GenerateContentWire::default()
    }
}

/// A POST with the key where every Google api takes it.
fn google_call(r: &Request<'_>, path: &str, body: &Value) -> Result<HttpCall, AiError> {
    let compat = &r.model.compat;
    let session = r.options.session.as_deref().filter(|_| {
        compat.session_headers && compat.session_format == Some(SessionFormat::OpenCode)
    });
    let headers: Vec<(&'static str, &str)> = session
        .map(|session| ("x-opencode-session", session))
        .into_iter()
        .collect();
    HttpCall::new(
        r.access,
        path,
        |key| ("x-goog-api-key", key.to_owned()),
        &headers,
        body,
    )
}

/// An API key names its own project, so its calls go to the shared host. A token's calls name the
/// project and location. A base URL of the user's own already says which resources it serves.
fn vertex_url(access: &Access, id: &str) -> Result<String, AiError> {
    let model = if ["publishers/", "projects/", "models/"]
        .iter()
        .any(|prefix| id.starts_with(prefix))
    {
        id.to_owned()
    } else if let Some((publisher, name)) = id.split_once('/') {
        format!("publishers/{publisher}/models/{name}")
    } else {
        format!("publishers/google/models/{id}")
    };
    let method = format!("{model}:streamGenerateContent?alt=sse");
    let base = access.base_url.trim_end_matches('/');
    if base != VERTEX_URL {
        let version = if base.split('/').any(is_api_version) {
            ""
        } else {
            "/v1"
        };
        return Ok(format!("{base}{version}/{method}"));
    }
    if matches!(access.credential, Credential::Key(_)) {
        return Ok(format!("{VERTEX_URL}/v1/{method}"));
    }
    let setting = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| access.vars.get(*name))
            .ok_or_else(|| {
                AiError::config(format!(
                    "Vertex AI without an API key needs {}",
                    names.join(" or ")
                ))
            })
    };
    let project = setting(&["GOOGLE_CLOUD_PROJECT", "GCLOUD_PROJECT"])?;
    let location = setting(&["GOOGLE_CLOUD_LOCATION"])?;
    let host = match location.as_str() {
        "global" => VERTEX_URL.to_owned(),
        "us" | "eu" => format!("https://aiplatform.{location}.rep.googleapis.com"),
        region => format!("https://{region}-aiplatform.googleapis.com"),
    };
    Ok(if model.starts_with("projects/") {
        format!("{host}/v1/{method}")
    } else {
        format!("{host}/v1/projects/{project}/locations/{location}/{method}")
    })
}

/// `v1`, `v1beta`, `v1beta1`.
fn is_api_version(segment: &str) -> bool {
    let Some(rest) = segment.strip_prefix('v') else {
        return false;
    };
    let tail = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    let suffix = tail.strip_prefix("beta").unwrap_or(tail);
    tail.len() < rest.len() && suffix.chars().all(|c| c.is_ascii_digit())
}

fn request_body(
    model: &Model,
    context: &Context,
    options: &Options,
    api: &ApiId,
    warnings: &mut Vec<String>,
) -> Value {
    let mut contents: Vec<Value> = Vec::new();
    for message in context
        .messages
        .iter()
        .filter(|message| replayable(message))
    {
        match message {
            Message::User { content } => {
                let parts: Vec<Value> = user_blocks(content, model, warnings)
                    .iter()
                    .map(|block| user_part(block))
                    .collect();
                if !parts.is_empty() {
                    contents.push(json!({"role": "user", "parts": parts}));
                }
            }
            Message::Assistant(assistant) => {
                let parts = model_parts(assistant, model);
                if !parts.is_empty() {
                    contents.push(json!({"role": "model", "parts": parts}));
                }
            }
            Message::ToolResult {
                call_id,
                tool,
                content,
                is_error,
            } => {
                let mut texts: Vec<String> = Vec::new();
                let mut images: Vec<Value> = Vec::new();
                for block in user_blocks(content, model, warnings) {
                    match block.as_ref() {
                        UserContent::Text { text } => texts.push(text.clone()),
                        image @ UserContent::Image { .. } => images.push(user_part(image)),
                    }
                }
                let text = texts.join("\n");
                let value = match (text.trim().is_empty(), images.is_empty()) {
                    (false, _) => text.as_str(),
                    (true, false) => "(see attached image)",
                    (true, true) => "",
                };
                let key = if *is_error { "error" } else { "output" };
                let mut response = json!({"name": tool, "response": {key: value}});
                if requires_tool_call_id(model) {
                    response["id"] = json!(normalize_tool_id(&call_id.0, MAX_TOOL_ID));
                }
                // Gemini 3 takes images inside the result; before it they need a turn of their own.
                let nested = gemini_major(&model.id).is_none_or(|major| major >= 3);
                if nested && !images.is_empty() {
                    response["parts"] = Value::Array(std::mem::take(&mut images));
                }
                push_tool_response(&mut contents, json!({"functionResponse": response}));
                if !images.is_empty() {
                    images.insert(0, json!({"text": "Tool result image:"}));
                    contents.push(json!({"role": "user", "parts": images}));
                }
            }
        }
    }

    let mut body = json!({"contents": contents});
    if !context.system.is_empty() {
        body["systemInstruction"] = json!({"role": "user", "parts": [{"text": context.system}]});
    }
    if !context.tools.is_empty() {
        let declarations: Vec<Value> = context
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "parametersJsonSchema": const_as_enum(&tool.parameters),
                })
            })
            .collect();
        body["tools"] = json!([{"functionDeclarations": declarations}]);
    }
    let mut config = Map::new();
    if let Some(max_output) = options.max_output {
        config.insert("maxOutputTokens".into(), json!(max_output));
    }
    if !options.stop.is_empty() {
        config.insert("stopSequences".into(), json!(options.stop));
    }
    if let Some(thinking) = thinking_config(model, options.thinking, warnings) {
        config.insert("thinkingConfig".into(), thinking);
    }
    if !config.is_empty() {
        body["generationConfig"] = Value::Object(config);
    }
    apply_extra(&mut body, options, api, warnings);
    body
}

fn user_part(block: &UserContent) -> Value {
    match block {
        UserContent::Text { text } => json!({"text": text}),
        UserContent::Image { mime_type, data } => {
            json!({"inlineData": {"mimeType": mime_type, "data": data}})
        }
    }
}

/// Results of one assistant turn travel together in a single user turn.
fn push_tool_response(contents: &mut Vec<Value>, part: Value) {
    if let Some(Value::Array(parts)) = contents.last_mut().map(|last| &mut last["parts"])
        && parts
            .iter()
            .any(|part| part.get("functionResponse").is_some())
    {
        parts.push(part);
    } else {
        contents.push(json!({"role": "user", "parts": [part]}));
    }
}

fn model_parts(assistant: &AssistantMessage, model: &Model) -> Vec<Value> {
    let mut parts: Vec<Value> = Vec::new();
    let tool_id = |id: &str| normalize_tool_id(id, MAX_TOOL_ID);
    for block in assistant_blocks(assistant, &model.reference(), tool_id) {
        let (mut part, signature) = match block {
            Replay::Text(text) if text.trim().is_empty() => continue,
            Replay::Text(text) => (json!({"text": text}), None),
            Replay::Thinking { text, opaque } => {
                let signature = signature_of(opaque);
                if opaque["thought"] == true {
                    if text.trim().is_empty() && signature.is_none() {
                        continue;
                    }
                    (json!({"thought": true, "text": text}), signature)
                } else {
                    let Some(signature) = signature else { continue };
                    match parts.last_mut() {
                        Some(last) if is_unsigned_text(last) => {
                            last["thoughtSignature"] = json!(signature);
                            continue;
                        }
                        _ => (json!({"text": ""}), Some(signature)),
                    }
                }
            }
            // A call without a signature goes as it is: Google takes one from another model.
            Replay::ToolCall { id, call, opaque } => {
                let args = if call.arguments.is_object() {
                    call.arguments.clone()
                } else {
                    json!({})
                };
                let mut function = json!({"name": call.name, "args": args});
                if requires_tool_call_id(model) {
                    function["id"] = json!(id);
                }
                (
                    json!({"functionCall": function}),
                    opaque.and_then(signature_of),
                )
            }
        };
        if let Some(signature) = signature {
            part["thoughtSignature"] = json!(signature);
        }
        parts.push(part);
    }
    parts
}

fn is_unsigned_text(part: &Value) -> bool {
    part.get("text").is_some()
        && part.get("thought").is_none()
        && part.get("thoughtSignature").is_none()
}

/// The stored signature, if Google would read it: the field is bytes, so anything but base64
/// (standard or URL-safe) fails the whole request.
fn signature_of(opaque: &Value) -> Option<&str> {
    let signature = opaque["thoughtSignature"].as_str()?;
    let digits = signature
        .strip_suffix("==")
        .or_else(|| signature.strip_suffix('='))
        .unwrap_or(signature);
    let valid = !digits.is_empty()
        && signature.len().is_multiple_of(4)
        && digits
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/_-".contains(&b));
    valid.then_some(signature)
}

/// The thinking a request asks for, by level or by token budget as the model takes it.
fn thinking_config(
    model: &Model,
    requested: Option<ThinkingLevel>,
    warnings: &mut Vec<String>,
) -> Option<Value> {
    let level = thinking_level(model, requested, warnings)?;
    let by_level = match model.compat.thinking_format {
        Some(format) => format == ThinkingFormat::Level,
        None => takes_thinking_level(&model.id),
    };
    let mut config = match level {
        ThinkingLevel::Off => return Some(json!({"thinkingBudget": 0})),
        level if by_level => {
            json!({"thinkingLevel": model.thinking_word(level).to_uppercase()})
        }
        level => {
            if level > ThinkingLevel::High {
                warnings.push(format!(
                    "model {} has no thinking budget above high; used high",
                    model.id
                ));
            }
            json!({"thinkingBudget": budget_tokens(&model.id, level)})
        }
    };
    // Where thinking cannot be turned off, the lowest level stands in and its thoughts stay out.
    if requested != Some(ThinkingLevel::Off) {
        config["includeThoughts"] = json!(true);
    }
    Some(config)
}

/// -1 leaves the budget to the model.
fn budget_tokens(id: &str, level: ThinkingLevel) -> i32 {
    let (minimal, high) = if id.contains("2.5-pro") {
        (128, 32768)
    } else if id.contains("2.5-flash-lite") {
        (512, 24576)
    } else if id.contains("2.5-flash") {
        (128, 24576)
    } else {
        return -1;
    };
    match level {
        ThinkingLevel::Off => 0,
        ThinkingLevel::Minimal => minimal,
        ThinkingLevel::Low => 2048,
        ThinkingLevel::Medium => 8192,
        ThinkingLevel::High | ThinkingLevel::XHigh | ThinkingLevel::Max => high,
    }
}

/// For a model whose catalog entry does not say: Gemini 3 Pro and Flash, Gemini 4 on, Gemma 4.
fn takes_thinking_level(id: &str) -> bool {
    let id = id.to_lowercase();
    let gemini_3 = id.match_indices("gemini-3").any(|(at, prefix)| {
        let rest = &id[at + prefix.len()..];
        let rest = match rest.strip_prefix('.') {
            Some(minor) => minor.trim_start_matches(|c: char| c.is_ascii_digit()),
            None => rest,
        };
        rest.starts_with("-pro") || rest.starts_with("-flash")
    });
    gemini_3
        || gemini_major(&id).is_some_and(|major| major >= 4)
        || id == "gemini-flash-latest"
        || id == "gemini-flash-lite-latest"
        || id.contains("gemma-4")
        || id.contains("gemma4")
}

fn requires_tool_call_id(model: &Model) -> bool {
    model.compat.requires_tool_call_id.unwrap_or_else(|| {
        model.id.starts_with("claude-")
            || model.id.starts_with("gpt-oss-")
            || gemini_major(&model.id).is_some_and(|major| major >= 3)
    })
}

/// 4 for `gemini-4-argon`, wherever the name stands in the id.
fn gemini_major(id: &str) -> Option<u32> {
    let id = id.to_lowercase();
    id.match_indices("gemini-").find_map(|(at, prefix)| {
        let rest = &id[at + prefix.len()..];
        let rest = rest.strip_prefix("live-").unwrap_or(rest);
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest[..end].parse().ok()
    })
}

/// Gemini ignores `const` in a schema but honors `enum`, so a constant goes as an enum of one.
/// Only schemas are rewritten, never the data under keywords such as `default`.
fn const_as_enum(schema: &Value) -> Value {
    let schema = match schema {
        Value::Array(items) => return items.iter().map(const_as_enum).collect(),
        Value::Object(schema) => schema,
        other => return other.clone(),
    };
    let mut out: Map<String, Value> = schema
        .iter()
        .map(|(key, value)| {
            let value = match (key.as_str(), value) {
                (
                    "properties" | "patternProperties" | "$defs" | "definitions"
                    | "dependentSchemas" | "dependencies",
                    Value::Object(named),
                ) => named
                    .iter()
                    .map(|(name, schema)| (name.clone(), const_as_enum(schema)))
                    .collect(),
                (
                    "additionalProperties"
                    | "unevaluatedProperties"
                    | "propertyNames"
                    | "items"
                    | "prefixItems"
                    | "additionalItems"
                    | "unevaluatedItems"
                    | "contains"
                    | "allOf"
                    | "anyOf"
                    | "oneOf"
                    | "not"
                    | "if"
                    | "then"
                    | "else"
                    | "contentSchema",
                    value,
                ) => const_as_enum(value),
                (_, value) => value.clone(),
            };
            (key.clone(), value)
        })
        .collect();
    if !out.contains_key("enum")
        && matches!(out.get("const"), Some(Value::String(_) | Value::Number(_)))
        && let Some(value) = out.remove("const")
    {
        out.insert("enum".into(), json!([value]));
    }
    Value::Object(out)
}

fn str_at<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// The error object a stream may carry in place of an event.
fn provider_error(error: &Value) -> AiError {
    AiError::Provider {
        message: error["message"]
            .as_str()
            .unwrap_or("unknown error")
            .to_owned(),
    }
}

fn read_json(event: &SseEvent) -> Result<Value, AiError> {
    serde_json::from_str(&event.data)
        .map_err(|e| AiError::protocol(format!("unreadable chunk: {e}")))
}

/// An id for a call Google sent without one. It must not repeat within a transcript, which may
/// have been stored by an earlier process.
fn new_call_id(name: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    format!("{name}_{millis}_{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Reads `generateContent` chunks to the end of the body, which is the protocol's only end mark.
/// Parts have no boundaries, so a text or thought closes when a part of another kind arrives.
#[derive(Default)]
pub(crate) struct GenerateContentWire {
    open: Option<OpenPart>,
    next_key: u64,
    call_ids: Vec<String>,
    finish_reason: Option<String>,
    prompt_blocked: bool,
}

struct OpenPart {
    key: u64,
    thought: bool,
    signature: Option<String>,
}

impl GenerateContentWire {
    fn begin(&mut self, asm: &mut Assembler, kind: BlockKind) -> u64 {
        let key = self.next_key;
        self.next_key += 1;
        asm.begin(key, kind);
        key
    }

    fn close(&mut self, asm: &mut Assembler) {
        let Some(open) = self.open.take() else { return };
        if open.thought {
            let mut opaque = json!({"thought": true});
            if let Some(signature) = open.signature {
                opaque["thoughtSignature"] = json!(signature);
            }
            asm.set_opaque(open.key, opaque);
            asm.end(open.key);
        } else {
            asm.end(open.key);
            if let Some(signature) = open.signature {
                self.sign_text(asm, &signature);
            }
        }
    }

    /// Keeps the signature of the text before it.
    fn sign_text(&mut self, asm: &mut Assembler, signature: &str) {
        let key = self.begin(asm, BlockKind::Thinking);
        asm.set_opaque(key, json!({"thoughtSignature": signature}));
        asm.end(key);
    }

    fn text(&mut self, asm: &mut Assembler, part: &Value) {
        let thought = part["thought"] == true;
        let (text, signature) = (str_at(part, "text"), str_at(part, "thoughtSignature"));
        if text.is_empty() && signature.is_empty() {
            return;
        }
        if self
            .open
            .as_ref()
            .is_none_or(|open| open.thought != thought)
        {
            self.close(asm);
            if text.is_empty() && !thought {
                return self.sign_text(asm, signature);
            }
            let kind = if thought {
                BlockKind::Thinking
            } else {
                BlockKind::Text
            };
            self.open = Some(OpenPart {
                key: self.begin(asm, kind),
                thought,
                signature: None,
            });
        }
        if let Some(open) = &mut self.open {
            asm.delta(open.key, text);
            // Later deltas of a part may leave the signature out.
            if !signature.is_empty() {
                open.signature = Some(signature.to_owned());
            }
        }
    }

    fn tool_call(&mut self, asm: &mut Assembler, part: &Value) {
        self.close(asm);
        let call = &part["functionCall"];
        let name = str_at(call, "name").to_owned();
        let id = match str_at(call, "id") {
            id if id.is_empty() || self.call_ids.iter().any(|seen| seen == id) => {
                new_call_id(&name)
            }
            id => id.to_owned(),
        };
        self.call_ids.push(id.clone());
        let id = ToolCallId(id);
        let key = self.begin(asm, BlockKind::ToolCall { id, name });
        match &call["args"] {
            Value::Null => asm.delta(key, "{}"),
            args => asm.delta(key, &args.to_string()),
        }
        if let Some(signature) = part["thoughtSignature"].as_str() {
            asm.set_opaque(key, json!({"thoughtSignature": signature}));
        }
        asm.end(key);
    }
}

impl Wire for GenerateContentWire {
    fn on_event(
        &mut self,
        event: SseEvent,
        asm: &mut Assembler,
    ) -> Result<Option<Finish>, AiError> {
        let chunk = read_json(&event)?;
        if let Some(error) = chunk.get("error") {
            return Err(provider_error(error));
        }
        asm.set_response_id(chunk["responseId"].as_str().filter(|id| !id.is_empty()));
        self.prompt_blocked |= chunk["promptFeedback"]["blockReason"].is_string();
        let candidate = &chunk["candidates"][0];
        for part in candidate["content"]["parts"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if part["functionCall"].is_object() {
                self.tool_call(asm, part);
            } else {
                self.text(asm, part);
            }
        }
        if let Some(reason) = candidate["finishReason"].as_str() {
            self.finish_reason = Some(reason.to_owned());
        }
        if let Some(usage) = chunk.get("usageMetadata").filter(|usage| usage.is_object()) {
            let count = |name: &str| usage[name].as_u64().unwrap_or_default();
            let cached = count("cachedContentTokenCount");
            let slot = asm.usage_mut();
            slot.input = count("promptTokenCount").saturating_sub(cached);
            slot.cache_read = cached;
            slot.output = count("candidatesTokenCount") + count("thoughtsTokenCount");
        }
        Ok(None)
    }

    fn on_eof(&mut self, asm: &mut Assembler) -> Result<Finish, AiError> {
        self.close(asm);
        match self.finish_reason.as_deref() {
            Some("STOP") => Ok(Finish::Stop),
            Some("MAX_TOKENS" | "CONTINUATION") => Ok(Finish::Length),
            Some(
                "SAFETY"
                | "BLOCKLIST"
                | "PROHIBITED_CONTENT"
                | "SPII"
                | "RECITATION"
                | "MODEL_ARMOR"
                | "IMAGE_SAFETY"
                | "IMAGE_PROHIBITED_CONTENT"
                | "IMAGE_RECITATION",
            ) => Ok(Finish::Refusal),
            Some(reason) => Err(AiError::Provider {
                message: format!("the model stopped with {reason}"),
            }),
            None if self.prompt_blocked => Ok(Finish::Refusal),
            None => Err(AiError::protocol("stream ended before a finishReason")),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::auth::{Auth, Keyring, Secret};
    use crate::catalog::Catalog;

    fn model(id: &str, extra: &str) -> Model {
        let toml = format!(
            "[providers.p]\napi = \"google-generative-ai\"\nbase_url = \"http://x\"\n[providers.p.models.\"{id}\"]\ncontext_window = 1000\nmax_output = 4000\n{extra}"
        );
        let catalog = Catalog::from_toml(&[&toml]).unwrap();
        catalog.resolve(&format!("p/{id}")).unwrap().clone()
    }

    fn vertex(base_url: &str, key: bool, vars: &[(&str, &str)]) -> Access {
        let secret = Secret::new("s");
        Access {
            base_url: base_url.into(),
            credential: if key {
                Credential::Key(secret)
            } else {
                Credential::Bearer(secret)
            },
            headers: BTreeMap::new(),
            vars: vars
                .iter()
                .map(|(name, value)| ((*name).into(), (*value).into()))
                .collect(),
            source: String::new(),
        }
    }

    #[test]
    fn vertex_calls_go_where_the_credential_and_location_say() {
        let at = |location: &'static str| {
            let vars = [
                ("GOOGLE_CLOUD_PROJECT", "p1"),
                ("GOOGLE_CLOUD_LOCATION", location),
            ];
            vertex_url(&vertex(VERTEX_URL, false, &vars), "gemini-3-x").unwrap()
        };
        let rest = "publishers/google/models/gemini-3-x:streamGenerateContent?alt=sse";
        assert_eq!(
            at("global"),
            format!("https://aiplatform.googleapis.com/v1/projects/p1/locations/global/{rest}")
        );
        assert_eq!(
            at("eu"),
            format!("https://aiplatform.eu.rep.googleapis.com/v1/projects/p1/locations/eu/{rest}")
        );
        assert_eq!(
            at("us-central1"),
            format!(
                "https://us-central1-aiplatform.googleapis.com/v1/projects/p1/locations/us-central1/{rest}"
            )
        );

        let keyed = |base: &str, id: &str| vertex_url(&vertex(base, true, &[]), id).unwrap();
        assert_eq!(
            keyed(VERTEX_URL, "gemini-3-x"),
            format!("https://aiplatform.googleapis.com/v1/{rest}")
        );
        assert_eq!(
            keyed("https://proxy.example/", "gemini-3-x"),
            format!("https://proxy.example/v1/{rest}")
        );
        assert_eq!(
            keyed("https://proxy.example/v1beta1/projects/p", "acme/m"),
            "https://proxy.example/v1beta1/projects/p/publishers/acme/models/m:streamGenerateContent?alt=sse"
        );

        let old_name = [
            ("GCLOUD_PROJECT", "p2"),
            ("GOOGLE_CLOUD_LOCATION", "global"),
        ];
        let url = vertex_url(&vertex(VERTEX_URL, false, &old_name), "m").unwrap();
        assert!(url.contains("/projects/p2/"), "{url}");
        for vars in [&old_name[..1], &old_name[1..]] {
            let missing = vertex_url(&vertex(VERTEX_URL, false, vars), "m");
            assert!(
                matches!(missing, Err(AiError::Config { .. })),
                "{missing:?}"
            );
        }
    }

    #[test]
    fn thinking_goes_as_a_level_or_a_budget() {
        let config = |model: &Model, level| {
            let mut warnings = Vec::new();
            let config = thinking_config(model, level, &mut warnings);
            (config, warnings.len())
        };
        let level = model("gemini-3-flash", "thinking = [\"low\", \"high\"]");
        assert_eq!(config(&level, None), (None, 0));
        assert_eq!(
            config(&level, Some(ThinkingLevel::High)),
            (
                Some(json!({"thinkingLevel": "HIGH", "includeThoughts": true})),
                0
            )
        );
        assert_eq!(
            config(&level, Some(ThinkingLevel::Off)),
            (Some(json!({"thinkingLevel": "LOW"})), 1),
            "off is not offered: the lowest level, reported, its thoughts not asked for"
        );

        let budget = model(
            "gemini-2.5-pro",
            "thinking = [\"off\", \"minimal\", \"high\"]",
        );
        assert_eq!(
            config(&budget, Some(ThinkingLevel::High)),
            (
                Some(json!({"thinkingBudget": 32768, "includeThoughts": true})),
                0
            )
        );
        assert_eq!(
            config(&budget, Some(ThinkingLevel::Off)),
            (Some(json!({"thinkingBudget": 0})), 0)
        );
        let other = model(
            "gemini-3-odd",
            "thinking = [\"max\"]\ncompat = { thinking_format = \"budget\" }",
        );
        assert_eq!(
            config(&other, Some(ThinkingLevel::Max)),
            (
                Some(json!({"thinkingBudget": -1, "includeThoughts": true})),
                1
            )
        );
        assert_eq!(
            config(&model("gemini-3-flash", ""), Some(ThinkingLevel::High)),
            (None, 1)
        );
    }

    #[test]
    fn a_model_without_flags_is_read_from_its_id() {
        for (id, by_level, call_id) in [
            ("gemini-2.5-flash", false, false),
            ("vendor-gemini-2.5-flash", false, false),
            ("gemini-3-flash-preview", true, true),
            ("gemini-3.1-pro-preview", true, true),
            ("gemini-3-ultra", false, true),
            ("randomprefix-gemini-4-argon", true, true),
            ("gemini-live-4-x", true, true),
            ("gemini-flash-latest", true, false),
            ("gemma4-31b", true, false),
            ("claude-sonnet-4-5", false, true),
            ("gemini-helium", false, false),
        ] {
            assert_eq!(takes_thinking_level(id), by_level, "{id}");
            assert_eq!(requires_tool_call_id(&model(id, "")), call_id, "{id}");
        }
        let flagged = model(
            "gemini-4-argon",
            "compat = { requires_tool_call_id = false }",
        );
        assert!(!requires_tool_call_id(&flagged));
    }

    #[test]
    fn schema_constants_become_enums_and_data_stays() {
        let schema = json!({
            "type": "object",
            "properties": {
                "const": {"const": "a"},
                "mode": {"anyOf": [{"const": 1}, {"const": true}]},
                "list": {"items": {"const": "x"}, "default": {"const": "data"}},
                "both": {"const": "a", "enum": ["a", "b"]},
            },
            "additionalProperties": false,
        });
        assert_eq!(
            const_as_enum(&schema),
            json!({
                "type": "object",
                "properties": {
                    "const": {"enum": ["a"]},
                    "mode": {"anyOf": [{"enum": [1]}, {"const": true}]},
                    "list": {"items": {"enum": ["x"]}, "default": {"const": "data"}},
                    "both": {"const": "a", "enum": ["a", "b"]},
                },
                "additionalProperties": false,
            })
        );
    }

    #[test]
    fn only_base64_signatures_go_back() {
        let read = |text: &str| signature_of(&json!({"thoughtSignature": text})).is_some();
        for good in ["AAAA", "AAA=", "AA==", "ig_7-Iyo", "ab+/"] {
            assert!(read(good), "{good}");
        }
        for bad in ["", "====", "AAAAA", "A===", "not base64!!", "AA=A"] {
            assert!(!read(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn every_bundled_model_builds_a_call() {
        let settings = |name: &str| {
            Some(match name {
                "GOOGLE_CLOUD_LOCATION" => "global".to_owned(),
                name => format!("fake-{name}"),
            })
        };
        let keyring = Keyring::with_env(settings);
        let context = Context {
            system: "You are terse.".into(),
            messages: vec![Message::user("hi")],
            ..Context::default()
        };
        let options = Options {
            thinking: Some(ThinkingLevel::High),
            session: Some("s1".into()),
            ..Options::default()
        };
        let catalog = Catalog::load("").unwrap();
        let mut built = BTreeMap::new();
        for model in catalog.models() {
            let mut model = model.clone();
            if model.api == ApiId::GOOGLE_INTERACTIONS {
                // Its only way in is a sign-in, which the environment cannot fake.
                model.endpoint.auth = Auth::Key(Secret::new("fake"));
            }
            let call = async |call: fn(&Request<'_>, &mut Vec<String>) -> _| {
                let access = keyring.access(&model, &CancellationToken::new()).await;
                let mut warnings = Vec::new();
                let request = Request {
                    model: &model,
                    access: &access.unwrap(),
                    context: &context,
                    options: &options,
                };
                let call: Result<HttpCall, AiError> = call(&request, &mut warnings);
                (call, warnings)
            };
            let (call, warnings) = match model.api.as_str() {
                "google-generative-ai" => call(|r, w| GoogleGenerativeAi.call(r, w)).await,
                "google-vertex" => call(|r, w| GoogleVertex.call(r, w)).await,
                "google-interactions" => call(|r, w| GoogleInteractions.call(r, w)).await,
                _ => continue,
            };
            let name = format!("{}/{}", model.provider, model.id);
            let call = call.unwrap_or_else(|error| panic!("{name}: {error}"));
            assert!(warnings.is_empty(), "{name}: {warnings:?}");
            reqwest::Url::parse(&call.url).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert!(!call.url.contains(['{', '}']), "{name}: {}", call.url);
            assert!(call.headers["x-goog-api-key"].is_sensitive(), "{name}");
            assert_eq!(
                call.headers.contains_key("x-opencode-session"),
                model.provider.0.starts_with("opencode"),
                "{name}"
            );
            *built.entry(model.api.clone()).or_insert(0) += 1;
        }
        let expected = BTreeMap::from([
            (ApiId::GOOGLE_GENERATIVE_AI, 36),
            (ApiId::GOOGLE_VERTEX, 14),
            (ApiId::GOOGLE_INTERACTIONS, 5),
        ]);
        assert_eq!(built, expected);
    }
}
