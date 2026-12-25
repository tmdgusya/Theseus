//! `anthropic-messages`: the Messages API with server-sent events.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::adapter::{Adapter, Request};
use crate::api::Options;
use crate::auth::{Access, Credential};
use crate::error::AiError;
use crate::event::{Assembler, BlockKind, Finish};
use crate::headers;
use crate::http::{HttpCall, SseEvent, Wire};
use crate::model::{Model, SessionFormat, ThinkingFormat, ThinkingLevel};
use crate::project::{
    Replay, apply_extra, assistant_blocks, normalize_tool_id, replayable, thinking_budget,
    thinking_level, user_blocks,
};
use crate::types::{ApiId, Context, Message, ToolCallId, UserContent};

const VERSION: &str = "2023-06-01";
const MAX_TOOL_ID: usize = 64;
/// What a Claude subscription call must say it is. An API key call does not.
const CLAUDE_CODE_IDENTITY: &str = "You are Claude Code, Anthropic's official CLI for Claude.";

pub(crate) struct AnthropicMessages;

impl Adapter for AnthropicMessages {
    const ID: ApiId = ApiId::ANTHROPIC_MESSAGES;
    type Wire = AnthropicWire;

    fn call(&self, r: &Request<'_>, warnings: &mut Vec<String>) -> Result<HttpCall, AiError> {
        let body = request_body(
            r.model,
            r.context,
            r.options,
            subscription(r.access),
            warnings,
        );
        let mut defaults = vec![("anthropic-version", VERSION.to_owned())];
        defaults.extend(headers::session(
            r.model,
            r.options,
            SessionFormat::Affinity,
        ));
        defaults.extend(headers::copilot(r.model, r.context));
        let key = headers::key(r.model, |key| ("x-api-key", key.to_owned()));
        HttpCall::new(r.access, "/v1/messages", key, &defaults, &body)
    }

    fn wire(&self, _: &Model) -> AnthropicWire {
        AnthropicWire::default()
    }
}

/// A Claude Pro/Max access token. The sign-in stores one; an API key does not look like this.
fn subscription(access: &Access) -> bool {
    match &access.credential {
        Credential::Key(secret) | Credential::Bearer(secret) => {
            secret.expose().contains("sk-ant-oat")
        }
        Credential::None | Credential::Aws { .. } => false,
    }
}

