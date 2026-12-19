//! `openai-completions`: Chat Completions with server-sent events. Covers OpenAI and the
//! many servers that speak the same protocol (OpenRouter, Ollama, vLLM, llama.cpp, ...).

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::api::{Api, Options};
use crate::error::AiError;
use crate::event::{Assembler, BlockKind, EventStream, Finish};
use crate::http::{DEFAULT_MAX_RETRIES, HttpCall, SseEvent, Wire, rejected, stream_sse};
use crate::model::{Model, ThinkingLevel};
use crate::project::{
    IMAGE_OMITTED, Replay, apply_extra, assistant_blocks, normalize_tool_id, replayable,
    thinking_level, user_blocks,
};
use crate::types::{ApiId, Context, Message, ToolCallId, UserContent};

const MAX_TOOL_ID: usize = 40;
/// Fields compatible servers stream reasoning in, in the order they are checked.
const REASONING_FIELDS: [&str; 3] = ["reasoning_content", "reasoning", "reasoning_text"];

pub(crate) struct OpenAiCompletions {
    http: reqwest::Client,
}

impl OpenAiCompletions {
    pub(crate) fn new(http: reqwest::Client) -> Self {
        OpenAiCompletions { http }
    }
}

impl Api for OpenAiCompletions {
    fn id(&self) -> ApiId {
        ApiId::OPENAI_COMPLETIONS
    }

    fn stream(
        &self,
        model: &Model,
        context: &Context,
        options: &Options,
        cancel: CancellationToken,
    ) -> EventStream {
        let mut warnings = Vec::new();
        let body = request_body(model, context, options, &mut warnings);
        let call = model
            .endpoint
            .resolve(|var| std::env::var(var).ok())
            .and_then(|endpoint| {
                let auth = endpoint
                    .api_key
                    .as_ref()
                    .map(|key| ("authorization", format!("Bearer {}", key.expose())));
                HttpCall::new(&endpoint, "/chat/completions", auth, &[], &body)
            });
        match call {
            Ok(call) => stream_sse(
                self.http.clone(),
                call,
                CompletionsWire::default(),
                model,
                warnings,
                options.max_retries.unwrap_or(DEFAULT_MAX_RETRIES),
                cancel,
            ),
            Err(error) => rejected(model, error),
        }
    }
}

