//! The unified stream event and the one assembler every adapter emits through.

use std::pin::Pin;

use futures_core::Stream;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use crate::error::AiError;
use crate::json::parse_partial;
use crate::model::Model;
use crate::types::{
    AssistantContent, AssistantMessage, Pricing, StopReason, ToolCall, ToolCallId, Usage,
};

/// One step of a streamed assistant turn.
///
/// Order: `Start`, then block events, then exactly one of `Done` or `Error`. A request that
/// fails before the provider accepts it yields a single `Error`. `index` is the block's
/// position in the final message's `content` and joins start, delta and end events.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    Start,
    TextStart {
        index: usize,
    },
    TextDelta {
        index: usize,
        delta: String,
    },
    TextEnd {
        index: usize,
        text: String,
    },
    ThinkingStart {
        index: usize,
    },
    ThinkingDelta {
        index: usize,
        delta: String,
    },
    ThinkingEnd {
        index: usize,
        text: String,
    },
    ToolCallStart {
        index: usize,
        id: ToolCallId,
        name: String,
    },
    /// `partial_args` is a best-effort parse of the arguments so far, at least `{}`.
    ToolCallDelta {
        index: usize,
        delta: String,
        partial_args: Value,
    },
    /// The finished call, not yet validated against the tool's schema.
    ToolCallEnd {
        index: usize,
        call: ToolCall,
    },
    /// A requested option or input the target model cannot honor, and what was done instead.
    Warning {
        message: String,
    },
    Done {
        message: AssistantMessage,
    },
    Error {
        error: AiError,
        partial: AssistantMessage,
    },
}

pub type EventStream = Pin<Box<dyn Stream<Item = StreamEvent> + Send>>;

/// How the wire said a turn ended, before it becomes a `StopReason`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Finish {
    Stop,
    Length,
    ToolUse,
    Refusal,
}

pub(crate) enum BlockKind {
    Text,
    Thinking,
    ToolCall { id: ToolCallId, name: String },
}

struct OpenBlock {
    key: u64,
    index: usize,
    raw_args: String,
}

/// Builds the `AssistantMessage` from wire facts and emits the matching events.
///
/// Adapters name blocks with their own keys (a wire index, a counter); the assembler owns
/// content indices, empty-delta suppression, argument parsing, cost and the terminal event,
/// so every adapter produces the same event shape. `finish` and `fail` consume it, so a
/// stream cannot end twice.
pub(crate) struct Assembler {
    message: AssistantMessage,
    pricing: Pricing,
    open: Vec<OpenBlock>,
    warnings: Vec<String>,
    tx: UnboundedSender<StreamEvent>,
}

impl Assembler {
    pub(crate) fn new(
        model: &Model,
        tx: UnboundedSender<StreamEvent>,
        warnings: Vec<String>,
    ) -> Self {
        Assembler {
            message: AssistantMessage::empty(model.reference()),
            pricing: model.pricing.clone(),
            open: Vec::new(),
            warnings,
            tx,
        }
    }

    fn emit(&self, event: StreamEvent) {
        // A closed receiver means the consumer dropped the stream; nothing left to tell.
        let _ = self.tx.send(event);
    }

    /// The provider accepted the request. Emits `Start` and any request-time warnings.
    pub(crate) fn start(&mut self) {
        self.emit(StreamEvent::Start);
        for message in std::mem::take(&mut self.warnings) {
            self.emit(StreamEvent::Warning { message });
        }
    }

    pub(crate) fn warn(&mut self, message: String) {
        self.emit(StreamEvent::Warning { message });
    }

    pub(crate) fn set_response_id(&mut self, id: Option<&str>) {
        if let Some(id) = id {
            self.message.response_id = Some(id.to_owned());
        }
    }

    pub(crate) fn usage_mut(&mut self) -> &mut Usage {
        &mut self.message.usage
    }

    pub(crate) fn begin(&mut self, key: u64, kind: BlockKind) {
        let index = self.message.content.len();
        let (block, event) = match kind {
            BlockKind::Text => (
                AssistantContent::Text {
                    text: String::new(),
                    opaque: None,
                },
                StreamEvent::TextStart { index },
            ),
            BlockKind::Thinking => (
                AssistantContent::Thinking {
                    text: String::new(),
                    opaque: None,
                },
                StreamEvent::ThinkingStart { index },
            ),
            BlockKind::ToolCall { id, name } => (
                AssistantContent::ToolCall(ToolCall {
                    id: id.clone(),
                    name: name.clone(),
                    arguments: Value::Object(Default::default()),
                    opaque: None,
                }),
                StreamEvent::ToolCallStart { index, id, name },
            ),
        };
        self.message.content.push(block);
        self.open.push(OpenBlock {
            key,
            index,
            raw_args: String::new(),
        });
        self.emit(event);
    }