fn request_body(
    model: &Model,
    context: &Context,
    options: &Options,
    subscription: bool,
    warnings: &mut Vec<String>,
) -> Value {
    let target = model.reference();
    let tool_id = |id: &str| normalize_tool_id(id, MAX_TOOL_ID);
    let mut messages: Vec<Value> = Vec::new();
    let mut open_tool_results = false;
    for message in context
        .messages
        .iter()
        .filter(|message| replayable(message))
    {
        match message {
            Message::User { content } => {
                let blocks = content_blocks(content, model, warnings);
                if !blocks.is_empty() {
                    messages.push(json!({"role": "user", "content": blocks}));
                }
                open_tool_results = false;
            }
            Message::Assistant(assistant) => {
                let blocks: Vec<Value> = assistant_blocks(assistant, &target, tool_id)
                    .into_iter()
                    .map(|block| match block {
                        Replay::Text { text, .. } => json!({"type": "text", "text": text}),
                        // A block without a signature proves nothing; only some hosts take it back.
                        Replay::Thinking { text, opaque }
                            if opaque["signature"] == ""
                                && !text.trim().is_empty()
                                && !model.compat.allow_empty_signature =>
                        {
                            json!({"type": "text", "text": text})
                        }
                        Replay::Thinking { opaque, .. } => opaque.clone(),
                        Replay::ToolCall { id, call, .. } => {
                            let input = if call.arguments.is_object() {
                                call.arguments.clone()
                            } else {
                                json!({})
                            };
                            json!({"type": "tool_use", "id": id, "name": call.name, "input": input})
                        }
                    })
                    .collect();
                if !blocks.is_empty() {
                    messages.push(json!({"role": "assistant", "content": blocks}));
                }
                open_tool_results = false;
            }
            Message::ToolResult {
                call_id,
                content,
                is_error,
                ..
            } => {
                let mut result = json!({"type": "tool_result", "tool_use_id": tool_id(&call_id.0)});
                let blocks = content_blocks(content, model, warnings);
                if !blocks.is_empty() {
                    result["content"] = Value::Array(blocks);
                }
                if *is_error {
                    result["is_error"] = json!(true);
                }
                // Results of one assistant turn travel together in a single user message.
                if open_tool_results
                    && let Some(Value::Array(results)) =
                        messages.last_mut().map(|last| &mut last["content"])
                {
                    results.push(result);
                } else {
                    messages.push(json!({"role": "user", "content": [result]}));
                }
                open_tool_results = true;
            }
        }
    }

    let max_tokens = options.max_output.unwrap_or(model.max_output);
    let mut body =
        json!({"model": model.id, "max_tokens": max_tokens, "stream": true, "messages": messages});
    if subscription {
        let mut system = vec![json!({"type": "text", "text": CLAUDE_CODE_IDENTITY})];
        if !context.system.is_empty() {
            system.push(json!({"type": "text", "text": context.system}));
        }
        body["system"] = json!(system);
    } else if !context.system.is_empty() {
        body["system"] = json!(context.system);
    }
    if !context.tools.is_empty() {
        body["tools"] = context
            .tools
            .iter()
            .map(|tool| json!({"name": tool.name, "description": tool.description, "input_schema": tool.parameters}))
            .collect();
    }
    if !options.stop.is_empty() {
        body["stop_sequences"] = json!(options.stop);
    }
    if let Some(level) = thinking_level(model, options.thinking, warnings) {
        let budget = model.compat.thinking_format == Some(ThinkingFormat::Budget);
        match level {
            ThinkingLevel::Off if budget => {}
            ThinkingLevel::Off => body["thinking"] = json!({"type": "disabled"}),
            level if budget => {
                let budget = thinking_budget(level).min(max_tokens.saturating_sub(1));
                if budget >= 1024 {
                    body["thinking"] = json!({"type": "enabled", "budget_tokens": budget});
                } else {
                    warnings.push(format!(
                        "max_tokens {max_tokens} leaves no room for a thinking budget; thinking off"
                    ));
                }
            }
            level => {
                body["thinking"] = json!({"type": "adaptive"});
                body["output_config"] = json!({"effort": model.thinking_word(level)});
            }
        }
    }
    if options.session.is_some() {
        mark_cache(&mut body, model);
    }
    apply_extra(&mut body, options, &ApiId::ANTHROPIC_MESSAGES, warnings);
    body
}

/// Asks for the tools, the system prompt and the conversation so far to be cached, each as a prefix
/// of its own: the next turn repeats all three, another run of the same role the first two.
fn mark_cache(body: &mut Value, model: &Model) {
    let mark = || json!({"type": "ephemeral"});
    if let Some(system) = body.get_mut("system") {
        match system {
            Value::Array(blocks) => {
                for block in blocks.iter_mut().filter(|block| block["type"] == "text") {
                    block["cache_control"] = mark();
                }
            }
            other => {
                *other = json!([{
                    "type": "text",
                    "text": other.take(),
                    "cache_control": mark()
                }]);
            }
        }
    }
    if model.compat.cache_control_on_tools != Some(false)
        && let Some(tool) = body["tools"]
            .as_array_mut()
            .and_then(|tools| tools.last_mut())
    {
        tool["cache_control"] = mark();
    }
    // Thinking takes no mark, but a request ends with the user's or a tool's words.
    if let Some(last) = body["messages"]
        .as_array_mut()
        .and_then(|all| all.last_mut())
        && last["role"] == "user"
        && let Some(block) = last["content"]
            .as_array_mut()
            .and_then(|blocks| blocks.last_mut())
    {
        block["cache_control"] = mark();
    }
}

fn content_blocks(
    content: &[UserContent],
    model: &Model,
    warnings: &mut Vec<String>,
) -> Vec<Value> {
    user_blocks(content, model, warnings)
        .iter()
        .map(|block| match block.as_ref() {
            UserContent::Text { text } => json!({"type": "text", "text": text}),
            UserContent::Image { mime_type, data } => {
                json!({"type": "image", "source": {"type": "base64", "media_type": mime_type, "data": data}})
            }
        })
        .collect()
}

