//! `google-interactions`: a conversation as typed steps, for the Google AI Ultra plan. Nothing is
//! stored at Google, so every request carries the whole conversation.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::{google_call, provider_error, read_json, str_at};
use crate::adapter::{Adapter, Request};
use crate::api::Options;
use crate::error::AiError;
use crate::event::{Assembler, BlockKind, Finish};
use crate::http::{HttpCall, SseEvent, Wire};
use crate::model::{Model, ThinkingLevel};
use crate::project::{
    Replay, apply_extra, assistant_blocks, replayable, thinking_level, user_blocks,
};
use crate::types::{ApiId, AssistantMessage, Context, Message, ToolCallId, UserContent};

/// What Google documents for replaying a function call the model did not sign.
const UNSIGNED: &str = "skip_thought_signature_validator";

pub(crate) struct GoogleInteractions;

impl Adapter for GoogleInteractions {
    const ID: ApiId = ApiId::GOOGLE_INTERACTIONS;
    type Wire = InteractionsWire;

    fn call(&self, r: &Request<'_>, warnings: &mut Vec<String>) -> Result<HttpCall, AiError> {
        let body = request_body(r.model, r.context, r.options, warnings);
        google_call(r, "/interactions:createPerUserQuota", &body)
    }

    fn wire(&self, _: &Model) -> InteractionsWire {
        InteractionsWire::default()
    }
}

fn request_body(
    model: &Model,
    context: &Context,
    options: &Options,
    warnings: &mut Vec<String>,
) -> Value {
    let mut steps: Vec<Value> = Vec::new();
    for message in context
        .messages
        .iter()
        .filter(|message| replayable(message))
    {
        match message {
            Message::User { content } => {
                let content: Vec<Value> = user_blocks(content, model, warnings)
                    .iter()
                    .map(|block| content_block(block))
                    .collect();
                if !content.is_empty() {
                    steps.push(json!({"type": "user_input", "content": content}));
                }
            }
            Message::Assistant(assistant) => model_steps(assistant, model, &mut steps),
            Message::ToolResult {
                call_id,
                tool,
                content,
                is_error,
            } => {
                let blocks = user_blocks(content, model, warnings);
                let texts: Vec<&str> = blocks
                    .iter()
                    .filter_map(|block| match block.as_ref() {
                        UserContent::Text { text } => Some(text.as_str()),
                        UserContent::Image { .. } => None,
                    })
                    .collect();
                let result = if texts.len() == blocks.len() {
                    json!(texts.join("\n"))
                } else {
                    blocks.iter().map(|block| content_block(block)).collect()
                };
                let mut step = json!({
                    "type": "function_result",
                    "call_id": call_id.0,
                    "name": tool,
                    "result": result,
                });
                if *is_error {
                    step["is_error"] = json!(true);
                }
                steps.push(step);
            }
        }
    }

    let mut body = json!({"model": model.id, "store": false, "stream": true, "input": steps});
    if !context.system.is_empty() {
        body["system_instruction"] = json!(context.system);
    }
    if !context.tools.is_empty() {
        body["tools"] = context
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                })
            })
            .collect();
    }
    let mut config = Map::new();
    if let Some(level) = thinking_level(model, options.thinking, warnings)
        && level != ThinkingLevel::Off
    {
        let word = model.thinking_word(level).to_lowercase();
        config.insert("thinking_level".into(), json!(word));
        config.insert("thinking_summaries".into(), json!("auto"));
    }
    if let Some(max_output) = options.max_output {
        config.insert("max_output_tokens".into(), json!(max_output));
    }
    if !options.stop.is_empty() {
        config.insert("stop_sequences".into(), json!(options.stop));
    }
    if !config.is_empty() {
        body["generation_config"] = Value::Object(config);
    }
    apply_extra(&mut body, options, &ApiId::GOOGLE_INTERACTIONS, warnings);
    body
}

fn content_block(block: &UserContent) -> Value {
    match block {
        UserContent::Text { text } => json!({"type": "text", "text": text}),
        UserContent::Image { mime_type, data } => {
            json!({"type": "image", "mime_type": mime_type, "data": data})
        }
    }
}

