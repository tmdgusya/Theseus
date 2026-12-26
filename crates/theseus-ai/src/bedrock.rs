//! `bedrock-converse-stream`: Amazon Bedrock's ConverseStream over plain HTTP, no AWS SDK.
//!
//! Converse is one shape for every model family, except for reasoning: each family has its own
//! request fields, passed through `additionalModelRequestFields`.

use std::collections::BTreeMap;
use std::time::SystemTime;

use serde_json::{Map, Value, json};

use crate::adapter::{Adapter, Request};
use crate::auth::aws::{Signer, uri_encode};
use crate::auth::{Access, Credential};
use crate::error::AiError;
use crate::event::{Assembler, BlockKind, Finish};
use crate::http::{Framing, HttpCall, SseEvent, Wire, bearer};
use crate::model::{Model, ThinkingLevel};
use crate::project::{
    IMAGE_OMITTED, Replay, apply_extra, assistant_blocks, normalize_tool_id, replayable,
    thinking_level, user_blocks,
};
use crate::types::{ApiId, Message, ToolCallId, UserContent};

const MAX_TOOL_ID: usize = 64;
/// Bedrock refuses blank text and empty content.
const EMPTY: &str = "<empty>";
/// Left for the answer when a thinking budget shares the output cap.
const MIN_ANSWER_TOKENS: u32 = 1024;

pub(crate) struct BedrockConverseStream;

impl Adapter for BedrockConverseStream {
    const ID: ApiId = ApiId::BEDROCK_CONVERSE_STREAM;
    const FRAMING: Framing = Framing::AwsEventStream;
    type Wire = BedrockWire;

    fn call(&self, r: &Request<'_>, warnings: &mut Vec<String>) -> Result<HttpCall, AiError> {
        let (region, base_url) = endpoint(r.model, r.access)?;
        let body = request_body(r, &region, warnings);
        let access = Access {
            base_url,
            ..r.access.clone()
        };
        let mut call = HttpCall::new(
            &access,
            &format!("/model/{}/converse-stream", uri_encode(&r.model.id, "")),
            bearer,
            &[("accept", "application/vnd.amazon.eventstream".to_owned())],
            &body,
        )?;
        if let Credential::Aws {
            access_key,
            secret_key,
            session_token,
        } = &access.credential
        {
            Signer {
                access_key,
                secret_key,
                session_token: session_token.as_ref(),
                region: &region,
                service: "bedrock",
            }
            .sign(&mut call, SystemTime::now())?;
        }
        Ok(call)
    }

    fn wire(&self, model: &Model) -> BedrockWire {
        BedrockWire {
            signs_reasoning: is_claude(model),
            open: BTreeMap::new(),
            stop: None,
        }
    }
}

/// The region a call is signed for, and the base URL it goes to.
///
/// The region in a model ARN wins, then `AWS_REGION`, `AWS_DEFAULT_REGION` (or the profile's, which
/// the keyring puts there), then the one in the base URL. AWS's own endpoint follows the region; a
/// proxy or VPC endpoint stays as written.
fn endpoint(model: &Model, access: &Access) -> Result<(String, String), AiError> {
    let set = |name: &str| access.vars.get(name).map(String::as_str);
    let wanted = arn_region(&model.id)
        .or_else(|| set("AWS_REGION"))
        .or_else(|| set("AWS_DEFAULT_REGION"));
    let base_url = access.base_url.trim_end_matches('/');
    let (region, base_url) = match (wanted, aws_endpoint(base_url)) {
        (Some(region), Some((service, _))) => {
            let china = if region.starts_with("cn-") { ".cn" } else { "" };
            let url = format!("https://{service}.{region}.amazonaws.com{china}");
            (region, url)
        }
        (None, Some((_, region))) => (region, base_url.to_owned()),
        (wanted, None) => (wanted.unwrap_or("us-east-1"), base_url.to_owned()),
    };
    // It becomes part of a host name.
    if !region
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(AiError::config(format!("`{region}` is not an AWS region")));
    }
    Ok((region.to_owned(), base_url))
}

/// `arn:aws:bedrock:<region>:...`, in any partition.
fn arn_region(id: &str) -> Option<&str> {
    let mut parts = id.split(':');
    let head = [parts.next()?, parts.next()?, parts.next()?];
    let region = parts.next().filter(|region| !region.is_empty())?;
    (head[0] == "arn" && head[1].starts_with("aws") && head[2] == "bedrock").then_some(region)
}

