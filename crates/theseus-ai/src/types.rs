//! Core data shapes: identifiers, the request `Context`, unified messages, usage and cost.
//!
//! Everything here is plain serde data, so a transcript can be stored, replayed and handed
//! to another provider without the adapter that produced it.

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::AiError;

/// A wire protocol, implemented by one [`crate::Api`] adapter.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ApiId(Cow<'static, str>);

impl ApiId {
    pub const ANTHROPIC_MESSAGES: ApiId = ApiId(Cow::Borrowed("anthropic-messages"));
    pub const OPENAI_COMPLETIONS: ApiId = ApiId(Cow::Borrowed("openai-completions"));
    pub const OPENAI_RESPONSES: ApiId = ApiId(Cow::Borrowed("openai-responses"));
    pub const AZURE_OPENAI_RESPONSES: ApiId = ApiId(Cow::Borrowed("azure-openai-responses"));
    pub const OPENAI_CODEX_RESPONSES: ApiId = ApiId(Cow::Borrowed("openai-codex-responses"));
    pub const GOOGLE_GENERATIVE_AI: ApiId = ApiId(Cow::Borrowed("google-generative-ai"));
    pub const GOOGLE_VERTEX: ApiId = ApiId(Cow::Borrowed("google-vertex"));
    pub const GOOGLE_INTERACTIONS: ApiId = ApiId(Cow::Borrowed("google-interactions"));
    pub const BEDROCK_CONVERSE_STREAM: ApiId = ApiId(Cow::Borrowed("bedrock-converse-stream"));
    pub const MISTRAL_CONVERSATIONS: ApiId = ApiId(Cow::Borrowed("mistral-conversations"));
    pub const PI_MESSAGES: ApiId = ApiId(Cow::Borrowed("pi-messages"));
    pub const MOCK: ApiId = ApiId(Cow::Borrowed("mock"));

    pub fn new(id: impl Into<String>) -> Self {
        ApiId(Cow::Owned(id.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ApiId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A provider: the endpoint and credentials a group of models is reached through.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProviderId(pub String);

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The id that pairs a tool call with its result.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ToolCallId(pub String);

impl fmt::Display for ToolCallId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which provider, api and model produced an assistant message.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider: ProviderId,
    pub api: ApiId,
    pub id: String,
}

/// Everything a request carries.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Context {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub system: String,
    pub messages: Vec<Message>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolSpec>,
}

/// A tool the model may call. `parameters` is a JSON Schema object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Message {
    User {
        content: Vec<UserContent>,
    },
    Assistant(AssistantMessage),
    ToolResult {
        call_id: ToolCallId,
        tool: String,
        content: Vec<UserContent>,
        #[serde(default)]
        is_error: bool,
    },
}

impl Message {
    pub fn user(text: impl Into<String>) -> Self {
        Message::User {
            content: vec![UserContent::Text { text: text.into() }],
        }
    }

    pub fn tool_result(call: &ToolCall, text: impl Into<String>, is_error: bool) -> Self {
        Message::ToolResult {
            call_id: call.id.clone(),
            tool: call.name.clone(),
            content: vec![UserContent::Text { text: text.into() }],
            is_error,
        }
    }
}

/// Something a user says in words alone.
impl From<&str> for Message {
    fn from(text: &str) -> Self {
        Message::user(text)
    }
}

impl From<Vec<UserContent>> for Message {
    fn from(content: Vec<UserContent>) -> Self {
        Message::User { content }
    }
}

/// Content a user message or a tool result carries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UserContent {
    Text {
        text: String,
    },
    /// Base64-encoded image bytes.
    Image {
        mime_type: String,
        data: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AssistantContent {
    /// `opaque` is as for thinking: a signature, or what the text is for (a comment on the way, or
    /// the final answer).
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opaque: Option<Value>,
    },
    /// Reasoning. `text` may be a summary or empty. `opaque` is whatever the producing api
    /// needs back, verbatim, when the same model sees this message again (a signed block,
    /// a field name). It is never shown to another model.
    Thinking {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opaque: Option<Value>,
    },
    ToolCall(ToolCall),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: ToolCallId,
    pub name: String,
    /// The parsed arguments. Arguments that were not valid JSON stay as the raw
    /// `Value::String` the model sent, so schema validation reports them.
    pub arguments: Value,
    /// What the producing api needs back with this call when the same model sees it again (a
    /// thought signature). It is never shown to another model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opaque: Option<Value>,
}

/// Why a turn ended. `Failed` carries the typed error, refusal and abort included.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Stop,
    Length,
    ToolUse,
    Failed(AiError),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssistantMessage {
    pub content: Vec<AssistantContent>,
    pub stop_reason: StopReason,
    pub usage: Usage,
    pub model: ModelRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_id: Option<String>,
}

impl AssistantMessage {
    pub(crate) fn empty(model: ModelRef) -> Self {
        AssistantMessage {
            content: Vec::new(),
            stop_reason: StopReason::Stop,
            usage: Usage::default(),
            model,
            response_id: None,
        }
    }

    pub fn tool_calls(&self) -> impl Iterator<Item = &ToolCall> {
        self.content.iter().filter_map(|block| match block {
            AssistantContent::ToolCall(call) => Some(call),
            _ => None,
        })
    }

    /// The text blocks, concatenated.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|block| match block {
                AssistantContent::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }
}

/// Token counts normalized across providers. `input` excludes cached tokens. A count left out
/// is zero.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub cost: Cost,
}

/// Money in USD.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub total: f64,
}

/// A model's rates in USD per million tokens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pricing {
    #[serde(default)]
    pub input: f64,
    #[serde(default)]
    pub output: f64,
    #[serde(default)]
    pub cache_read: f64,
    #[serde(default)]
    pub cache_write: f64,
    /// Rates for the whole request once its input grows past a size.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<PricingTier>,
}

/// Rates that replace the base ones when a request has more than `above` input tokens, cached
/// ones included. A rate left out is zero.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PricingTier {
    pub above: u64,
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
}

impl Pricing {
    pub fn cost(&self, usage: &Usage) -> Cost {
        let per = |tokens: u64, rate: f64| tokens as f64 * rate / 1_000_000.0;
        let prompt = usage.input + usage.cache_read + usage.cache_write;
        let tier = self
            .tiers
            .iter()
            .filter(|tier| prompt > tier.above)
            .max_by_key(|tier| tier.above);
        let rates = match tier {
            Some(t) => [t.input, t.output, t.cache_read, t.cache_write],
            None => [self.input, self.output, self.cache_read, self.cache_write],
        };
        let input = per(usage.input, rates[0]);
        let output = per(usage.output, rates[1]);
        let cache_read = per(usage.cache_read, rates[2]);
        let cache_write = per(usage.cache_write, rates[3]);
        Cost {
            input,
            output,
            cache_read,
            cache_write,
            total: input + output + cache_read + cache_write,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_highest_tier_passed_prices_the_whole_request() {
        let tier = |above, input| PricingTier {
            above,
            input,
            ..PricingTier::default()
        };
        let pricing = Pricing {
            input: 1.0,
            tiers: vec![tier(200, 4.0), tier(100, 2.0)],
            ..Pricing::default()
        };
        let input_cost = |input, cache_read| {
            let usage = Usage {
                input,
                cache_read,
                ..Usage::default()
            };
            pricing.cost(&usage).input * 1_000_000.0
        };
        assert_eq!(input_cost(100, 0), 100.0);
        assert_eq!(input_cost(100, 1), 200.0);
        assert_eq!(input_cost(201, 0), 804.0);
    }
}
