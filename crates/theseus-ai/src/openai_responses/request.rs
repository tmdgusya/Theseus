//! The request body: the conversation as Responses input items.

use serde_json::{Value, json};

use crate::adapter::Request;
use crate::model::{Model, ThinkingLevel};
use crate::project::{
    Replay, assistant_blocks, normalize_tool_id, replayable, thinking_level, user_blocks,
};
use crate::types::{AssistantMessage, Context, Message, ModelRef, ToolSpec, UserContent};

const MAX_TOOL_ID: usize = 64;
const MAX_ITEM_ID: usize = 64;
const MAX_CACHE_KEY: usize = 64;
/// The API rejects a smaller output cap.
const MIN_OUTPUT: u32 = 16;

/// Where the servers of this protocol differ in the body.
pub(super) struct Dialect<'a> {
    /// What the server calls the model.
    pub model: &'a str,
    /// The `strict` of each tool. `None`: leave the field out.
    pub strict: Option<Value>,
    /// Takes `max_output_tokens`.
    pub output_cap: bool,
    /// Can be told not to think.
    pub thinking_off: bool,
}

pub(super) fn request_body(
    r: &Request<'_>,
    dialect: &Dialect<'_>,
    warnings: &mut Vec<String>,
) -> Value {
    let (model, options) = (r.model, r.options);
    let mut body = json!({
        "model": dialect.model,
        "input": input(model, r.context, warnings),
        "stream": true,
        "store": false,
    });
    if !r.context.tools.is_empty() {
        let tools = r.context.tools.iter();
        body["tools"] = tools.map(|t| tool(t, dialect.strict.as_ref())).collect();
    }
    if let Some(session) = &options.session {
        body["prompt_cache_key"] = json!(cache_key(session));
    }
    if let Some(cap) = options.max_output {
        if !dialect.output_cap {
            warnings.push("a ChatGPT sign-in takes no output cap; ignored max_output".into());
        } else {
            if cap < MIN_OUTPUT {
                warnings.push(format!("max_output {cap} is too low; used {MIN_OUTPUT}"));
            }
            body["max_output_tokens"] = json!(cap.max(MIN_OUTPUT));
        }
    }
    if !options.stop.is_empty() {
        warnings.push("the Responses API has no stop strings; ignored them".into());
    }
    // A model thinks unless told not to, and nothing is stored, so its reasoning has to come back
    // sealed or the next request cannot return it.
    if !model.thinking.is_empty() {
        body["include"] = json!(["reasoning.encrypted_content"]);
    }
    if let Some(level) = thinking_level(model, options.thinking, warnings) {
        let word = model.thinking_word(level);
        if model.compat.reasoning_effort == Some(false) {
            warnings.push(format!(
                "model {} takes no reasoning effort; left thinking level {} to it",
                model.id,
                level.as_str()
            ));
            body["reasoning"] = json!({"summary": "auto"});
        } else if level != ThinkingLevel::Off {
            body["reasoning"] = json!({"effort": word, "summary": "auto"});
        } else if dialect.thinking_off {
            let word = if word == "off" { "none" } else { word };
            body["reasoning"] = json!({"effort": word});
        } else {
            warnings.push(format!(
                "provider {} cannot turn thinking off; used the default of model {}",
                model.provider, model.id
            ));
        }
    }
    body
}

/// A session id as the cache key field takes it.
pub(super) fn cache_key(session: &str) -> String {
    session.chars().take(MAX_CACHE_KEY).collect()
}

fn tool(tool: &ToolSpec, strict: Option<&Value>) -> Value {
    let mut out = json!({
        "type": "function",
        "name": tool.name,
        "description": tool.description,
        "parameters": tool.parameters,
    });
    if let Some(strict) = strict {
        out["strict"] = strict.clone();
    }
    out
}