/// The service and region of an AWS endpoint, FIPS ones included; `None` for any other URL.
fn aws_endpoint(base_url: &str) -> Option<(&str, &str)> {
    let host = base_url.strip_prefix("https://")?;
    let (service, rest) = host.split_once('.')?;
    let region = rest
        .strip_suffix(".amazonaws.com")
        .or_else(|| rest.strip_suffix(".amazonaws.com.cn"))?;
    (matches!(service, "bedrock-runtime" | "bedrock-runtime-fips") && !region.contains('.'))
        .then_some((service, region))
}

/// A model's id and name, lowercase, with `-` between words. An inference profile's ARN does not
/// say which model it serves, so there the name in the catalog does.
fn names(model: &Model) -> [String; 2] {
    [&model.id, &model.name].map(|name| name.to_lowercase().replace([' ', '_', '.', ':', '/'], "-"))
}

fn named(model: &Model, parts: &[&str]) -> bool {
    names(model)
        .iter()
        .any(|name| parts.iter().any(|part| name.contains(part)))
}

fn is_claude(model: &Model) -> bool {
    named(model, &["claude"])
}

/// Whether Bedrock caches this model's prompts where a cache point says so.
fn caches(model: &Model) -> bool {
    is_claude(model)
        && named(
            model,
            &[
                "fable-5",
                "opus-5",
                "sonnet-5",
                "haiku-5",
                "-4-",
                "3-7-sonnet",
                "3-5-haiku",
            ],
        )
}

fn request_body(r: &Request<'_>, region: &str, warnings: &mut Vec<String>) -> Value {
    let (model, context, options) = (r.model, r.context, r.options);
    let claude = is_claude(model);
    let mut body = json!({"messages": messages(r, claude, warnings)});
    if !context.system.trim().is_empty() {
        body["system"] = json!([{"text": context.system}]);
    }
    if !context.tools.is_empty() {
        let tools: Vec<Value> = context
            .tools
            .iter()
            .map(|tool| {
                json!({"toolSpec": {
                    "name": tool.name,
                    "description": tool.description,
                    "inputSchema": {"json": tool.parameters},
                }})
            })
            .collect();
        body["toolConfig"] = json!({"tools": tools});
    }
    // Claude stops early when no cap is sent; the others are left to Converse, as pi does.
    let max_tokens = options
        .max_output
        .or_else(|| claude.then_some(model.max_output));
    if let Some(max_tokens) = max_tokens {
        body["inferenceConfig"]["maxTokens"] = json!(max_tokens);
    }
    if !options.stop.is_empty() {
        body["inferenceConfig"]["stopSequences"] = json!(options.stop);
    }
    if let Some(level) = thinking_level(model, options.thinking, warnings) {
        let fields = if claude {
            let government = region.starts_with("us-gov-") || model.id.starts_with("us-gov.");
            let max_tokens = max_tokens.unwrap_or(model.max_output);
            claude_thinking(model, level, max_tokens, government, warnings)
        } else {
            let fields = effort(model, level);
            if fields.is_none() {
                warnings.push(format!(
                    "bedrock has no field to set thinking level {} on model {}; left at the model's default",
                    level.as_str(),
                    model.id
                ));
            }
            fields
        };
        if let Some(fields) = fields {
            body["additionalModelRequestFields"] = fields;
        }
    }
    if options.session.is_some() && caches(model) {
        let point = json!({"cachePoint": {"type": "default"}});
        if let Some(system) = body["system"].as_array_mut() {
            system.push(point.clone());
        }
        if let Some(last) = body["messages"]
            .as_array_mut()
            .and_then(|all| all.last_mut())
            && last["role"] == "user"
            && let Some(content) = last["content"].as_array_mut()
        {
            content.push(point);
        }
    }
    apply_extra(
        &mut body,
        options,
        &ApiId::BEDROCK_CONVERSE_STREAM,
        warnings,
    );
    body
}