fn model_steps(assistant: &AssistantMessage, model: &Model, steps: &mut Vec<Value>) {
    let mut signed = false;
    for block in assistant_blocks(assistant, &model.reference(), str::to_owned) {
        match block {
            Replay::Text { text, .. } => {
                let text = json!({"type": "text", "text": text});
                match steps.last_mut() {
                    Some(last) if last["type"] == "model_output" => {
                        if let Value::Array(content) = &mut last["content"] {
                            content.push(text);
                        }
                    }
                    _ => steps.push(json!({"type": "model_output", "content": [text]})),
                }
            }
            Replay::Thinking { text, opaque } => {
                let mut step = json!({"type": "thought"});
                if let Some(signature) = opaque["signature"].as_str() {
                    signed = true;
                    step["signature"] = json!(signature);
                }
                if !text.trim().is_empty() {
                    step["summary"] = json!([{"type": "text", "text": text}]);
                }
                steps.push(step);
            }
            Replay::ToolCall { id, call, .. } => {
                // A call of the current turn needs a signed thought before it, and one made by
                // another model has none.
                if !signed {
                    steps.push(json!({"type": "thought", "signature": UNSIGNED}));
                    signed = true;
                }
                let arguments = if call.arguments.is_object() {
                    call.arguments.clone()
                } else {
                    json!({})
                };
                steps.push(json!({"type": "function_call", "id": id, "name": call.name, "arguments": arguments}));
            }
        }
    }
}

/// Reads `step.start … interaction.completed`. Block keys are the wire's step indices.
#[derive(Default)]
pub(crate) struct InteractionsWire {
    /// Signatures of open thoughts, by step index.
    signatures: BTreeMap<u64, String>,
}

impl Wire for InteractionsWire {
    fn on_event(
        &mut self,
        event: SseEvent,
        asm: &mut Assembler,
    ) -> Result<Option<Finish>, AiError> {
        if event.data.trim() == "[DONE]" {
            return Ok(None);
        }
        let value = read_json(&event)?;
        let index = value["index"].as_u64().unwrap_or_default();
        match str_at(&value, "event_type") {
            "step.start" => {
                let step = &value["step"];
                match str_at(step, "type") {
                    "thought" => {
                        asm.begin(index, BlockKind::Thinking);
                        self.signatures
                            .insert(index, str_at(step, "signature").to_owned());
                    }
                    "model_output" => asm.begin(index, BlockKind::Text),
                    "function_call" => asm.begin(
                        index,
                        BlockKind::ToolCall {
                            id: ToolCallId(str_at(step, "id").to_owned()),
                            name: str_at(step, "name").to_owned(),
                        },
                    ),
                    other => asm.warn(format!("ignored unsupported step type `{other}`")),
                }
            }
            "step.delta" => {
                let delta = &value["delta"];
                match str_at(delta, "type") {
                    "text" => asm.delta(index, str_at(delta, "text")),
                    "thought_summary" => asm.delta(index, str_at(&delta["content"], "text")),
                    "thought_signature" => self
                        .signatures
                        .entry(index)
                        .or_default()
                        .push_str(str_at(delta, "signature")),
                    "arguments_delta" => asm.delta(index, str_at(delta, "arguments")),
                    _ => {}
                }
            }
            "step.stop" => {
                if let Some(signature) = self.signatures.remove(&index) {
                    let opaque = if signature.is_empty() {
                        json!({})
                    } else {
                        json!({"signature": signature})
                    };
                    asm.set_opaque(index, opaque);
                }
                asm.end(index);
            }
            "interaction.completed" => {
                let interaction = &value["interaction"];
                asm.set_response_id(interaction["id"].as_str());
                if let Some(usage) = interaction.get("usage").filter(|usage| usage.is_object()) {
                    let count = |name: &str| usage[name].as_u64().unwrap_or_default();
                    let cached = count("total_cached_tokens");
                    let slot = asm.usage_mut();
                    slot.input = count("total_input_tokens").saturating_sub(cached);
                    slot.cache_read = cached;
                    slot.output = count("total_output_tokens") + count("total_thought_tokens");
                }
                return match str_at(interaction, "status") {
                    "completed" => Ok(Some(Finish::Stop)),
                    "requires_action" => Ok(Some(Finish::ToolUse)),
                    "incomplete" => Ok(Some(Finish::Length)),
                    status => Err(AiError::Provider {
                        message: format!("the interaction ended as {status}"),
                    }),
                };
            }
            "error" => return Err(provider_error(&value["error"])),
            _ => {}
        }
        Ok(None)
    }

    fn on_eof(&mut self, _: &mut Assembler) -> Result<Finish, AiError> {
        Err(AiError::protocol(
            "stream ended before interaction.completed",
        ))
    }
}
