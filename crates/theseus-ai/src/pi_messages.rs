//! `pi-messages`: pi's own message protocol, as the Radius gateway speaks it.
//!
//! The request is pi's transcript, where the system prompt and the tools are the first message.
//! The reply is pi's assistant-message events. The gateway fits both to the model behind it.

use serde_json::{Map, Value, json};

use crate::adapter::{Adapter, Request};
use crate::error::AiError;
use crate::event::{Assembler, BlockKind, Finish};
use crate::http::{HttpCall, SseEvent, Wire, bearer};
use crate::model::{Model, ThinkingLevel};
use crate::project::{
    Replay, apply_extra, assistant_blocks, replayable, thinking_level, user_blocks,
};
use crate::types::{
    ApiId, AssistantMessage, Context, Message, StopReason, ToolCallId, UserContent,
};

/// How pi reports a refusal. It has no code of its own, only this text.
const REFUSED: &str = "The model refused to complete the request";

pub(crate) struct PiMessages;

impl Adapter for PiMessages {
    const ID: ApiId = ApiId::PI_MESSAGES;
    type Wire = PiMessagesWire;

    fn call(&self, r: &Request<'_>, warnings: &mut Vec<String>) -> Result<HttpCall, AiError> {
        let body = request_body(r, warnings);
        HttpCall::new(r.access, "/messages", bearer, &[], &body)
    }

    fn wire(&self, _: &Model) -> PiMessagesWire {
        PiMessagesWire::default()
    }
}

fn request_body(r: &Request<'_>, warnings: &mut Vec<String>) -> Value {
    let (model, options) = (r.model, r.options);
    let mut sent = json!({});
    if let Some(max_output) = options.max_output {
        sent["maxTokens"] = json!(max_output);
    }
    // The gateway knows each provider's words, so the level goes by pi's name, which is ours too.
    // Leaving it out is how pi says off.
    match thinking_level(model, options.thinking, warnings) {
        None | Some(ThinkingLevel::Off) => {}
        Some(level) => sent["reasoning"] = json!(level.as_str()),
    }
    if let Some(session) = &options.session {
        sent["sessionId"] = json!(session);
    }
    if !options.stop.is_empty() {
        warnings.push("pi-messages takes no stop strings; ignored them".into());
    }
    let mut body = json!({
        "model": model.id,
        "context": {"messages": messages(r.context, model, warnings)},
        "options": sent,
    });
    apply_extra(&mut body, options, &ApiId::PI_MESSAGES, warnings);
    body
}

/// pi stamps every message with a time. Theseus keeps none, and a made-up one would change the
/// request each turn, so all are zero, as pi's own system message is.
fn messages(context: &Context, model: &Model, warnings: &mut Vec<String>) -> Vec<Value> {
    let mut out = Vec::new();
    if !context.system.is_empty() || !context.tools.is_empty() {
        let mut system = json!({"role": "system", "content": context.system, "timestamp": 0});
        if !context.tools.is_empty() {
            system["toolsAdded"] = json!(context.tools);
        }
        out.push(system);
    }
    for message in context.messages.iter().filter(|m| replayable(m)) {
        out.push(match message {
            Message::User { content } => json!({
                "role": "user",
                "content": content_blocks(content, model, warnings),
                "timestamp": 0,
            }),
            Message::Assistant(assistant) => assistant_message(assistant, model),
            Message::ToolResult {
                call_id,
                tool,
                content,
                is_error,
            } => json!({
                "role": "toolResult",
                "toolCallId": call_id.0,
                "toolName": tool,
                "content": content_blocks(content, model, warnings),
                "isError": is_error,
                "timestamp": 0,
            }),
        });
    }
    out
}

