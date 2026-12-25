//! Projection of a stored transcript onto a target model (the handoff rules of §2.6).
//!
//! Adapters call these while building a request body; the transcript itself is never
//! changed. One place decides what crosses a model boundary, so both adapters agree.

use std::borrow::Cow;

use serde_json::Value;

use crate::api::Options;
use crate::json::deep_merge;
use crate::model::{Model, ThinkingLevel};
use crate::types::{
    ApiId, AssistantContent, AssistantMessage, Message, ModelRef, StopReason, ToolCall, UserContent,
};

/// An assistant block as the target model should see it.
pub(crate) enum Replay<'a> {
    Text {
        text: Cow<'a, str>,
        /// As for thinking: only for the model that wrote the text.
        opaque: Option<&'a Value>,
    },
    /// Same provider, api and model: hand back the producing api's data untouched.
    Thinking { text: &'a str, opaque: &'a Value },
    ToolCall {
        id: String,
        call: &'a ToolCall,
        /// As for thinking: only for the model that made the call.
        opaque: Option<&'a Value>,
    },
}

/// Messages worth sending. A failed turn (error, abort, refusal) is incomplete, and its
/// half-streamed tool calls would be rejected, so it stays in the transcript but not on the wire.
pub(crate) fn replayable(message: &Message) -> bool {
    !matches!(
        message,
        Message::Assistant(AssistantMessage {
            stop_reason: StopReason::Failed(_),
            ..
        })
    )
}

pub(crate) fn assistant_blocks<'a>(
    message: &'a AssistantMessage,
    target: &ModelRef,
    tool_id: impl Fn(&str) -> String,
) -> Vec<Replay<'a>> {
    let same_model = &message.model == target;
    message
        .content
        .iter()
        .filter_map(|block| match block {
            AssistantContent::Text { text, opaque } => {
                let opaque = opaque.as_ref().filter(|_| same_model);
                (!text.is_empty() || opaque.is_some()).then_some(Replay::Text {
                    text: Cow::Borrowed(text),
                    opaque,
                })
            }
            AssistantContent::Thinking {
                text,
                opaque: Some(opaque),
            } if same_model => Some(Replay::Thinking { text, opaque }),
            AssistantContent::Thinking { text, .. } if text.trim().is_empty() => None,
            AssistantContent::Thinking { text, .. } => Some(Replay::Text {
                text: Cow::Owned(format!("<thinking>\n{text}\n</thinking>")),
                opaque: None,
            }),
            AssistantContent::ToolCall(call) => Some(Replay::ToolCall {
                id: tool_id(&call.id.0),
                call,
                opaque: call.opaque.as_ref().filter(|_| same_model),
            }),
        })
        .collect()
}

pub(crate) const IMAGE_OMITTED: &str = "[image omitted]";

/// User or tool-result content for the target. Images become a placeholder, with a
/// warning, when the model has no image input.
pub(crate) fn user_blocks<'a>(
    content: &'a [UserContent],
    model: &Model,
    warnings: &mut Vec<String>,
) -> Vec<Cow<'a, UserContent>> {
    content
        .iter()
        .filter(|block| !matches!(block, UserContent::Text { text } if text.is_empty()))
        .map(|block| match block {
            UserContent::Image { .. } if !model.accepts_images() => {
                warnings.push(format!(
                    "model {} has no image input; sent {IMAGE_OMITTED}",
                    model.id
                ));
                Cow::Owned(UserContent::Text {
                    text: IMAGE_OMITTED.to_owned(),
                })
            }
            block => Cow::Borrowed(block),
        })
        .collect()
}

/// The supported level nearest to the request (ties go lower), or `None` to send nothing.
pub(crate) fn thinking_level(
    model: &Model,
    requested: Option<ThinkingLevel>,
    warnings: &mut Vec<String>,
) -> Option<ThinkingLevel> {
    let requested = requested?;
    let Some(&nearest) = model
        .thinking
        .iter()
        .min_by_key(|level| ((**level as i32 - requested as i32).abs(), **level))
    else {
        if requested != ThinkingLevel::Off {
            warnings.push(format!(
                "model {} has no thinking control; ignored thinking level {}",
                model.id,
                requested.as_str()
            ));
        }
        return None;
    };
    if nearest != requested {
        warnings.push(format!(
            "model {} does not support thinking level {}; used {}",
            model.id,
            requested.as_str(),
            nearest.as_str()
        ));
    }
    Some(nearest)
}

/// Thinking tokens for a level, where a provider takes a number.
pub(crate) fn thinking_budget(level: ThinkingLevel) -> u32 {
    match level {
        ThinkingLevel::Off => 0,
        ThinkingLevel::Minimal => 1024,
        ThinkingLevel::Low => 2048,
        ThinkingLevel::Medium => 8192,
        ThinkingLevel::High => 16384,
        ThinkingLevel::XHigh => 32768,
        ThinkingLevel::Max => 65536,
    }
}

/// Merges `options.extra[api]` into the request body. It must be a JSON object.
pub(crate) fn apply_extra(
    body: &mut Value,
    options: &Options,
    api: &ApiId,
    warnings: &mut Vec<String>,
) {
    match options.extra.get(api) {
        Some(extra) if extra.is_object() => deep_merge(body, extra),
        Some(_) => warnings.push(format!(
            "options.extra for {api} is not a JSON object; ignored"
        )),
        None => {}
    }
}

/// A tool call id in the form a target api accepts: ASCII letters, digits, `_`, `-`, at most
/// `max` long. Valid ids pass through unchanged; others get a stable hash suffix, so the
/// same id maps the same way in the call and in its result.
pub(crate) fn normalize_tool_id(id: &str, max: usize) -> String {
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if !id.is_empty() && id.len() <= max && id.chars().all(allowed) {
        return id.to_owned();
    }
    let clean: String = id
        .chars()
        .map(|c| if allowed(c) { c } else { '_' })
        .collect();
    let hash = format!("{:016x}", fnv1a(id.as_bytes()));
    let keep = max.saturating_sub(hash.len() + 1).min(clean.len());
    format!("{}_{hash}", &clean[..keep])
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_ids_normalize_stably() {
        assert_eq!(normalize_tool_id("toolu_01Abc-9", 40), "toolu_01Abc-9");
        let odd = normalize_tool_id("fc_1|item/2", 40);
        assert!(odd.starts_with("fc_1_item_2_"), "{odd}");
        assert_eq!(odd, normalize_tool_id("fc_1|item/2", 40));
        assert_ne!(odd, normalize_tool_id("fc_1/item|2", 40));
        let long = normalize_tool_id(&"a".repeat(100), 40);
        assert_eq!(long.len(), 40);
    }
}
