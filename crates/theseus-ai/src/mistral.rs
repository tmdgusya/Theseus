//! `mistral-conversations`: Mistral's chat completions. Close to OpenAI's, but thinking travels as
//! content chunks, tool call ids are nine characters, and failed tools are marked in their text.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::{Value, json};

use crate::adapter::{Adapter, Request};
use crate::error::AiError;
use crate::event::{Assembler, BlockKind, Finish};
use crate::http::{HttpCall, SseEvent, Wire, bearer};
use crate::model::{Model, ThinkingLevel};
use crate::project::{
    Replay, apply_extra, assistant_blocks, replayable, thinking_level, user_blocks,
};
use crate::types::{ApiId, Message, ToolCallId, UserContent};

const TOOL_ID: usize = 9;

pub(crate) struct MistralConversations;

impl Adapter for MistralConversations {
    const ID: ApiId = ApiId::MISTRAL_CONVERSATIONS;
    type Wire = MistralWire;

    fn call(&self, r: &Request<'_>, warnings: &mut Vec<String>) -> Result<HttpCall, AiError> {
        let body = request_body(r, warnings);
        // The prompt cache lives on one server; this header leads back to it.
        let affinity = r
            .options
            .session
            .clone()
            .map(|session| ("x-affinity", session));
        HttpCall::new(
            r.access,
            "/v1/chat/completions",
            bearer,
            affinity.as_slice(),
            &body,
        )
    }

    fn wire(&self, _: &Model) -> MistralWire {
        MistralWire::default()
    }
}

fn request_body(r: &Request<'_>, warnings: &mut Vec<String>) -> Value {
    let (model, context, options) = (r.model, r.context, r.options);
    let mut body = json!({
        "model": model.id,
        "stream": true,
        "messages": messages(r, warnings),
    });
    if !context.tools.is_empty() {
        body["tools"] = context
            .tools
            .iter()
            .map(|tool| {
                json!({"type": "function", "function": {
                    "name": tool.name, "description": tool.description, "parameters": tool.parameters,
                    "strict": false,
                }})
            })
            .collect();
    }
    if let Some(max_output) = options.max_output {
        body["max_tokens"] = json!(max_output);
    }
    if !options.stop.is_empty() {
        body["stop"] = json!(options.stop);
    }
    if let Some(session) = &options.session {
        body["prompt_cache_key"] = json!(session);
    }
    if let Some(level) = thinking_level(model, options.thinking, warnings) {
        let off = level == ThinkingLevel::Off;
        if model.compat.reasoning_effort != Some(false) {
            body["reasoning_effort"] = json!(match model.thinking_word(level) {
                "off" => "none",
                word => word,
            });
        } else if !off {
            // The first Magistral models only know thinking as a mode.
            body["prompt_mode"] = json!("reasoning");
        }
    }
    apply_extra(&mut body, options, &ApiId::MISTRAL_CONVERSATIONS, warnings);
    body
}