/// Claude's own `thinking` fields: adaptive from the 4.6 models on, a token budget before.
fn claude_thinking(
    model: &Model,
    level: ThinkingLevel,
    max_tokens: u32,
    government: bool,
    warnings: &mut Vec<String>,
) -> Option<Value> {
    if level == ThinkingLevel::Off {
        return None;
    }
    let since_4_7 = named(
        model,
        &[
            "opus-4-7", "opus-4-8", "opus-5", "sonnet-5", "haiku-5", "fable-5",
        ],
    );
    let mut fields = if since_4_7 || named(model, &["opus-4-6", "sonnet-4-6"]) {
        let effort = match model.thinking_word(level) {
            "minimal" => "low",
            word => word,
        };
        json!({"thinking": {"type": "adaptive"}, "output_config": {"effort": effort}})
    } else {
        let budget = match level {
            ThinkingLevel::Off | ThinkingLevel::Minimal => 1024,
            ThinkingLevel::Low => 2048,
            ThinkingLevel::Medium => 8192,
            ThinkingLevel::High | ThinkingLevel::XHigh | ThinkingLevel::Max => 16384,
        };
        let budget = budget.min(max_tokens.saturating_sub(MIN_ANSWER_TOKENS));
        if budget < 1024 {
            warnings.push(format!(
                "max_tokens {max_tokens} leaves no room for a thinking budget; thinking off"
            ));
            return None;
        }
        json!({
            "thinking": {"type": "enabled", "budget_tokens": budget},
            "anthropic_beta": ["interleaved-thinking-2025-05-14"],
        })
    };
    // GovCloud's schema does not know these two.
    if !government {
        // Newer models default to hiding the text.
        fields["thinking"]["display"] = json!("summarized");
        if since_4_7 {
            // Signed thinking is bound to the system prompt and tools it was made under. Once
            // those change, replaying it is an error unless stale blocks may be dropped.
            fields["thinking"]["block_binding"] = json!({"prefix_mismatch_behavior": "drop_block"});
            fields["anthropic_beta"] = json!(["thinking-binding-controls-2026-08-01"]);
        }
    }
    Some(fields)
}

/// The effort field of the other families. `None`: the model has none, or none for this level.
fn effort(model: &Model, level: ThinkingLevel) -> Option<Value> {
    let off = level == ThinkingLevel::Off;
    if named(model, &["gpt-oss"]) {
        let word = match level {
            ThinkingLevel::Off => return None,
            ThinkingLevel::Minimal | ThinkingLevel::Low => "low",
            ThinkingLevel::Medium => "medium",
            ThinkingLevel::High | ThinkingLevel::XHigh | ThinkingLevel::Max => "high",
        };
        return Some(json!({"reasoning_effort": word}));
    }
    let word = model.thinking_word(level);
    if named(model, &["gpt-"]) {
        let word = if word == "minimal" { "low" } else { word };
        return (!off).then(|| json!({"reasoning": {"effort": word}}));
    }
    // Converse forwards this field unchecked, so it goes only to models whose levels pi took from
    // the provider. The others (Nova, Grok, ...) have the catalog's five default levels.
    const DEFAULT: [ThinkingLevel; 5] = [
        ThinkingLevel::Off,
        ThinkingLevel::Minimal,
        ThinkingLevel::Low,
        ThinkingLevel::Medium,
        ThinkingLevel::High,
    ];
    let listed = !model.thinking_words.is_empty() || model.thinking != DEFAULT;
    (listed && !(off && word == "off")).then(|| json!({"reasoning_effort": word}))
}

fn messages(r: &Request<'_>, claude: bool, warnings: &mut Vec<String>) -> Vec<Value> {
    let (model, target) = (r.model, r.model.reference());
    let tool_id = |id: &str| normalize_tool_id(id, MAX_TOOL_ID);
    let mut out: Vec<Value> = Vec::new();
    // Images of failed tool calls, waiting for the last result of their turn.
    let mut late: Vec<Value> = Vec::new();
    for message in r.context.messages.iter().filter(|m| replayable(m)) {
        if !matches!(message, Message::ToolResult { .. }) {
            say(&mut out, "user", std::mem::take(&mut late));
        }
        match message {
            Message::User { content } => {
                let blocks = content_blocks(content, model, warnings);
                say(&mut out, "user", or_empty(blocks));
            }
            Message::Assistant(assistant) => {
                let blocks = assistant_blocks(assistant, &target, tool_id)
                    .into_iter()
                    .filter_map(|block| match block {
                        Replay::Text { text, .. } if text.trim().is_empty() => None,
                        Replay::Text { text, .. } => Some(json!({"text": text})),
                        Replay::Thinking { .. } if model.compat.reasoning_replay == Some(false) => {
                            None
                        }
                        Replay::Thinking { opaque, .. } => Some(json!({"reasoningContent": opaque})),
                        Replay::ToolCall { id, call, .. } => {
                            let input = match &call.arguments {
                                Value::Object(input) => document(input),
                                _ => json!({}),
                            };
                            Some(json!({"toolUse": {"toolUseId": id, "name": call.name, "input": input}}))
                        }
                    })
                    .collect();
                say(&mut out, "assistant", blocks);
            }
            Message::ToolResult {
                call_id,
                tool,
                content,
                is_error,
            } => {
                let id = tool_id(&call_id.0);
                let mut blocks = content_blocks(content, model, warnings);
                // Claude takes only text in a failed result.
                if claude && *is_error {
                    let images: Vec<Value> = blocks
                        .extract_if(.., |block| block.get("image").is_some())
                        .collect();
                    if !images.is_empty() {
                        blocks.push(json!({"text": "(image attached after the tool results)"}));
                        late.push(json!({"text": format!("Images from the error result of tool call {id} ({tool}):")}));
                        late.extend(images);
                    }
                }
                let status = if *is_error { "error" } else { "success" };
                let result = json!({"toolResult": {"toolUseId": id, "content": or_empty(blocks), "status": status}});
                say(&mut out, "user", vec![result]);
            }
        }
    }
    say(&mut out, "user", late);
    out
}

