//! The reply: output items, each added, streamed and done, then the finished response.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::error::AiError;
use crate::event::{Assembler, BlockKind, Finish};
use crate::http::{SseEvent, Wire};
use crate::types::ToolCallId;

enum Item {
    Text,
    /// `gap`: a summary part ended, so the next one starts a new paragraph.
    Thinking {
        gap: bool,
    },
    /// The arguments streamed so far.
    Call {
        name: String,
        args: String,
    },
}

/// Reads `response.created … response.completed`.
#[derive(Default)]
pub(crate) struct ResponsesWire {
    /// Items not done yet, with their block keys, by `output_index`.
    open: BTreeMap<u64, (u64, Item)>,
    /// Blocks have keys of their own: a server that leaves `output_index` out reuses 0.
    next_key: u64,
    /// Reasoning items that came without their encrypted content, by block key.
    unsealed: Vec<(u64, Value)>,
    refused: bool,
}

impl ResponsesWire {
    fn add(&mut self, at: u64, item: &Value, asm: &mut Assembler) -> Result<(), AiError> {
        let (kind, block) = match str_at(item, "type") {
            "message" => (Item::Text, BlockKind::Text),
            "reasoning" => (Item::Thinking { gap: false }, BlockKind::Thinking),
            "function_call" => {
                let name = str_at(item, "name").to_owned();
                let id = ToolCallId(str_at(item, "call_id").to_owned());
                let call = Item::Call {
                    name: name.clone(),
                    args: String::new(),
                };
                (call, BlockKind::ToolCall { id, name })
            }
            other => {
                asm.warn(format!("ignored unsupported output item type `{other}`"));
                return Ok(());
            }
        };
        if self.open.contains_key(&at) {
            return Err(AiError::protocol(format!(
                "two output items are open at index {at}"
            )));
        }
        let key = self.next_key;
        self.next_key += 1;
        asm.begin(key, block);
        self.open.insert(at, (key, kind));
        self.arguments(at, str_at(item, "arguments"), asm);
        Ok(())
    }

    fn thinking(&mut self, at: u64, delta: &str, asm: &mut Assembler) {
        if let Some((key, Item::Thinking { gap })) = self.open.get_mut(&at) {
            if std::mem::take(gap) {
                asm.delta(*key, "\n\n");
            }
            asm.delta(*key, delta);
        }
    }

    fn text(&mut self, at: u64, delta: &str, asm: &mut Assembler) {
        if let Some((key, Item::Text)) = self.open.get(&at) {
            asm.delta(*key, delta);
        }
    }

    fn arguments(&mut self, at: u64, delta: &str, asm: &mut Assembler) {
        if let Some((key, Item::Call { args, .. })) = self.open.get_mut(&at) {
            args.push_str(delta);
            asm.delta(*key, delta);
        }
    }

    /// The server repeats the finished arguments. Whatever part did not stream is added.
    fn all_arguments(&mut self, at: u64, full: &str, asm: &mut Assembler) -> Result<(), AiError> {
        let Some((_, Item::Call { name, args })) = self.open.get(&at) else {
            return Ok(());
        };
        if let Some(rest) = full.strip_prefix(args.as_str()) {
            self.arguments(at, rest, asm);
        } else if !full.is_empty() && !same_json(full, args) {
            return Err(AiError::protocol(format!(
                "the finished arguments of tool call `{name}` are not the ones streamed"
            )));
        }
        Ok(())
    }

    fn done(&mut self, at: u64, item: &Value, asm: &mut Assembler) -> Result<(), AiError> {
        if !self.open.contains_key(&at) {
            self.add(at, item, asm)?;
        }
        self.all_arguments(at, str_at(item, "arguments"), asm)?;
        let Some((key, kind)) = self.open.remove(&at) else {
            return Ok(());
        };
        match kind {
            Item::Text => {
                let refusals = joined(&item["content"], "refusal", "");
                self.refused |= !refusals.is_empty();
                rest(
                    asm,
                    key,
                    &(joined(&item["content"], "text", "") + &refusals),
                );
                let mut opaque = json!({"id": item["id"]});
                if item["phase"].is_string() {
                    opaque["phase"] = item["phase"].clone();
                }
                asm.set_opaque(key, opaque);
            }
            Item::Thinking { .. } => {
                let summary = joined(&item["summary"], "text", "\n\n");
                rest(asm, key, &summary);
                if summary.is_empty() {
                    rest(asm, key, &joined(&item["content"], "text", "\n\n"));
                }
                asm.set_opaque(key, item.clone());
                if !item["encrypted_content"].is_string() {
                    // Azure may send it only with the finished response, so the block stays open.
                    self.unsealed.push((key, item.clone()));
                    return Ok(());
                }
            }
            Item::Call { .. } => {
                if let Some(id) = item["id"].as_str().filter(|id| id.starts_with("fc_")) {
                    asm.set_opaque(key, json!({"id": id}));
                }
            }
        }
        asm.end(key);
        Ok(())
    }