fn messages(r: &Request<'_>, warnings: &mut Vec<String>) -> Vec<Value> {
    let (model, target) = (r.model, r.model.reference());
    let mut out: Vec<Value> = Vec::new();
    if !r.context.system.is_empty() {
        out.push(json!({"role": "system", "content": r.context.system}));
    }
    for message in r.context.messages.iter().filter(|m| replayable(m)) {
        match message {
            Message::User { content } => {
                let chunks: Vec<Value> = user_blocks(content, model, warnings)
                    .iter()
                    .map(|block| chunk(block))
                    .collect();
                if !chunks.is_empty() {
                    out.push(json!({"role": "user", "content": chunks}));
                }
            }
            Message::Assistant(assistant) => {
                let mut content = Vec::new();
                let mut calls = Vec::new();
                for block in assistant_blocks(assistant, &target, tool_id) {
                    match block {
                        Replay::Text { text, .. } if text.trim().is_empty() => {}
                        Replay::Text { text, .. } => {
                            content.push(json!({"type": "text", "text": text}))
                        }
                        Replay::Thinking { opaque, .. } => content.push(opaque.clone()),
                        Replay::ToolCall { id, call, .. } => {
                            let arguments = match &call.arguments {
                                Value::String(raw) => raw.clone(),
                                arguments => arguments.to_string(),
                            };
                            calls.push(json!({
                                "id": id, "type": "function", "index": 0,
                                "function": {"name": call.name, "arguments": arguments},
                            }));
                        }
                    }
                }
                if content.is_empty() && calls.is_empty() {
                    continue;
                }
                let mut turn = json!({"role": "assistant", "prefix": false});
                if !content.is_empty() {
                    turn["content"] = Value::Array(content);
                }
                if !calls.is_empty() {
                    turn["tool_calls"] = Value::Array(calls);
                }
                out.push(turn);
            }
            Message::ToolResult {
                call_id,
                tool,
                content,
                is_error,
            } => {
                let blocks = user_blocks(content, model, warnings);
                out.push(json!({
                    "role": "tool",
                    "tool_call_id": tool_id(&call_id.0),
                    "name": tool,
                    "content": result_chunks(&blocks, *is_error),
                }));
            }
        }
    }
    out
}

/// A tool result: one text, which also says whether the tool failed, then the images.
fn result_chunks(
    blocks: &[impl std::ops::Deref<Target = UserContent>],
    is_error: bool,
) -> Vec<Value> {
    let (mut texts, mut images) = (Vec::new(), Vec::new());
    for block in blocks {
        match &**block {
            UserContent::Text { text } => texts.push(text.as_str()),
            image => images.push(chunk(image)),
        }
    }
    let text = texts.join("\n");
    let text = match text.trim() {
        "" if images.is_empty() => "(no tool output)",
        "" => "(see attached image)",
        text => text,
    };
    let mark = if is_error { "[tool error] " } else { "" };
    let mut chunks = vec![json!({"type": "text", "text": format!("{mark}{text}")})];
    chunks.append(&mut images);
    chunks
}

fn chunk(block: &UserContent) -> Value {
    match block {
        UserContent::Text { text } => json!({"type": "text", "text": text}),
        UserContent::Image { mime_type, data } => {
            json!({"type": "image_url", "image_url": format!("data:{mime_type};base64,{data}")})
        }
    }
}