/// The message names the model that made it, and the gateway fits ids and thinking by that.
fn assistant_message(message: &AssistantMessage, model: &Model) -> Value {
    let content: Vec<Value> = assistant_blocks(message, &model.reference(), str::to_owned)
        .into_iter()
        .map(|block| match block {
            Replay::Text { text, opaque } => with(
                json!({"type": "text", "text": text}),
                opaque.unwrap_or(&Value::Null),
            ),
            Replay::Thinking { text, opaque } => {
                with(json!({"type": "thinking", "thinking": text}), opaque)
            }
            Replay::ToolCall { id, call, opaque } => {
                let arguments = if call.arguments.is_object() {
                    call.arguments.clone()
                } else {
                    json!({})
                };
                let block = json!({"type": "toolCall", "id": id, "name": call.name, "arguments": arguments});
                with(block, opaque.unwrap_or(&Value::Null))
            }
        })
        .collect();
    let usage = &message.usage;
    let mut out = json!({
        "role": "assistant",
        "content": content,
        "api": message.model.api,
        "provider": message.model.provider,
        "model": message.model.id,
        "usage": {
            "input": usage.input,
            "output": usage.output,
            "cacheRead": usage.cache_read,
            "cacheWrite": usage.cache_write,
            "totalTokens": usage.input + usage.output + usage.cache_read + usage.cache_write,
            "cost": {
                "input": usage.cost.input,
                "output": usage.cost.output,
                "cacheRead": usage.cost.cache_read,
                "cacheWrite": usage.cost.cache_write,
                "total": usage.cost.total,
            },
        },
        "stopReason": match message.stop_reason {
            StopReason::Length => "length",
            StopReason::ToolUse => "toolUse",
            StopReason::Stop | StopReason::Failed(_) => "stop",
        },
        "timestamp": 0,
    });
    if let Some(id) = &message.response_id {
        out["responseId"] = json!(id);
    }
    out
}

/// `block` with the fields of `extra`, if it is an object.
fn with(mut block: Value, extra: &Value) -> Value {
    for (name, value) in extra.as_object().into_iter().flatten() {
        block[name] = value.clone();
    }
    block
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
                json!({"type": "image", "data": data, "mimeType": mime_type})
            }
        })
        .collect()
}

/// Reads `start … done | error`. Block keys are the wire's content indices.
#[derive(Default)]
pub(crate) struct PiMessagesWire {
    /// The blocks begun so far, and whether each has had a delta.
    streamed: Vec<bool>,
}

impl PiMessagesWire {
    /// The content index of a block event: the next one for a start, one already begun otherwise.
    fn index(&mut self, kind: &str, event: &Value) -> Result<u64, AiError> {
        let begun = self.streamed.len() as u64;
        let index = event["contentIndex"].as_u64();
        if kind.ends_with("_start") && index == Some(begun) {
            self.streamed.push(false);
            return Ok(begun);
        }
        index
            .filter(|&index| index < begun && !kind.ends_with("_start"))
            .ok_or_else(|| {
                let index = &event["contentIndex"];
                AiError::protocol(format!("bad contentIndex {index} in {kind}"))
            })
    }

    /// An end event repeats the whole text, and may carry some no delta did.
    fn complete(index: u64, whole: &Value, asm: &mut Assembler) {
        let Some(whole) = whole.as_str() else {
            return;
        };
        match whole.strip_prefix(asm.text_of(index)) {
            Some(rest) => asm.delta(index, rest),
            None => asm.warn(
                "the gateway changed a block after streaming it; kept what came first".into(),
            ),
        }
    }
}

/// The fields of `value` the same model needs back.
fn kept(value: &Value, names: &[(&str, &str)]) -> Value {
    names
        .iter()
        .filter_map(|(theirs, stored)| {
            let field = value.get(theirs).filter(|field| !field.is_null())?;
            Some(((*stored).to_owned(), field.clone()))
        })
        .collect::<Map<_, _>>()
        .into()
}

fn read_usage(usage: &Value, asm: &mut Assembler) {
    let count = |name: &str| usage[name].as_u64().unwrap_or_default();
    let slot = asm.usage_mut();
    slot.input = count("input");
    slot.output = count("output");
    slot.cache_read = count("cacheRead");
    slot.cache_write = count("cacheWrite");
}