    /// Appends to an open block. Deltas for unknown keys (blocks the adapter chose not to
    /// open) and empty deltas are dropped.
    pub(crate) fn delta(&mut self, key: u64, delta: &str) {
        if delta.is_empty() {
            return;
        }
        let Some(open) = self.open.iter_mut().find(|open| open.key == key) else {
            return;
        };
        let index = open.index;
        let event = match &mut self.message.content[index] {
            AssistantContent::Text { text, .. } => {
                text.push_str(delta);
                StreamEvent::TextDelta {
                    index,
                    delta: delta.to_owned(),
                }
            }
            AssistantContent::Thinking { text, .. } => {
                text.push_str(delta);
                StreamEvent::ThinkingDelta {
                    index,
                    delta: delta.to_owned(),
                }
            }
            AssistantContent::ToolCall(call) => {
                open.raw_args.push_str(delta);
                call.arguments = parse_partial(&open.raw_args);
                StreamEvent::ToolCallDelta {
                    index,
                    delta: delta.to_owned(),
                    partial_args: call.arguments.clone(),
                }
            }
        };
        self.emit(event);
    }

    /// The text accumulated so far in an open thinking or text block.
    pub(crate) fn text_of(&self, key: u64) -> &str {
        let Some(open) = self.open.iter().find(|open| open.key == key) else {
            return "";
        };
        match &self.message.content[open.index] {
            AssistantContent::Text { text, .. } | AssistantContent::Thinking { text, .. } => text,
            AssistantContent::ToolCall(_) => "",
        }
    }

    pub(crate) fn set_opaque(&mut self, key: u64, value: Value) {
        let Some(open) = self.open.iter().find(|open| open.key == key) else {
            return;
        };
        match &mut self.message.content[open.index] {
            AssistantContent::Text { opaque, .. }
            | AssistantContent::Thinking { opaque, .. }
            | AssistantContent::ToolCall(ToolCall { opaque, .. }) => *opaque = Some(value),
        }
    }

    /// Sets the data of the latest thinking block, closed or not: some providers send what they
    /// want back only after the text.
    pub(crate) fn set_last_thinking_opaque(&mut self, value: Value) {
        let last = self
            .message
            .content
            .iter_mut()
            .rev()
            .find_map(|block| match block {
                AssistantContent::Thinking { opaque, .. } => Some(opaque),
                _ => None,
            });
        if let Some(opaque) = last {
            *opaque = Some(value);
        }
    }

    pub(crate) fn end(&mut self, key: u64) {
        let Some(position) = self.open.iter().position(|open| open.key == key) else {
            return;
        };
        let OpenBlock {
            index, raw_args, ..
        } = self.open.remove(position);
        let event = match &mut self.message.content[index] {
            AssistantContent::Text { text, .. } => StreamEvent::TextEnd {
                index,
                text: text.clone(),
            },
            AssistantContent::Thinking { text, .. } => StreamEvent::ThinkingEnd {
                index,
                text: text.clone(),
            },
            AssistantContent::ToolCall(call) => {
                call.arguments = if raw_args.trim().is_empty() {
                    Value::Object(Default::default())
                } else {
                    serde_json::from_str(&raw_args).unwrap_or(Value::String(raw_args))
                };
                StreamEvent::ToolCallEnd {
                    index,
                    call: call.clone(),
                }
            }
        };
        self.emit(event);
    }

    /// The turn completed. Closes open blocks and emits `Done`, or `Error` for a refusal.
    pub(crate) fn finish(mut self, finish: Finish) {
        let mut keys: Vec<(usize, u64)> = self
            .open
            .iter()
            .map(|open| (open.index, open.key))
            .collect();
        keys.sort_unstable();
        for (_, key) in keys {
            self.end(key);
        }
        let has_tool_calls = self.message.tool_calls().next().is_some();
        let stop_reason = match finish {
            Finish::Stop if has_tool_calls => StopReason::ToolUse,
            Finish::Stop => StopReason::Stop,
            Finish::Length => StopReason::Length,
            Finish::ToolUse => StopReason::ToolUse,
            Finish::Refusal => return self.fail(AiError::Refusal),
        };
        self.message.stop_reason = stop_reason;
        self.message.usage.cost = self.pricing.cost(&self.message.usage);
        let message = self.message.clone();
        self.emit(StreamEvent::Done { message });
    }

    /// The turn was cut off. Open blocks stay as they are in the partial message.
    pub(crate) fn fail(mut self, error: AiError) {
        self.message.stop_reason = StopReason::Failed(error.clone());
        self.message.usage.cost = self.pricing.cost(&self.message.usage);
        let partial = self.message.clone();
        self.emit(StreamEvent::Error { error, partial });
    }
}