/// Mistral takes ids of exactly nine letters and digits. Its own pass through; the others become a
/// hash, the same one in a call and in its result.
fn tool_id(id: &str) -> String {
    if id.len() == TOOL_ID && id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return id.to_owned();
    }
    let mut hasher = DefaultHasher::new();
    id.hash(&mut hasher);
    let mut rest = hasher.finish();
    (0..TOOL_ID)
        .map(|_| {
            let digit = b"0123456789abcdefghijklmnopqrstuvwxyz"[(rest % 36) as usize];
            rest /= 36;
            char::from(digit)
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Text,
    Thinking,
}

/// Reads chunks until `[DONE]`. Text and thinking close when the other begins; tool calls may
/// interleave, so they stay open until the end.
#[derive(Default)]
pub(crate) struct MistralWire {
    current: Option<(Slot, u64)>,
    /// Block keys of the tool calls, by the wire's index, or by id where it gives none.
    calls: BTreeMap<String, u64>,
    next_key: u64,
    finish: Option<Result<Finish, AiError>>,
}

impl MistralWire {
    fn key(&mut self) -> u64 {
        self.next_key += 1;
        self.next_key
    }

    /// GLM on Mistral sends empty deltas around thinking; a block for one would split it.
    fn append(&mut self, slot: Slot, text: &str, asm: &mut Assembler) {
        if text.is_empty() {
            return;
        }
        let key = match self.current {
            Some((current, key)) if current == slot => key,
            _ => {
                self.close(asm);
                let key = self.key();
                asm.begin(
                    key,
                    match slot {
                        Slot::Text => BlockKind::Text,
                        Slot::Thinking => BlockKind::Thinking,
                    },
                );
                self.current = Some((slot, key));
                key
            }
        };
        asm.delta(key, text);
    }

    fn close(&mut self, asm: &mut Assembler) {
        if let Some((slot, key)) = self.current.take() {
            if slot == Slot::Thinking {
                let text = asm.text_of(key);
                let chunk =
                    json!({"type": "thinking", "thinking": [{"type": "text", "text": text}]});
                asm.set_opaque(key, chunk);
            }
            asm.end(key);
        }
    }

    fn content(&mut self, item: &Value, asm: &mut Assembler) {
        if let Some(text) = item.as_str() {
            self.append(Slot::Text, text, asm);
        } else if item["type"] == "text" {
            self.append(Slot::Text, item["text"].as_str().unwrap_or_default(), asm);
        } else if item["type"] == "thinking" {
            for part in item["thinking"].as_array().into_iter().flatten() {
                let text = part["text"].as_str().unwrap_or_default();
                self.append(Slot::Thinking, text, asm);
            }
        }
    }

    fn tool_call(&mut self, call: &Value, asm: &mut Assembler) {
        self.close(asm);
        let position = call["index"].as_u64();
        let id = match call["id"].as_str() {
            Some(id) if !id.is_empty() && id != "null" => id.to_owned(),
            _ => tool_id(&format!("toolcall:{}", position.unwrap_or_default())),
        };
        let slot = position.map_or_else(|| id.clone(), |position| position.to_string());
        let key = match self.calls.get(&slot) {
            Some(&key) => key,
            None => {
                let key = self.key();
                let name = call["function"]["name"].as_str().unwrap_or_default();
                asm.begin(
                    key,
                    BlockKind::ToolCall {
                        id: ToolCallId(id),
                        name: name.to_owned(),
                    },
                );
                self.calls.insert(slot, key);
                key
            }
        };
        match &call["function"]["arguments"] {
            Value::String(piece) => asm.delta(key, piece),
            Value::Null => {}
            whole => asm.delta(key, &whole.to_string()),
        }
    }

    fn read_usage(usage: &Value, asm: &mut Assembler) {
        let prompt = usage["prompt_tokens"].as_u64().unwrap_or_default();
        // Mistral has spelled this field in several ways.
        let cached = [
            &usage["prompt_tokens_details"]["cached_tokens"],
            &usage["prompt_token_details"]["cached_tokens"],
            &usage["num_cached_tokens"],
        ]
        .iter()
        .find_map(|count| count.as_u64())
        .unwrap_or_default()
        .min(prompt);
        let slot = asm.usage_mut();
        slot.input = prompt - cached;
        slot.cache_read = cached;
        slot.output = usage["completion_tokens"].as_u64().unwrap_or_default();
    }
}

impl Wire for MistralWire {
    fn on_event(
        &mut self,
        event: SseEvent,
        asm: &mut Assembler,
    ) -> Result<Option<Finish>, AiError> {
        match event.data.trim() {
            "" => return Ok(None),
            "[DONE]" => return self.on_eof(asm).map(Some),
            _ => {}
        }
        let chunk: Value = serde_json::from_str(&event.data)
            .map_err(|e| AiError::protocol(format!("unreadable chunk: {e}")))?;
        let Some(choices) = chunk["choices"].as_array() else {
            let message = [
                &chunk["error"]["message"],
                &chunk["message"],
                &chunk["error"],
            ]
            .iter()
            .find_map(|message| message.as_str());
            return Err(match message {
                Some(message) => AiError::Provider {
                    message: message.to_owned(),
                },
                None => AiError::protocol("a chunk without choices"),
            });
        };
        asm.set_response_id(chunk["id"].as_str().filter(|id| !id.is_empty()));
        if chunk["usage"].is_object() {
            Self::read_usage(&chunk["usage"], asm);
        }
        let Some(choice) = choices.first() else {
            return Ok(None);
        };
        let delta = &choice["delta"];
        match &delta["content"] {
            Value::Array(items) => items.iter().for_each(|item| self.content(item, asm)),
            item => self.content(item, asm),
        }
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            self.tool_call(call, asm);
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.finish = Some(match reason {
                "stop" => Ok(Finish::Stop),
                "length" | "model_length" => Ok(Finish::Length),
                "tool_calls" => Ok(Finish::ToolUse),
                "content_filter" => Ok(Finish::Refusal),
                other => Err(AiError::Provider {
                    message: format!("the model stopped with: {other}"),
                }),
            });
        }
        Ok(None)
    }

    fn on_eof(&mut self, asm: &mut Assembler) -> Result<Finish, AiError> {
        let finish = self
            .finish
            .take()
            .ok_or_else(|| AiError::protocol("stream ended without a finish_reason"))??;
        self.close(asm);
        Ok(finish)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Options;
    use crate::auth::Keyring;
    use crate::catalog::Catalog;
    use crate::types::Context;
    use tokio_util::sync::CancellationToken;

    async fn call(model: &Model, options: &Options) -> (HttpCall, Value, Vec<String>) {
        let keyring = Keyring::with_env(|name| (name == "MISTRAL_API_KEY").then(|| "key".into()));
        let access = keyring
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
        let call = MistralConversations.call(&request, &mut warnings).unwrap();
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
            .filter(|model| model.api == ApiId::MISTRAL_CONVERSATIONS)
        {
            count += 1;
            let (call, body, _) = call(model, &Options::default()).await;
            assert_eq!(call.url, "https://api.mistral.ai/v1/chat/completions");
            assert_eq!(body.get("reasoning_effort"), None);
            for &level in &model.thinking {
                let (_, body, warnings) = self::call(model, &thinking(level)).await;
                let word = match level {
                    ThinkingLevel::Off => "none",
                    level => level.as_str(),
                };
                assert_eq!(body["reasoning_effort"], word, "{}", model.id);
                assert!(warnings.is_empty());
            }
        }
        assert_eq!(count, 24);
    }

    #[tokio::test]
    async fn a_model_without_efforts_thinks_as_a_mode() {
        let user = "[providers.mistral.models.magistral-old]\ncontext_window = 1000\nmax_output = 100\nthinking = [\"off\", \"high\"]\ncompat = { reasoning_effort = false }";
        let catalog = Catalog::load(user).unwrap();
        let model = catalog.resolve("mistral/magistral-old").unwrap();
        for (level, mode) in [
            (ThinkingLevel::High, Some(&json!("reasoning"))),
            (ThinkingLevel::Off, None),
        ] {
            let (_, body, _) = call(model, &thinking(level)).await;
            assert_eq!(body.get("prompt_mode"), mode);
            assert_eq!(body.get("reasoning_effort"), None);
        }
    }

    #[test]
    fn tool_ids_are_nine_letters_or_digits() {
        assert_eq!(tool_id("aB3dE6gH9"), "aB3dE6gH9");
        let ids = [
            "toolu_01A",
            "call_1",
            "call-1",
            "",
            "fc|1",
            "longer-than-nine",
        ]
        .map(tool_id);
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(id.len(), TOOL_ID);
            assert!(id.bytes().all(|byte| byte.is_ascii_alphanumeric()), "{id}");
            assert!(!ids[..i].contains(id), "{id} twice");
        }
    }

    #[test]
    fn a_tool_result_says_how_it_went() {
        let text = |text: &str| Box::new(UserContent::Text { text: text.into() });
        let image = Box::new(UserContent::Image {
            mime_type: "image/png".into(),
            data: "aGk=".into(),
        });
        let first = |blocks: &[Box<UserContent>], is_error| {
            result_chunks(blocks, is_error)[0]["text"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        assert_eq!(first(&[text("a "), text("b\n")], false), "a \nb");
        assert_eq!(first(&[text("boom")], true), "[tool error] boom");
        assert_eq!(first(&[], true), "[tool error] (no tool output)");
        assert_eq!(
            first(std::slice::from_ref(&image), false),
            "(see attached image)"
        );
        assert_eq!(
            result_chunks(&[image], false)[1],
            json!({"type": "image_url", "image_url": "data:image/png;base64,aGk="})
        );
    }
}
