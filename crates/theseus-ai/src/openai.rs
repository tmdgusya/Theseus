//! `openai-completions`: Chat Completions with server-sent events. Covers OpenAI and the
//! many servers that speak the same protocol (OpenRouter, Ollama, vLLM, llama.cpp, ...).

use serde_json::{Value, json};

use crate::adapter::{Adapter, Request};
use crate::api::Options;
use crate::azure;
use crate::error::AiError;
use crate::event::{Assembler, BlockKind, Finish};
use crate::headers;
use crate::http::{HttpCall, SseEvent, Wire, bearer};
use crate::model::{Model, SessionFormat, ThinkingFormat, ThinkingLevel};
use crate::project::{
    IMAGE_OMITTED, Replay, apply_extra, assistant_blocks, normalize_tool_id, replayable,
    thinking_budget, thinking_level, user_blocks,
};
use crate::types::{ApiId, Context, Message, ToolCallId, UserContent};

const MAX_TOOL_ID: usize = 40;
/// Fields compatible servers stream reasoning in, in the order they are checked.
const REASONING_FIELDS: [&str; 3] = ["reasoning_content", "reasoning", "reasoning_text"];

pub(crate) struct OpenAiCompletions;

impl Adapter for OpenAiCompletions {
    const ID: ApiId = ApiId::OPENAI_COMPLETIONS;
    type Wire = CompletionsWire;

    fn call(&self, r: &Request<'_>, warnings: &mut Vec<String>) -> Result<HttpCall, AiError> {
        let mut body = request_body(r.model, r.context, r.options, warnings);
        if let Some(name) = azure::deployment(r.access, &r.model.id) {
            body["model"] = json!(name);
        }
        let mut defaults = headers::session(r.model, r.options, SessionFormat::OpenAi);
        defaults.extend(headers::copilot(r.model, r.context));
        HttpCall::new(
            r.access,
            "/chat/completions",
            headers::key(r.model, bearer),
            &defaults,
            &body,
        )
    }

    fn wire(&self, _: &Model) -> CompletionsWire {
        CompletionsWire::default()
    }
}