    fn finish(&mut self, event: &Value, asm: &mut Assembler) -> Result<Finish, AiError> {
        let response = &event["response"];
        asm.set_response_id(response["id"].as_str());
        read_usage(asm, &response["usage"]);
        for (key, mut item) in std::mem::take(&mut self.unsealed) {
            let output = response["output"].as_array().into_iter().flatten();
            let sealed = output
                .filter(|other| other["type"] == "reasoning" && other["id"] == item["id"])
                .find_map(|other| other["encrypted_content"].as_str());
            if let Some(sealed) = sealed {
                item["encrypted_content"] = json!(sealed);
                asm.set_opaque(key, item);
            }
            asm.end(key);
        }
        let status = match response["status"].as_str() {
            Some(status) => status,
            None if event["type"] == "response.incomplete" => "incomplete",
            None => "completed",
        };
        let finish = match status {
            "completed" | "in_progress" | "queued" => Finish::Stop,
            "incomplete" => match str_at(&response["incomplete_details"], "reason") {
                "max_output_tokens" => Finish::Length,
                "content_filter" => Finish::Refusal,
                _ => return Err(failure(response)),
            },
            "failed" | "cancelled" => return Err(failure(response)),
            other => {
                asm.warn(format!("unknown status `{other}` read as a normal stop"));
                Finish::Stop
            }
        };
        if self.refused {
            return Ok(Finish::Refusal);
        }
        // Its arguments may be cut off, and the caller runs every call of a finished turn.
        let mut open = self.open.values();
        if finish == Finish::Stop
            && let Some(name) = open.find_map(|(_, item)| match item {
                Item::Call { name, .. } => Some(name),
                Item::Text | Item::Thinking { .. } => None,
            })
        {
            return Err(AiError::protocol(format!(
                "the response completed with an unfinished tool call `{name}`"
            )));
        }
        Ok(finish)
    }
}

impl Wire for ResponsesWire {
    fn on_event(
        &mut self,
        event: SseEvent,
        asm: &mut Assembler,
    ) -> Result<Option<Finish>, AiError> {
        let data = event.data.trim();
        // The end marker of the older protocol, which some servers send here too.
        if data.is_empty() || data == "[DONE]" {
            return Ok(None);
        }
        let value: Value = serde_json::from_str(data)
            .map_err(|e| AiError::protocol(format!("unreadable event: {e}")))?;
        let at = value["output_index"].as_u64().unwrap_or_default();
        let delta = str_at(&value, "delta");
        match str_at(&value, "type") {
            "response.created" => asm.set_response_id(value["response"]["id"].as_str()),
            "response.output_item.added" => self.add(at, &value["item"], asm)?,
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                self.thinking(at, delta, asm);
            }
            "response.reasoning_summary_part.done" => {
                if let Some((_, Item::Thinking { gap })) = self.open.get_mut(&at) {
                    *gap = true;
                }
            }
            "response.output_text.delta" => self.text(at, delta, asm),
            "response.refusal.delta" => {
                self.refused = true;
                self.text(at, delta, asm);
            }
            "response.function_call_arguments.delta" => self.arguments(at, delta, asm),
            "response.function_call_arguments.done" => {
                self.all_arguments(at, str_at(&value, "arguments"), asm)?;
            }
            "response.output_item.done" => self.done(at, &value["item"], asm)?,
            // The ChatGPT backend also calls it `done`.
            "response.completed" | "response.done" | "response.incomplete" => {
                return self.finish(&value, asm).map(Some);
            }
            "response.failed" => return Err(failure(&value["response"])),
            "error" => return Err(failure(&value)),
            _ => {}
        }
        Ok(None)
    }

    fn on_eof(&mut self, _: &mut Assembler) -> Result<Finish, AiError> {
        Err(AiError::protocol("stream ended before response.completed"))
    }
}

fn str_at<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn same_json(a: &str, b: &str) -> bool {
    let parse = |text| serde_json::from_str::<Value>(text);
    matches!((parse(a), parse(b)), (Ok(a), Ok(b)) if a == b)
}

/// The `field` of each part that has one.
fn joined(parts: &Value, field: &str, separator: &str) -> String {
    let parts = parts.as_array().into_iter().flatten();
    let texts: Vec<&str> = parts.filter_map(|part| part[field].as_str()).collect();
    texts.join(separator)
}

/// Adds what did not stream of a block's finished text.
fn rest(asm: &mut Assembler, key: u64, full: &str) {
    if let Some(rest) = full.strip_prefix(asm.text_of(key)) {
        let rest = rest.to_owned();
        asm.delta(key, &rest);
    }
}

fn read_usage(asm: &mut Assembler, usage: &Value) {
    let details = &usage["input_tokens_details"];
    let count = |value: &Value| value.as_u64().unwrap_or_default();
    let slot = asm.usage_mut();
    slot.cache_read = count(&details["cached_tokens"]);
    slot.cache_write = count(&details["cache_write_tokens"]);
    // The total counts both.
    slot.input = count(&usage["input_tokens"]).saturating_sub(slot.cache_read + slot.cache_write);
    slot.output = count(&usage["output_tokens"]);
}

/// What the provider said went wrong, in an `error` event or a failed response.
fn failure(value: &Value) -> AiError {
    let error = match &value["error"] {
        nested @ Value::Object(_) => nested,
        _ => value,
    };
    let message = match (error["code"].as_str(), error["message"].as_str()) {
        (Some(code), Some(message)) => format!("{code}: {message}"),
        (Some(text), None) | (None, Some(text)) => text.to_owned(),
        (None, None) => match value["incomplete_details"]["reason"].as_str() {
            Some(reason) => format!("the response is incomplete: {reason}"),
            None => "the response failed without a reason".to_owned(),
        },
    };
    AiError::Provider { message }
}