/// Reads `message_start … message_stop`. Block keys are the wire's content block indices.
#[derive(Default)]
pub(crate) struct AnthropicWire {
    stop: Option<Finish>,
    /// Signatures of open thinking blocks, by wire index.
    signatures: BTreeMap<u64, String>,
}

impl AnthropicWire {
    fn read_usage(asm: &mut Assembler, usage: &Value) {
        let usage_slot = asm.usage_mut();
        let fields = [
            ("input_tokens", &mut usage_slot.input),
            ("output_tokens", &mut usage_slot.output),
            ("cache_read_input_tokens", &mut usage_slot.cache_read),
            ("cache_creation_input_tokens", &mut usage_slot.cache_write),
        ];
        for (name, slot) in fields {
            if let Some(count) = usage[name].as_u64() {
                *slot = count;
            }
        }
    }
}

fn str_at<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

impl Wire for AnthropicWire {
    fn on_event(
        &mut self,
        event: SseEvent,
        asm: &mut Assembler,
    ) -> Result<Option<Finish>, AiError> {
        let value: Value = serde_json::from_str(&event.data).map_err(|e| {
            AiError::protocol(format!(
                "unreadable {} event: {e}",
                event.event.unwrap_or_default()
            ))
        })?;
        let index = value["index"].as_u64().unwrap_or_default();
        match str_at(&value, "type") {
            "message_start" => {
                asm.set_response_id(value["message"]["id"].as_str());
                Self::read_usage(asm, &value["message"]["usage"]);
            }
            "content_block_start" => {
                let block = &value["content_block"];
                match str_at(block, "type") {
                    "text" => {
                        asm.begin(index, BlockKind::Text);
                        asm.delta(index, str_at(block, "text"));
                    }
                    "thinking" => {
                        asm.begin(index, BlockKind::Thinking);
                        asm.delta(index, str_at(block, "thinking"));
                        self.signatures
                            .insert(index, str_at(block, "signature").to_owned());
                    }
                    "redacted_thinking" => {
                        asm.begin(index, BlockKind::Thinking);
                        asm.set_opaque(index, block.clone());
                    }
                    "tool_use" => asm.begin(
                        index,
                        BlockKind::ToolCall {
                            id: ToolCallId(str_at(block, "id").to_owned()),
                            name: str_at(block, "name").to_owned(),
                        },
                    ),
                    other => asm.warn(format!("ignored unsupported content block type `{other}`")),
                }
            }
            "content_block_delta" => {
                let delta = &value["delta"];
                match str_at(delta, "type") {
                    "text_delta" => asm.delta(index, str_at(delta, "text")),
                    "thinking_delta" => asm.delta(index, str_at(delta, "thinking")),
                    "input_json_delta" => asm.delta(index, str_at(delta, "partial_json")),
                    "signature_delta" => {
                        self.signatures
                            .entry(index)
                            .or_default()
                            .push_str(str_at(delta, "signature"));
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                if let Some(signature) = self.signatures.remove(&index) {
                    let block = json!({"type": "thinking", "thinking": asm.text_of(index), "signature": signature});
                    asm.set_opaque(index, block);
                }
                asm.end(index);
            }
            "message_delta" => {
                if let Some(reason) = value["delta"]["stop_reason"].as_str() {
                    self.stop = Some(match reason {
                        "end_turn" | "stop_sequence" | "pause_turn" => Finish::Stop,
                        "max_tokens" | "model_context_window_exceeded" => Finish::Length,
                        "tool_use" => Finish::ToolUse,
                        "refusal" | "sensitive" => Finish::Refusal,
                        other => {
                            asm.warn(format!(
                                "unknown stop_reason `{other}` read as a normal stop"
                            ));
                            Finish::Stop
                        }
                    });
                }
                Self::read_usage(asm, &value["usage"]);
            }
            "message_stop" => return Ok(Some(self.stop.unwrap_or(Finish::Stop))),
            "error" => {
                let message = value["error"]["message"]
                    .as_str()
                    .unwrap_or("unknown error")
                    .to_owned();
                return Err(AiError::Provider { message });
            }
            _ => {}
        }
        Ok(None)
    }

    fn on_eof(&mut self, _asm: &mut Assembler) -> Result<Finish, AiError> {
        Err(AiError::protocol("stream ended before message_stop"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;

    fn model(extra: &str) -> Model {
        let toml = format!(
            "[providers.p]\napi = \"anthropic-messages\"\nbase_url = \"http://x\"\n[providers.p.models.m]\ncontext_window = 1000\nmax_output = 4000\n{extra}"
        );
        Catalog::from_toml(&[&toml])
            .unwrap()
            .resolve("p/m")
            .unwrap()
            .clone()
    }

    fn body(model: &Model, options: &Options) -> (Value, Vec<String>) {
        let mut warnings = Vec::new();
        let body = request_body(
            model,
            &Context {
                messages: vec![Message::user("hi")],
                ..Context::default()
            },
            options,
            false,
            &mut warnings,
        );
        (body, warnings)
    }

    #[test]
    fn thinking_levels_use_the_model_dialect() {
        let adaptive = model("thinking = [\"low\", \"medium\", \"high\", \"xhigh\", \"max\"]");
        let options = Options {
            thinking: Some(ThinkingLevel::High),
            ..Options::default()
        };
        let (sent, warnings) = body(&adaptive, &options);
        assert_eq!(
            (&sent["thinking"], &sent["output_config"]),
            (&json!({"type": "adaptive"}), &json!({"effort": "high"}))
        );
        assert!(warnings.is_empty());

        let (sent, warnings) = body(
            &adaptive,
            &Options {
                thinking: Some(ThinkingLevel::Off),
                ..Options::default()
            },
        );
        assert_eq!(sent["output_config"], json!({"effort": "low"}));
        assert_eq!(warnings.len(), 1, "clamping off to low is reported");

        let budget = model(
            "thinking = [\"off\", \"low\", \"high\"]\ncompat = { thinking_format = \"budget\" }",
        );
        let (sent, _) = body(&budget, &options);
        assert_eq!(
            sent["thinking"],
            json!({"type": "enabled", "budget_tokens": 3999})
        );
        assert_eq!(sent.get("output_config"), None);

        let plain = model("");
        let (sent, warnings) = body(&plain, &options);
        assert_eq!(sent.get("thinking"), None);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn parallel_tool_results_share_one_user_message() {
        use crate::types::{AssistantContent, AssistantMessage, StopReason, ToolCall, Usage};
        let model = model("");
        let calls: Vec<ToolCall> = ["a", "b"]
            .map(|id| ToolCall {
                id: ToolCallId(id.into()),
                name: "run".into(),
                arguments: json!({}),
                opaque: None,
            })
            .into();
        let turn = AssistantMessage {
            content: calls
                .iter()
                .cloned()
                .map(AssistantContent::ToolCall)
                .collect(),
            stop_reason: StopReason::ToolUse,
            usage: Usage::default(),
            model: model.reference(),
            response_id: None,
        };
        let context = Context {
            messages: vec![
                Message::user("go"),
                Message::Assistant(turn),
                Message::tool_result(&calls[0], "1", false),
                Message::tool_result(&calls[1], "boom", true),
                Message::user("and?"),
            ],
            ..Context::default()
        };
        let sent = request_body(
            &model,
            &context,
            &Options::default(),
            false,
            &mut Vec::new(),
        );
        assert_eq!(
            sent["messages"].as_array().unwrap()[2..],
            [
                json!({"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "a", "content": [{"type": "text", "text": "1"}]},
                    {"type": "tool_result", "tool_use_id": "b", "content": [{"type": "text", "text": "boom"}], "is_error": true},
                ]}),
                json!({"role": "user", "content": [{"type": "text", "text": "and?"}]}),
            ]
        );
    }

    #[test]
    fn extra_merges_into_the_body() {
        let adaptive = model("thinking = [\"high\"]");
        let options = Options {
            thinking: Some(ThinkingLevel::High),
            extra: [(
                ApiId::ANTHROPIC_MESSAGES,
                json!({"thinking": {"display": "summarized"}}),
            )]
            .into(),
            ..Options::default()
        };
        let (sent, _) = body(&adaptive, &options);
        assert_eq!(
            sent["thinking"],
            json!({"type": "adaptive", "display": "summarized"})
        );
    }
}