impl Wire for PiMessagesWire {
    fn on_event(
        &mut self,
        event: SseEvent,
        asm: &mut Assembler,
    ) -> Result<Option<Finish>, AiError> {
        let data = event.data.trim();
        if data.is_empty() || data == "[DONE]" {
            return Ok(None);
        }
        let value: Value = serde_json::from_str(data)
            .map_err(|e| AiError::protocol(format!("unreadable event: {e}")))?;
        let kind = value["type"].as_str().unwrap_or_default();
        let of_a_block = ["_start", "_delta", "_end"]
            .iter()
            .any(|step| kind.ends_with(step));
        let index = if of_a_block {
            self.index(kind, &value)?
        } else {
            0
        };
        let text = |name: &str| value[name].as_str().unwrap_or_default();
        match kind {
            "text_start" => asm.begin(index, BlockKind::Text),
            "thinking_start" => asm.begin(index, BlockKind::Thinking),
            "toolcall_start" => asm.begin(
                index,
                BlockKind::ToolCall {
                    id: ToolCallId(text("id").to_owned()),
                    name: text("toolName").to_owned(),
                },
            ),
            "text_delta" | "thinking_delta" | "toolcall_delta" => {
                self.streamed[index as usize] = true;
                asm.delta(index, text("delta"));
            }
            "text_end" => {
                Self::complete(index, &value["content"], asm);
                if value["contentSignature"].is_string() {
                    asm.set_opaque(index, json!({"textSignature": value["contentSignature"]}));
                }
                asm.end(index);
            }
            "thinking_end" => {
                Self::complete(index, &value["content"], asm);
                // Kept even when empty: it marks the block as pi's, to be sent back as thinking.
                let fields = [
                    ("contentSignature", "thinkingSignature"),
                    ("redacted", "redacted"),
                ];
                asm.set_opaque(index, kept(&value, &fields));
                asm.end(index);
            }
            "toolcall_end" => {
                let call = &value["toolCall"];
                if !self.streamed[index as usize] && call["arguments"].is_object() {
                    asm.delta(index, &call["arguments"].to_string());
                }
                let fields = ["thoughtSignature", "namespace"].map(|name| (name, name));
                let opaque = kept(call, &fields);
                if opaque != json!({}) {
                    asm.set_opaque(index, opaque);
                }
                asm.end(index);
            }
            "done" => {
                read_usage(&value["usage"], asm);
                asm.set_response_id(value["responseId"].as_str());
                return match text("reason") {
                    "stop" => Ok(Some(Finish::Stop)),
                    "length" => Ok(Some(Finish::Length)),
                    "toolUse" => Ok(Some(Finish::ToolUse)),
                    other => Err(AiError::protocol(format!("unknown done reason `{other}`"))),
                };
            }
            "error" => {
                read_usage(&value["usage"], asm);
                asm.set_response_id(value["responseId"].as_str());
                return match value["errorMessage"].as_str() {
                    Some(REFUSED) => Ok(Some(Finish::Refusal)),
                    message => Err(AiError::Provider {
                        message: message.unwrap_or("the gateway gave no reason").to_owned(),
                    }),
                };
            }
            _ => {}
        }
        Ok(None)
    }

    fn on_eof(&mut self, _: &mut Assembler) -> Result<Finish, AiError> {
        Err(AiError::protocol("stream ended before done or error"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Options;
    use crate::auth::Keyring;
    use crate::catalog::Catalog;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn every_bundled_model_builds_a_call_at_every_level() {
        let catalog = Catalog::load("").unwrap();
        let keyring = Keyring::with_env(|name| (name == "RADIUS_API_KEY").then(|| "key".into()));
        let context = Context {
            messages: vec![Message::user("hi")],
            ..Context::default()
        };
        let mut count = 0;
        for model in catalog
            .models()
            .filter(|model| model.api == ApiId::PI_MESSAGES)
        {
            count += 1;
            let access = keyring
                .access(model, &CancellationToken::new())
                .await
                .unwrap();
            let levels = model.thinking.iter().copied().map(Some);
            for thinking in std::iter::once(None).chain(levels) {
                let options = Options {
                    thinking,
                    ..Options::default()
                };
                let request = Request {
                    model,
                    access: &access,
                    context: &context,
                    options: &options,
                };
                let mut warnings = Vec::new();
                let call = PiMessages.call(&request, &mut warnings).unwrap();
                let body: Value = serde_json::from_slice(&call.body).unwrap();
                assert_eq!(call.url, "https://radius.pi.dev/v1/messages");
                let expected = thinking
                    .filter(|&level| level != ThinkingLevel::Off)
                    .map(|level| json!(level.as_str()));
                assert_eq!(body["options"].get("reasoning"), expected.as_ref());
                assert!(warnings.is_empty());
            }
        }
        assert_eq!(count, 41);
    }
}