fn request_body(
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
                        Replay::Text { text: chunk, .. } => texts.push(chunk.into_owned()),
                        Replay::Thinking {
                            text: thought,
                            opaque,
                        } => {
                            for key in ["reasoning_details", "reasoning_opaque"] {
                                if let Some(value) = opaque.get(key) {
                                    out[key] = value.clone();
                                }
                            }
                            if let Some(field) = opaque["field"].as_str() {
                                // OpenCode Go streams one name and wants the other back.
                                let field = match field {
                                    "reasoning" if model.provider.0 == "opencode-go" => {
                                        "reasoning_content"
                                    }
                                    field => field,
                                };
                                let field_text =
                                    out[field].as_str().unwrap_or_default().to_owned() + thought;
                                out[field] = json!(field_text);
                            }
                        }
                        Replay::ToolCall { id, call, .. } => {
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
                // The details carry the text already.
                if let Some(out) = out.as_object_mut()
                    && out.contains_key("reasoning_details")
                {
                    out.retain(|key, _| !REASONING_FIELDS.contains(&key.as_str()));
                }
                let compat = &model.compat;
                if compat.requires_reasoning_content
                    && !model.thinking.is_empty()
                    && out["reasoning_content"].is_null()
                {
                    out["reasoning_content"] = json!("");
                }
                out["content"] = if text.is_empty() && !compat.requires_assistant_content {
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
        if model.compat.zai_tool_stream {
            body["tool_stream"] = json!(true);
        }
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
        set_thinking(&mut body, model, level, options.max_output, warnings);
    }
    if model.compat.cache_control && options.session.is_some() {
        mark_cache(&mut body);
    }
    apply_extra(&mut body, options, &ApiId::OPENAI_COMPLETIONS, warnings);
    body
}

/// Anthropic's cache marks, which OpenRouter passes on: the system prompt, the last tool, and the
/// last message with text.
fn mark_cache(body: &mut Value) {
    fn mark(message: &mut Value) -> bool {
        let text = |text: &str| json!({"type": "text", "text": text, "cache_control": {"type": "ephemeral"}});
        match &mut message["content"] {
            Value::String(content) if !content.is_empty() => {
                message["content"] = json!([text(content)]);
                true
            }
            Value::Array(parts) => match parts.iter_mut().rfind(|part| part["type"] == "text") {
                Some(part) => {
                    part["cache_control"] = json!({"type": "ephemeral"});
                    true
                }
                None => false,
            },
            _ => false,
        }
    }
    if let Some(messages) = body["messages"].as_array_mut() {
        let system = usize::from(messages.first().is_some_and(|m| m["role"] == "system"));
        let (system, rest) = messages.split_at_mut(system);
        system.iter_mut().for_each(|message| {
            mark(message);
        });
        rest.iter_mut().rev().any(mark);
    }
    if let Some(tool) = body["tools"]
        .as_array_mut()
        .and_then(|tools| tools.last_mut())
    {
        tool["cache_control"] = json!({"type": "ephemeral"});
    }
}

/// Thinking on or off, and how much, in the host's dialect.
fn set_thinking(
    body: &mut Value,
    model: &Model,
    level: ThinkingLevel,
    max_output: Option<u32>,
    warnings: &mut Vec<String>,
) {
    let compat = &model.compat;
    let on = level != ThinkingLevel::Off;
    let word = model.thinking_word(level);
    let switch = |on: bool| if on { "enabled" } else { "disabled" };
    // With one level besides off, on says it all.
    let depths = model.thinking.iter().filter(|l| **l != ThinkingLevel::Off);
    let mut depth_sent = !on || depths.count() < 2;
    let format = compat.thinking_format.unwrap_or(ThinkingFormat::OpenAi);
    match format {
        ThinkingFormat::OpenRouter => {
            body["reasoning"] = json!({"effort": if on { word } else { off_word(model) }});
            depth_sent = true;
        }
        ThinkingFormat::Zai if on => {
            body["thinking"] = json!({"type": "enabled", "clear_thinking": false})
        }
        ThinkingFormat::Zai | ThinkingFormat::DeepSeek => {
            body["thinking"] = json!({"type": switch(on)})
        }
        ThinkingFormat::Qwen => body["enable_thinking"] = json!(on),
        ThinkingFormat::Together => body["reasoning"] = json!({"enabled": on}),
        ThinkingFormat::Baseten => {
            if let Some(args) = &compat.chat_template_args {
                body["chat_template_args"] = template_args(args, on);
            }
        }
        ThinkingFormat::OpenAi
        | ThinkingFormat::Adaptive
        | ThinkingFormat::Budget
        | ThinkingFormat::Level => {}
    }
    // These hosts have a switch of their own; the others are switched off by an effort.
    let switched = matches!(
        format,
        ThinkingFormat::OpenRouter
            | ThinkingFormat::Zai
            | ThinkingFormat::DeepSeek
            | ThinkingFormat::Qwen
            | ThinkingFormat::Together
    );
    if compat.reasoning_effort.unwrap_or(true) && format != ThinkingFormat::OpenRouter {
        if on {
            body["reasoning_effort"] = json!(word);
            depth_sent = true;
        } else if !switched {
            body["reasoning_effort"] = json!(off_word(model));
        }
    }
    if let Some(field) = &compat.thinking_budget_field
        && on
    {
        // Thinking and the answer share the cap, so leave the answer some room.
        let room = max_output.unwrap_or(model.max_output).saturating_sub(1024);
        let budget = thinking_budget(level).min(room);
        if budget > 0 {
            body[field] = json!(budget);
            depth_sent = true;
        }
    }
    if !depth_sent {
        warnings.push(format!(
            "model {} takes no thinking depth; {} was not sent",
            model.id,
            level.as_str()
        ));
    }
}

fn off_word(model: &Model) -> &str {
    match model.thinking_word(ThinkingLevel::Off) {
        "off" => "none",
        word => word,
    }
}

/// `args` with `{"$var": "thinking.enabled"}` filled in.
fn template_args(args: &Value, on: bool) -> Value {
    match args {
        Value::Object(map) if map.get("$var").is_some_and(|v| v == "thinking.enabled") => json!(on),
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| (key.clone(), template_args(value, on)))
            .collect(),
        other => other.clone(),
    }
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
    Thinking(Option<&'static str>),
    Tool(u64),
}

/// Reads chunks until `[DONE]`. The protocol has no block boundaries, so a block closes
/// when the next delta is of another kind (or another tool call).
#[derive(Default)]
pub(crate) struct CompletionsWire {
    current: Option<(Slot, u64)>,
    next_key: u64,
    finish: Option<Finish>,
    refused: bool,
    /// The field the reasoning text came in.
    field: Option<&'static str>,
    /// OpenRouter's structured reasoning, wanted back whole.
    details: Vec<Value>,
    /// Copilot's sealed reasoning state.
    sealed: Option<String>,
    thought: bool,
}

impl CompletionsWire {
    /// Reasoning data came without text: it still needs a thinking block to live in.
    fn ensure_thought(&mut self, asm: &mut Assembler) {
        if !self.thought {
            self.thought = true;
            self.switch(asm, Slot::Thinking(None), || BlockKind::Thinking);
        }
    }

    /// Consecutive pieces of one entry are joined; encrypted entries stay whole.
    fn add_detail(&mut self, detail: &Value) {
        let text_key = match detail["type"].as_str() {
            Some("reasoning.text") => "text",
            Some("reasoning.summary") => "summary",
            _ => return self.details.push(detail.clone()),
        };
        let same = |last: &Value| {
            last["type"] == detail["type"]
                && (last["index"] == detail["index"]
                    || last["index"].is_null()
                    || detail["index"].is_null())
        };
        match self.details.last_mut().filter(|last| same(last)) {
            Some(last) => {
                let joined = last[text_key].as_str().unwrap_or_default().to_owned()
                    + detail[text_key].as_str().unwrap_or_default();
                last[text_key] = json!(joined);
                for key in ["id", "format", "index", "signature"] {
                    if last[key].is_null() && !detail[key].is_null() {
                        last[key] = detail[key].clone();
                    }
                }
            }
            None => self.details.push(detail.clone()),
        }
    }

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
            if let Slot::Thinking(Some(field)) = slot {
                asm.set_opaque(key, json!({"field": field}));
            }
            asm.end(key);
        }
    }

    fn finish(&mut self, asm: &mut Assembler) -> Finish {
        self.close(asm);
        let mut replay = json!({});
        if let Some(field) = self.field {
            replay["field"] = json!(field);
        }
        if !self.details.is_empty() {
            replay["reasoning_details"] = Value::Array(std::mem::take(&mut self.details));
        }
        if let Some(sealed) = self.sealed.take() {
            replay["reasoning_opaque"] = json!(sealed);
        }
        if replay.get("reasoning_details").is_some() || replay.get("reasoning_opaque").is_some() {
            asm.set_last_thinking_opaque(replay);
        }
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
        // Moonshot reports usage on the choice.
        let usage = [&chunk["usage"], &chunk["choices"][0]["usage"]];
        if let Some(usage) = usage.into_iter().find(|usage| usage.is_object()) {
            let prompt = usage["prompt_tokens"].as_u64().unwrap_or_default();
            let details = &usage["prompt_tokens_details"];
            // OpenAI, DeepSeek and Kimi each have their own place for cache hits.
            let cached = [
                &details["cached_tokens"],
                &usage["prompt_cache_hit_tokens"],
                &usage["cached_tokens"],
            ]
            .into_iter()
            .find_map(Value::as_u64)
            .unwrap_or_default();
            let written = details["cache_write_tokens"].as_u64().unwrap_or_default();
            let slot = asm.usage_mut();
            slot.input = prompt.saturating_sub(cached + written);
            slot.cache_read = cached;
            slot.cache_write = written;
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
            self.thought = true;
            self.field = Some(field);
            let key = self.switch(asm, Slot::Thinking(Some(field)), || BlockKind::Thinking);
            asm.delta(key, text);
        }
        if let Some(sealed) = delta["reasoning_opaque"].as_str().filter(|s| !s.is_empty()) {
            self.ensure_thought(asm);
            self.sealed = Some(sealed.to_owned());
        }
        for detail in delta["reasoning_details"].as_array().into_iter().flatten() {
            self.ensure_thought(asm);
            self.add_detail(detail);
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
                "stop" | "end" => Finish::Stop,
                "length" => Finish::Length,
                "tool_calls" | "function_call" => Finish::ToolUse,
                "content_filter" => Finish::Refusal,
                "error" | "network_error" => {
                    return Err(AiError::Provider {
                        message: format!("the provider ended the turn with {reason}"),
                    });
                }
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
    use crate::catalog::Catalog;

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

    /// The body fields that carry a thinking level, for a bundled model.
    fn thinking_fields(name: &str, level: ThinkingLevel) -> (Value, usize) {
        let catalog = Catalog::load("").unwrap();
        let model = catalog.resolve(name).unwrap();
        let options = Options {
            thinking: Some(level),
            ..Options::default()
        };
        let mut warnings = Vec::new();
        let mut body = request_body(model, &Context::default(), &options, &mut warnings);
        let plain = ["model", "messages", "stream", "stream_options"];
        body.as_object_mut()
            .unwrap()
            .retain(|key, _| !plain.contains(&key.as_str()));
        (body, warnings.len())
    }

    /// The first bundled model of `provider` that can think at high, and can be told not to where
    /// the provider has one.
    fn thinker(provider: &str) -> String {
        let catalog = Catalog::load("").unwrap();
        let model = catalog
            .models()
            .filter(|m| {
                m.provider.0 == provider
                    && m.api == ApiId::OPENAI_COMPLETIONS
                    && m.thinking.contains(&ThinkingLevel::High)
            })
            .min_by_key(|m| !m.thinking.contains(&ThinkingLevel::Off))
            .unwrap_or_else(|| panic!("{provider} has no such model"));
        format!("{provider}/{}", model.id)
    }

    #[test]
    fn every_dialect_switches_thinking_its_own_way() {
        use ThinkingLevel::{High, Off};
        for provider in [
            "zai",
            "deepseek",
            "openrouter",
            "together",
            "qwen-token-plan",
        ] {
            let name = thinker(provider);
            let (on, on_warnings) = thinking_fields(&name, High);
            assert_eq!(on_warnings, 0, "{name}: {on}");
            let expected = match provider {
                "zai" => (
                    "thinking",
                    json!({"type": "enabled", "clear_thinking": false}),
                    json!({"type": "disabled"}),
                ),
                "deepseek" => (
                    "thinking",
                    json!({"type": "enabled"}),
                    json!({"type": "disabled"}),
                ),
                "openrouter" => (
                    "reasoning",
                    json!({"effort": "high"}),
                    json!({"effort": "none"}),
                ),
                "together" => (
                    "reasoning",
                    json!({"enabled": true}),
                    json!({"enabled": false}),
                ),
                _ => ("enable_thinking", json!(true), json!(false)),
            };
            assert_eq!(on[expected.0], expected.1, "{name}");
            // GLM cannot be told not to think.
            if provider != "zai" {
                let (off, warnings) = thinking_fields(&name, Off);
                assert_eq!((&off[expected.0], warnings), (&expected.2, 0), "{name}");
                assert_eq!(off.get("reasoning_effort"), None, "{name}");
            }
        }
    }

    #[test]
    fn a_template_argument_follows_the_switch() {
        let args = json!({"enable_thinking": {"$var": "thinking.enabled"}, "keep": 1});
        assert_eq!(
            template_args(&args, true),
            json!({"enable_thinking": true, "keep": 1})
        );
        assert_eq!(
            template_args(&args, false),
            json!({"enable_thinking": false, "keep": 1})
        );
    }
}