/// Adds blocks to the conversation. Its roles must alternate, and the results of one turn must
/// share a message, so blocks of the role that spoke last join its message.
fn say(messages: &mut Vec<Value>, role: &str, blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    if let Some(last) = messages.last_mut()
        && last["role"] == role
        && let Value::Array(content) = &mut last["content"]
    {
        content.extend(blocks);
    } else {
        messages.push(json!({"role": role, "content": blocks}));
    }
}

fn or_empty(blocks: Vec<Value>) -> Vec<Value> {
    if blocks.is_empty() {
        vec![json!({"text": EMPTY})]
    } else {
        blocks
    }
}

/// User or tool-result content, without blank text.
fn content_blocks(
    content: &[UserContent],
    model: &Model,
    warnings: &mut Vec<String>,
) -> Vec<Value> {
    user_blocks(content, model, warnings)
        .iter()
        .filter_map(|block| match block.as_ref() {
            UserContent::Text { text } if text.trim().is_empty() => None,
            UserContent::Text { text } => Some(json!({"text": text})),
            UserContent::Image { mime_type, data } => {
                let format = match mime_type.as_str() {
                    "image/jpeg" | "image/jpg" => "jpeg",
                    "image/png" => "png",
                    "image/gif" => "gif",
                    "image/webp" => "webp",
                    other => {
                        warnings.push(format!("bedrock takes no {other}; sent {IMAGE_OMITTED}"));
                        return Some(json!({"text": IMAGE_OMITTED}));
                    }
                };
                Some(json!({"image": {"format": format, "source": {"bytes": data}}}))
            }
        })
        .collect()
}

/// Tool arguments as Converse takes them: a property may not have an empty name.
fn document(object: &Map<String, Value>) -> Value {
    fn clean(value: &Value) -> Value {
        match value {
            Value::Object(object) => document(object),
            Value::Array(items) => items.iter().map(clean).collect(),
            value => value.clone(),
        }
    }
    object
        .iter()
        .filter(|(name, _)| !name.is_empty())
        .map(|(name, value)| (name.clone(), clean(value)))
        .collect::<Map<_, _>>()
        .into()
}

enum Block {
    Text,
    Thinking {
        signature: String,
        /// Encrypted reasoning. It comes in pieces, each its own base64.
        redacted: Vec<u8>,
    },
    ToolCall,
}

/// Reads `messageStart … messageStop, metadata`. Block keys are the wire's block indices.
pub(crate) struct BedrockWire {
    /// Only Claude signs its reasoning; the others refuse the field.
    signs_reasoning: bool,
    open: BTreeMap<u64, Block>,
    /// How the turn ended. Usage still follows.
    stop: Option<Result<Finish, AiError>>,
}

impl BedrockWire {
    /// The block at `index`, begun if this is its first event: only tool calls announce themselves.
    fn block(
        &mut self,
        index: u64,
        asm: &mut Assembler,
        new: impl FnOnce() -> (Block, BlockKind),
    ) -> &mut Block {
        self.open.entry(index).or_insert_with(|| {
            let (block, kind) = new();
            asm.begin(index, kind);
            block
        })
    }

    fn delta(&mut self, index: u64, delta: &Value, asm: &mut Assembler) -> Result<(), AiError> {
        if let Some(text) = delta["text"].as_str() {
            if let Block::Text = self.block(index, asm, || (Block::Text, BlockKind::Text)) {
                asm.delta(index, text);
            }
        } else if let Some(input) = delta["toolUse"]["input"].as_str() {
            if let Some(Block::ToolCall) = self.open.get(&index) {
                asm.delta(index, input);
            }
        } else if let Some(reasoning) = delta.get("reasoningContent") {
            let block = self.block(index, asm, || {
                let block = Block::Thinking {
                    signature: String::new(),
                    redacted: Vec::new(),
                };
                (block, BlockKind::Thinking)
            });
            if let Block::Thinking {
                signature,
                redacted,
            } = block
            {
                signature.push_str(reasoning["signature"].as_str().unwrap_or_default());
                if let Some(piece) = reasoning["redactedContent"].as_str() {
                    let piece = from_base64(piece)
                        .ok_or_else(|| AiError::protocol("redactedContent is not base64"))?;
                    redacted.extend(piece);
                }
                asm.delta(index, reasoning["text"].as_str().unwrap_or_default());
            }
        }
        Ok(())
    }