pub(crate) fn request_body(
    model: &Model,
    context: &Context,
    options: &Options,
    warnings: &mut Vec<String>,
) -> Value {
    let target = model.reference();
    let tool_id = |id: &str| normalize_tool_id(id, MAX_TOOL_ID);
    let mut messages: Vec<Value> = Vec::new();
    if !context.system.is_empty() {
        messages.push(json!({"role": "system", "content": context.system}));
    }
    for message in context
        .messages
        .iter()
        .filter(|message| replayable(message))
    {
        match message {
            Message::User { content } => {
                let blocks = user_blocks(content, model, warnings);
                let content = match blocks.as_slice() {
                    [] => continue,
                    [single] => match single.as_ref() {
                        UserContent::Text { text } => json!(text),
                        UserContent::Image { .. } => Value::Array(vec![part(single)]),
                    },
                    blocks => blocks.iter().map(|block| part(block)).collect(),
                };
                messages.push(json!({"role": "user", "content": content}));
            }
            Message::Assistant(assistant) => {
                let mut texts: Vec<String> = Vec::new();
                let mut tool_calls = Vec::new();
                let mut out = json!({"role": "assistant"});
                for block in assistant_blocks(assistant, &target, tool_id) {
                    match block {
                        Replay::Text(chunk) => texts.push(chunk.into_owned()),
                        Replay::Thinking {
                            text: thought,
                            opaque,
                        } => match opaque["field"].as_str() {
                            Some(field) => {
                                let field_text =
                                    out[field].as_str().unwrap_or_default().to_owned() + thought;
                                out[field] = json!(field_text);
                            }
                            None => texts.push(format!("<thinking>\n{thought}\n</thinking>")),
                        },
                        Replay::ToolCall { id, call } => {
                            let arguments = match &call.arguments {
                                Value::String(raw) => raw.clone(),
                                arguments => arguments.to_string(),
                            };
                            tool_calls.push(
                                json!({"id": id, "type": "function", "function": {"name": call.name, "arguments": arguments}}),
                            );
                        }
                    }
                }
                let text = texts.join("\n\n");
                if text.is_empty()
                    && tool_calls.is_empty()
                    && out.as_object().is_some_and(|o| o.len() == 1)
                {
                    continue;
                }
                out["content"] = if text.is_empty() {
                    Value::Null
                } else {
                    json!(text)
                };
                if !tool_calls.is_empty() {
                    out["tool_calls"] = Value::Array(tool_calls);
                }
                messages.push(out);
            }
            Message::ToolResult {
                call_id, content, ..
            } => {
                let text: Vec<String> = user_blocks(content, model, warnings)
                    .iter()
                    .map(|block| match block.as_ref() {
                        UserContent::Text { text } => text.clone(),
                        UserContent::Image { .. } => {
                            warnings.push("openai-completions tool results carry no images; sent a placeholder".into());
                            IMAGE_OMITTED.to_owned()
                        }
                    })
                    .collect();
                messages.push(json!({"role": "tool", "tool_call_id": tool_id(&call_id.0), "content": text.join("\n")}));
            }
        }
    }

    let mut body = json!({
        "model": model.id,
        "messages": messages,
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    if !context.tools.is_empty() {
        body["tools"] = context
            .tools
            .iter()
            .map(|tool| {
                json!({"type": "function", "function": {
                    "name": tool.name, "description": tool.description, "parameters": tool.parameters,
                }})
            })
            .collect();
    }
    if let Some(max_output) = options.max_output {
        let field = model
            .compat
            .max_tokens_field
            .as_deref()
            .unwrap_or("max_completion_tokens");
        body[field] = json!(max_output);
    }
    if !options.stop.is_empty() {
        body["stop"] = json!(options.stop);
    }
    if let Some(level) = thinking_level(model, options.thinking, warnings) {
        body["reasoning_effort"] = json!(if level == ThinkingLevel::Off {
            "none"
        } else {
            level.as_str()
        });
    }
    apply_extra(&mut body, options, &ApiId::OPENAI_COMPLETIONS, warnings);
    body
}

fn part(block: &UserContent) -> Value {
    match block {
        UserContent::Text { text } => json!({"type": "text", "text": text}),
        UserContent::Image { mime_type, data } => {
            json!({"type": "image_url", "image_url": {"url": format!("data:{mime_type};base64,{data}")}})
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Text,
    Thinking(&'static str),
    Tool(u64),
}

/// Reads chunks until `[DONE]`. The protocol has no block boundaries, so a block closes
/// when the next delta is of another kind (or another tool call).
#[derive(Default)]
struct CompletionsWire {
    current: Option<(Slot, u64)>,
    next_key: u64,
    finish: Option<Finish>,
    refused: bool,
}

impl CompletionsWire {
    fn switch(&mut self, asm: &mut Assembler, slot: Slot, kind: impl FnOnce() -> BlockKind) -> u64 {
        if let Some((current, key)) = self.current
            && current == slot
        {
            return key;
        }
        self.close(asm);
        let key = self.next_key;
        self.next_key += 1;
        asm.begin(key, kind());
        self.current = Some((slot, key));
        key
    }

    fn close(&mut self, asm: &mut Assembler) {
        if let Some((slot, key)) = self.current.take() {
            if let Slot::Thinking(field) = slot {
                asm.set_opaque(key, json!({"field": field}));
            }
            asm.end(key);
        }
    }

    fn finish(&mut self, asm: &mut Assembler) -> Finish {
        self.close(asm);
        if self.refused {
            Finish::Refusal
        } else {
            self.finish.unwrap_or(Finish::Stop)
        }
    }
}

impl Wire for CompletionsWire {
    fn on_event(
        &mut self,
        event: SseEvent,
        asm: &mut Assembler,
    ) -> Result<Option<Finish>, AiError> {
        if event.data.trim() == "[DONE]" {
            return Ok(Some(self.finish(asm)));
        }
        let chunk: Value = serde_json::from_str(&event.data)
            .map_err(|e| AiError::protocol(format!("unreadable chunk: {e}")))?;
        if let Some(error) = chunk.get("error") {
            let message = error["message"]
                .as_str()
                .or(error.as_str())
                .map(str::to_owned)
                .unwrap_or(error.to_string());
            return Err(AiError::Provider { message });
        }
        asm.set_response_id(chunk["id"].as_str());
        if let Some(usage) = chunk.get("usage").filter(|usage| usage.is_object()) {
            let prompt = usage["prompt_tokens"].as_u64().unwrap_or_default();
            let cached = usage["prompt_tokens_details"]["cached_tokens"]
                .as_u64()
                .unwrap_or_default();
            let slot = asm.usage_mut();
            slot.input = prompt.saturating_sub(cached);
            slot.cache_read = cached;
            slot.output = usage["completion_tokens"].as_u64().unwrap_or_default();
        }
        let Some(choice) = chunk["choices"].get(0) else {
            return Ok(None);
        };
        let delta = &choice["delta"];
        if let Some((field, text)) = REASONING_FIELDS.iter().find_map(|field| {
            delta[*field]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(|text| (*field, text))
        }) {
            let key = self.switch(asm, Slot::Thinking(field), || BlockKind::Thinking);
            asm.delta(key, text);
        }
        for (field, refusal) in [("content", false), ("refusal", true)] {
            if let Some(text) = delta[field].as_str().filter(|text| !text.is_empty()) {
                self.refused |= refusal;
                let key = self.switch(asm, Slot::Text, || BlockKind::Text);
                asm.delta(key, text);
            }
        }
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            let position = call["index"].as_u64().unwrap_or_default();
            let key = self.switch(asm, Slot::Tool(position), || BlockKind::ToolCall {
                id: ToolCallId(
                    call["id"]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("call_{position}")),
                ),
                name: call["function"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            });
            asm.delta(
                key,
                call["function"]["arguments"].as_str().unwrap_or_default(),
            );
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.finish = Some(match reason {
                "stop" => Finish::Stop,
                "length" => Finish::Length,
                "tool_calls" | "function_call" => Finish::ToolUse,
                "content_filter" => Finish::Refusal,
                other => {
                    asm.warn(format!(
                        "unknown finish_reason `{other}` read as a normal stop"
                    ));
                    Finish::Stop
                }
            });
        }
        Ok(None)
    }

    fn on_eof(&mut self, asm: &mut Assembler) -> Result<Finish, AiError> {
        match self.finish {
            Some(_) => Ok(self.finish(asm)),
            None => Err(AiError::protocol("stream ended before [DONE]")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Catalog;

    #[test]
    fn options_translate_to_completions_fields() {
        let toml = "[providers.p]\napi = \"openai-completions\"\nbase_url = \"http://x\"\n[providers.p.models.m]\ncontext_window = 1000\nmax_output = 4000\nthinking = [\"off\", \"minimal\", \"low\", \"medium\", \"high\"]\ncompat = { max_tokens_field = \"max_tokens\" }";
        let model = Catalog::from_toml(&[toml])
            .unwrap()
            .resolve("p/m")
            .unwrap()
            .clone();
        let options = Options {
            thinking: Some(ThinkingLevel::Max),
            max_output: Some(500),
            stop: vec!["END".into()],
            ..Options::default()
        };
        let mut warnings = Vec::new();
        let body = request_body(
            &model,
            &Context {
                messages: vec![Message::user("hi")],
                ..Context::default()
            },
            &options,
            &mut warnings,
        );
        assert_eq!(body["reasoning_effort"], json!("high"));
        assert_eq!(body["max_tokens"], json!(500));
        assert_eq!(body["stop"], json!(["END"]));
        assert_eq!(body["messages"], json!([{"role": "user", "content": "hi"}]));
        assert_eq!(warnings.len(), 1, "max clamped to high is reported");
    }
}