fn input(model: &Model, context: &Context, warnings: &mut Vec<String>) -> Vec<Value> {
    let target = model.reference();
    let mut items = Vec::new();
    if !context.system.is_empty() {
        let role = if model.thinking.is_empty() {
            "system"
        } else {
            "developer"
        };
        items.push(json!({"role": role, "content": context.system}));
    }
    for message in context.messages.iter().filter(|m| replayable(m)) {
        match message {
            Message::User { content } => {
                let content = parts(content, model, warnings);
                if !content.is_empty() {
                    items.push(json!({"role": "user", "content": content}));
                }
            }
            Message::Assistant(assistant) => replay(assistant, &target, &mut items),
            Message::ToolResult {
                call_id, content, ..
            } => items.push(json!({
                "type": "function_call_output",
                "call_id": normalize_tool_id(&call_id.0, MAX_TOOL_ID),
                "output": tool_output(content, model, warnings),
            })),
        }
    }
    items
}

fn replay(assistant: &AssistantMessage, target: &ModelRef, items: &mut Vec<Value>) {
    let start = items.len();
    let tool_id = |id: &str| normalize_tool_id(id, MAX_TOOL_ID);
    for block in assistant_blocks(assistant, target, tool_id) {
        let item = match block {
            Replay::Thinking { opaque, .. } => opaque.clone(),
            Replay::Text { text, opaque } => {
                let id = opaque.and_then(|opaque| opaque["id"].as_str());
                let mut item = json!({
                    "type": "message",
                    "role": "assistant",
                    // The field is required, but nothing is stored under it: any unique id will do.
                    "id": match id {
                        Some(id) if id.len() <= MAX_ITEM_ID => id.to_owned(),
                        _ => format!("msg_{}", items.len()),
                    },
                    "status": "completed",
                    "content": [{"type": "output_text", "text": text, "annotations": []}],
                });
                // Without it a model takes its own comments on the way for final answers.
                if let Some(phase) = opaque.and_then(|opaque| opaque.get("phase")) {
                    item["phase"] = phase.clone();
                }
                item
            }
            Replay::ToolCall { id, call, opaque } => {
                let arguments = match &call.arguments {
                    Value::String(raw) => raw.clone(),
                    arguments => arguments.to_string(),
                };
                let mut item = json!({
                    "type": "function_call",
                    "call_id": id,
                    "name": call.name,
                    "arguments": arguments,
                    "status": "completed",
                });
                // The API pairs an item id with the reasoning item before it and rejects one
                // without the other, so the id goes back only where the reasoning does.
                if let Some(opaque) = opaque {
                    item["id"] = opaque["id"].clone();
                }
                item
            }
        };
        items.push(item);
    }
    // Reasoning has to be followed by what it led to. A turn cut off by the output cap can end
    // on it.
    while items.len() > start && items.last().is_some_and(|i| i["type"] == "reasoning") {
        items.pop();
    }
}

fn tool_output(content: &[UserContent], model: &Model, warnings: &mut Vec<String>) -> Value {
    let blocks = user_blocks(content, model, warnings);
    let texts: Option<Vec<&str>> = blocks
        .iter()
        .map(|block| match block.as_ref() {
            UserContent::Text { text } => Some(text.as_str()),
            UserContent::Image { .. } => None,
        })
        .collect();
    match texts.map(|texts| texts.join("\n")) {
        Some(text) if text.trim().is_empty() => json!("(no tool output)"),
        Some(text) => json!(text),
        None => blocks.iter().map(|block| part(block)).collect(),
    }
}

fn parts(content: &[UserContent], model: &Model, warnings: &mut Vec<String>) -> Vec<Value> {
    let blocks = user_blocks(content, model, warnings);
    blocks.iter().map(|block| part(block)).collect()
}

fn part(block: &UserContent) -> Value {
    match block {
        UserContent::Text { text } => json!({"type": "input_text", "text": text}),
        UserContent::Image { mime_type, data } => json!({
            "type": "input_image",
            "detail": "auto",
            "image_url": format!("data:{mime_type};base64,{data}"),
        }),
    }
}