    fn close(&mut self, index: u64, asm: &mut Assembler) {
        if let Some(Block::Thinking {
            signature,
            redacted,
        }) = self.open.remove(&index)
        {
            let text = asm.text_of(index);
            // What goes back as `reasoningContent`. Without a signature Claude would refuse its own
            // thinking, so that stays unmarked and is replayed as text.
            let opaque = if !redacted.is_empty() {
                Some(json!({"redactedContent": to_base64(&redacted)}))
            } else if text.trim().is_empty() {
                None
            } else if !self.signs_reasoning {
                Some(json!({"reasoningText": {"text": text}}))
            } else if !signature.is_empty() {
                Some(json!({"reasoningText": {"text": text, "signature": signature}}))
            } else {
                None
            };
            if let Some(opaque) = opaque {
                asm.set_opaque(index, opaque);
            }
        }
        asm.end(index);
    }
}

impl Wire for BedrockWire {
    fn on_event(
        &mut self,
        event: SseEvent,
        asm: &mut Assembler,
    ) -> Result<Option<Finish>, AiError> {
        let name = event.event.unwrap_or_default();
        let value: Value = serde_json::from_str(&event.data)
            .map_err(|e| AiError::protocol(format!("unreadable {name} event: {e}")))?;
        let index = value["contentBlockIndex"].as_u64().unwrap_or_default();
        match name.as_str() {
            "messageStart" if value["role"] != "assistant" => {
                return Err(AiError::protocol("the reply is not an assistant message"));
            }
            "contentBlockStart" => {
                if let Some(call) = value["start"].get("toolUse") {
                    let text = |key: &str| call[key].as_str().unwrap_or_default().to_owned();
                    self.block(index, asm, || {
                        let kind = BlockKind::ToolCall {
                            id: ToolCallId(text("toolUseId")),
                            name: text("name"),
                        };
                        (Block::ToolCall, kind)
                    });
                }
            }
            "contentBlockDelta" => self.delta(index, &value["delta"], asm)?,
            "contentBlockStop" => self.close(index, asm),
            "messageStop" => {
                let reason = value["stopReason"].as_str().unwrap_or_default();
                self.stop = Some(match reason {
                    "end_turn" | "stop_sequence" => Ok(Finish::Stop),
                    "max_tokens" | "model_context_window_exceeded" => Ok(Finish::Length),
                    "tool_use" => Ok(Finish::ToolUse),
                    "refusal" | "guardrail_intervened" | "content_filtered" => Ok(Finish::Refusal),
                    other => Err(AiError::Provider {
                        message: format!("the model stopped with: {other}"),
                    }),
                });
            }
            "metadata" => {
                let count = |name: &str| value["usage"][name].as_u64().unwrap_or_default();
                let usage = asm.usage_mut();
                usage.input = count("inputTokens");
                usage.output = count("outputTokens");
                usage.cache_read = count("cacheReadInputTokens");
                usage.cache_write = count("cacheWriteInputTokens");
                if self.stop.is_some() {
                    return self.on_eof(asm).map(Some);
                }
            }
            name if name == "error" || name.ends_with("Exception") => {
                return Err(exception(name, &value));
            }
            _ => {}
        }
        Ok(None)
    }

    fn on_eof(&mut self, asm: &mut Assembler) -> Result<Finish, AiError> {
        let stop = self
            .stop
            .take()
            .ok_or_else(|| AiError::protocol("stream ended before messageStop"))??;
        while let Some(&index) = self.open.keys().next() {
            self.close(index, asm);
        }
        Ok(stop)
    }
}

/// An exception Bedrock sent inside the stream.
fn exception(name: &str, value: &Value) -> AiError {
    let message = value["message"].as_str().unwrap_or("no message").to_owned();
    let prefix = match name {
        "throttlingException" => {
            return AiError::RateLimited {
                message: message.into(),
                retry_after_ms: None,
            };
        }
        "internalServerException" => "internal server error",
        "modelStreamErrorException" => "model stream error",
        "validationException" => "validation error",
        "serviceUnavailableException" => "service unavailable",
        name => name,
    };
    AiError::Provider {
        message: format!("{prefix}: {message}"),
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn to_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = chunk.iter().enumerate().fold(0, |group, (i, &byte)| {
            group | u32::from(byte) << (16 - 8 * i)
        });
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                char::from(BASE64[(group >> (18 - 6 * i)) as usize & 63])
            } else {
                '='
            });
        }
    }
    out
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut group, mut bits) = (0u32, 0);
    for byte in text.trim_end_matches('=').bytes() {
        let digit = BASE64.iter().position(|&digit| digit == byte)? as u32;
        group = group << 6 | digit;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((group >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Options;
    use crate::auth::Keyring;
    use crate::catalog::Catalog;
    use crate::types::{AssistantContent, AssistantMessage, Context, StopReason, ToolCall, Usage};
    use tokio_util::sync::CancellationToken;

    fn bundled(id: &str) -> Model {
        let catalog = Catalog::load("").unwrap();
        catalog
            .resolve(&format!("amazon-bedrock/{id}"))
            .unwrap()
            .clone()
    }

    fn keyed(vars: &'static [(&str, &str)]) -> Keyring {
        Keyring::with_env(move |name| {
            let fake = [
                ("AWS_ACCESS_KEY_ID", "AKID"),
                ("AWS_SECRET_ACCESS_KEY", "s"),
            ];
            let (_, value) = fake.iter().chain(vars).find(|(key, _)| *key == name)?;
            Some((*value).to_owned())
        })
    }

    async fn call(
        model: &Model,
        vars: &'static [(&str, &str)],
        options: &Options,
    ) -> (HttpCall, Value, Vec<String>) {
        let access = keyed(vars)
            .access(model, &CancellationToken::new())
            .await
            .unwrap();
        let context = Context {
            messages: vec![Message::user("hi")],
            ..Context::default()
        };
        let request = Request {
            model,
            access: &access,
            context: &context,
            options,
        };
        let mut warnings = Vec::new();
        let call = BedrockConverseStream.call(&request, &mut warnings).unwrap();
        let body = serde_json::from_slice(&call.body).unwrap();
        (call, body, warnings)
    }

    fn thinking(level: ThinkingLevel) -> Options {
        Options {
            thinking: Some(level),
            ..Options::default()
        }
    }

    #[tokio::test]
    async fn every_bundled_model_builds_a_call_at_every_level() {
        let catalog = Catalog::load("").unwrap();
        let mut count = 0;
        for model in catalog
            .models()
            .filter(|model| model.api == ApiId::BEDROCK_CONVERSE_STREAM)
        {
            count += 1;
            let levels = model.thinking.iter().copied().map(thinking);
            for options in std::iter::once(Options::default()).chain(levels) {
                let (call, body, _) = call(model, &[], &options).await;
                let path = format!("/model/{}/converse-stream", model.id.replace(':', "%3A"));
                assert_eq!(call.url, format!("{}{path}", model.endpoint.base_url));
                assert!(call.headers.contains_key("authorization"));
                assert_eq!(
                    body["inferenceConfig"]["maxTokens"].is_u64(),
                    is_claude(model)
                );
            }
        }
        assert_eq!(count, 215);
    }

    #[tokio::test]
    async fn the_region_picks_the_endpoint() {
        let eu = "eu.anthropic.claude-sonnet-5";
        let arn = "arn:aws:bedrock:us-west-2:123456789012:application-inference-profile/abc";
        let vpc = "https://bedrock-vpc.example.com";
        type Vars = &'static [(&'static str, &'static str)];
        let cases: [(&str, Option<&str>, Vars, &str, &str); 8] = [
            (
                eu,
                None,
                &[],
                "https://bedrock-runtime.eu-central-1.amazonaws.com",
                "eu-central-1",
            ),
            (
                eu,
                None,
                &[("AWS_REGION", "us-east-2"), ("AWS_DEFAULT_REGION", "x")],
                "https://bedrock-runtime.us-east-2.amazonaws.com",
                "us-east-2",
            ),
            (
                eu,
                None,
                &[("AWS_DEFAULT_REGION", "cn-north-1")],
                "https://bedrock-runtime.cn-north-1.amazonaws.com.cn",
                "cn-north-1",
            ),
            (
                arn,
                None,
                &[("AWS_REGION", "us-east-1")],
                "https://bedrock-runtime.us-west-2.amazonaws.com",
                "us-west-2",
            ),
            (
                eu,
                Some(vpc),
                &[("AWS_REGION", "us-west-2")],
                vpc,
                "us-west-2",
            ),
            (eu, Some(vpc), &[], vpc, "us-east-1"),
            (
                eu,
                Some("https://bedrock-runtime-fips.us-east-1.amazonaws.com/"),
                &[("AWS_REGION", "us-gov-west-1")],
                "https://bedrock-runtime-fips.us-gov-west-1.amazonaws.com",
                "us-gov-west-1",
            ),
            (
                "arn:aws-us-gov:bedrock:us-gov-east-1:1:inference-profile/x",
                None,
                &[],
                "https://bedrock-runtime.us-gov-east-1.amazonaws.com",
                "us-gov-east-1",
            ),
        ];
        for (id, base_url, vars, url, region) in cases {
            let mut model = bundled(eu);
            model.id = id.into();
            if let Some(base_url) = base_url {
                model.endpoint.base_url = base_url.into();
            }
            let (call, ..) = call(&model, vars, &Options::default()).await;
            assert!(
                call.url.starts_with(&format!("{url}/model/")),
                "{}",
                call.url
            );
            let scope = format!("/{region}/bedrock/aws4_request");
            let authorization = call.headers["authorization"].to_str().unwrap();
            assert!(authorization.contains(&scope), "{authorization}");
        }
        assert!(uri_encode(arn, "").ends_with("application-inference-profile%2Fabc"));
    }

    #[tokio::test]
    async fn each_family_gets_its_own_reasoning_fields() {
        use ThinkingLevel::*;
        let binding = json!({"prefix_mismatch_behavior": "drop_block"});
        let adaptive = |effort: &str| {
            Some(json!({
                "thinking": {"type": "adaptive", "display": "summarized", "block_binding": binding},
                "output_config": {"effort": effort},
                "anthropic_beta": ["thinking-binding-controls-2026-08-01"],
            }))
        };
        let budget = |tokens: u32| {
            Some(json!({
                "thinking": {"type": "enabled", "budget_tokens": tokens, "display": "summarized"},
                "anthropic_beta": ["interleaved-thinking-2025-05-14"],
            }))
        };
        let nested = |effort: &str| Some(json!({"reasoning": {"effort": effort}}));
        let flat = |effort: &str| Some(json!({"reasoning_effort": effort}));
        let cases = [
            ("anthropic.claude-opus-5-5", Minimal, adaptive("low"), 0),
            ("anthropic.claude-opus-4-8", XHigh, adaptive("xhigh"), 0),
            (
                "anthropic.claude-sonnet-4-6",
                Max,
                Some(json!({
                    "thinking": {"type": "adaptive", "display": "summarized"},
                    "output_config": {"effort": "max"},
                })),
                0,
            ),
            (
                "anthropic.claude-haiku-4-5-20251001-v1:0",
                Medium,
                budget(8192),
                0,
            ),
            ("anthropic.claude-haiku-4-5-20251001-v1:0", Off, None, 0),
            ("global.openai.gpt-6-sol", Minimal, nested("low"), 0),
            ("global.openai.gpt-6-sol", XHigh, nested("xhigh"), 0),
            ("global.openai.gpt-6-sol", Off, None, 1),
            ("openai.gpt-oss-120b-1:0", High, flat("high"), 0),
            ("openai.gpt-oss-120b-1:0", Minimal, flat("low"), 0),
            ("us.moonshotai.kimi-k3.1", Off, flat("none"), 0),
            ("us.moonshotai.kimi-k3.1", Max, flat("max"), 0),
            ("us.zai.glm-5.3", Low, flat("low"), 0),
            ("us.amazon.nova-2-lite-v1:0", High, None, 1),
            ("us.xai.grok-4.7", High, None, 1),
            ("us.amazon.nova-pro-v1:0", High, None, 1),
        ];
        for (id, level, expected, warned) in cases {
            let (_, body, warnings) = call(&bundled(id), &[], &thinking(level)).await;
            let sent = body.get("additionalModelRequestFields").cloned();
            assert_eq!(sent, expected, "{id} {level:?}");
            assert_eq!(warnings.len(), warned, "{id} {level:?}: {warnings:?}");
        }
    }

    #[tokio::test]
    async fn claude_is_known_by_its_name_and_govcloud_gets_less() {
        let mut model = bundled("anthropic.claude-opus-4-8");
        model.id = "arn:aws:bedrock:us-east-1:1:application-inference-profile/x".into();
        model.name = "Claude Opus 4.8".into();
        let (_, body, _) = call(&model, &[], &thinking(ThinkingLevel::High)).await;
        let fields = &body["additionalModelRequestFields"];
        assert_eq!(fields["output_config"], json!({"effort": "high"}));

        let vars = &[("AWS_REGION", "us-gov-west-1")];
        let model = bundled("anthropic.claude-opus-4-8");
        let (_, body, _) = call(&model, vars, &thinking(ThinkingLevel::High)).await;
        assert_eq!(
            body["additionalModelRequestFields"],
            json!({"thinking": {"type": "adaptive"}, "output_config": {"effort": "high"}})
        );
    }

    #[tokio::test]
    async fn options_reach_the_inference_config() {
        let options = Options {
            thinking: Some(ThinkingLevel::High),
            max_output: Some(1500),
            stop: vec!["END".into()],
            extra: [(
                ApiId::BEDROCK_CONVERSE_STREAM,
                json!({"inferenceConfig": {"temperature": 0.5}}),
            )]
            .into(),
            ..Options::default()
        };
        let model = bundled("anthropic.claude-haiku-4-5-20251001-v1:0");
        let (_, body, warnings) = call(&model, &[], &options).await;
        assert_eq!(
            body["inferenceConfig"],
            json!({"maxTokens": 1500, "stopSequences": ["END"], "temperature": 0.5})
        );
        assert_eq!(body.get("additionalModelRequestFields"), None);
        assert_eq!(warnings.len(), 1, "no room for a budget: {warnings:?}");
    }

    fn sent(model: &Model, messages: Vec<Message>) -> (Value, Vec<String>) {
        let access = Access {
            base_url: String::new(),
            credential: Credential::None,
            headers: BTreeMap::new(),
            vars: BTreeMap::new(),
            source: String::new(),
        };
        let context = Context {
            messages,
            ..Context::default()
        };
        let request = Request {
            model,
            access: &access,
            context: &context,
            options: &Options::default(),
        };
        let mut warnings = Vec::new();
        let body = request_body(&request, "us-east-1", &mut warnings);
        (body["messages"].clone(), warnings)
    }

    #[test]
    fn images_of_failed_calls_follow_the_results_for_claude() {
        let image = |mime: &str| UserContent::Image {
            mime_type: mime.into(),
            data: "aGk=".into(),
        };
        let result = |id: &str, content, is_error| Message::ToolResult {
            call_id: ToolCallId(id.into()),
            tool: "run".into(),
            content,
            is_error,
        };
        let messages = vec![
            result("a", vec![image("image/png")], true),
            result("b", vec![UserContent::Text { text: " ".into() }], false),
            Message::user("and?"),
            Message::User {
                content: vec![image("image/bmp")],
            },
        ];
        let png = json!({"image": {"format": "png", "source": {"bytes": "aGk="}}});
        let (claude, warnings) = sent(&bundled("anthropic.claude-opus-5-5"), messages.clone());
        assert_eq!(
            claude,
            json!([{"role": "user", "content": [
                {"toolResult": {"toolUseId": "a", "status": "error", "content": [{"text": "(image attached after the tool results)"}]}},
                {"toolResult": {"toolUseId": "b", "status": "success", "content": [{"text": "<empty>"}]}},
                {"text": "Images from the error result of tool call a (run):"},
                png,
                {"text": "and?"},
                {"text": "[image omitted]"},
            ]}])
        );
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let (nova, _) = sent(&bundled("amazon.nova-pro-v1:0"), messages);
        assert_eq!(nova[0]["content"][0]["toolResult"]["content"], json!([png]));
    }

    #[test]
    fn reasoning_goes_back_only_where_it_is_taken() {
        let turn = |model: &Model| {
            Message::Assistant(AssistantMessage {
                content: vec![
                    AssistantContent::Thinking {
                        text: "hm".into(),
                        opaque: Some(json!({"reasoningText": {"text": "hm"}})),
                    },
                    AssistantContent::ToolCall(ToolCall {
                        id: ToolCallId("t".into()),
                        name: "run".into(),
                        arguments: json!({"": 1, "a": [{"": 2, "b": 3}]}),
                        opaque: None,
                    }),
                ],
                stop_reason: StopReason::ToolUse,
                usage: Usage::default(),
                model: model.reference(),
                response_id: None,
            })
        };
        let call =
            json!({"toolUse": {"toolUseId": "t", "name": "run", "input": {"a": [{"b": 3}]}}});
        let glm = bundled("us.zai.glm-5.3");
        let kimi = bundled("us.moonshotai.kimi-k3.1");
        for (model, expected) in [
            (
                &glm,
                json!([{"reasoningContent": {"reasoningText": {"text": "hm"}}}, call]),
            ),
            (&kimi, json!([call])),
        ] {
            let (messages, _) = sent(model, vec![turn(model)]);
            assert_eq!(messages[0]["content"], expected, "{}", model.id);
        }
    }

    #[test]
    fn base64_goes_both_ways() {
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("\u{ff}\u{fe}~", "w7/Dvn4="),
        ] {
            assert_eq!(to_base64(plain.as_bytes()), coded);
            assert_eq!(from_base64(coded).as_deref(), Some(plain.as_bytes()));
        }
        assert_eq!(from_base64("a b"), None);
    }
}
