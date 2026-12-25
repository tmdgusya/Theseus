//! A model, what sets it apart on the wire, and the endpoint it is reached through.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth::Auth;
use crate::types::{ApiId, ModelRef, Pricing, ProviderId};

/// Normalized reasoning depth. Each api translates it to its own dialect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingLevel {
    Off,
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl ThinkingLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            ThinkingLevel::Off => "off",
            ThinkingLevel::Minimal => "minimal",
            ThinkingLevel::Low => "low",
            ThinkingLevel::Medium => "medium",
            ThinkingLevel::High => "high",
            ThinkingLevel::XHigh => "xhigh",
            ThinkingLevel::Max => "max",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Modality {
    Text,
    Image,
}

/// Per-model wire differences an api must respect. Each field says which apis read it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Compat {
    /// How a thinking level goes on the wire. `None`: the api's own default.
    pub thinking_format: Option<ThinkingFormat>,
    /// openai-completions, openai-responses, mistral-conversations: takes an effort field. `None`:
    /// yes. Without it Mistral thinks as a mode (`prompt_mode`).
    pub reasoning_effort: Option<bool>,
    /// openai-completions: the request field for the output cap. Default `max_completion_tokens`.
    pub max_tokens_field: Option<String>,
    /// openai-completions: the request field for a thinking token budget, where there is one.
    pub thinking_budget_field: Option<String>,
    /// openai-completions: `chat_template_args`; `{"$var": "thinking.enabled"}` is filled in.
    pub chat_template_args: Option<Value>,
    /// openai-completions: assistant messages must carry `reasoning_content`, even empty.
    pub requires_reasoning_content: bool,
    /// openai-completions: assistant `content` may not be null.
    pub requires_assistant_content: bool,
    /// openai-completions: ask Z.ai to stream tool calls.
    pub zai_tool_stream: bool,
    /// openai-completions: takes Anthropic's `cache_control` marks.
    pub cache_control: bool,
    /// anthropic-messages: takes a `cache_control` mark on a tool. `None`: yes.
    pub cache_control_on_tools: Option<bool>,
    /// anthropic-messages: replay thinking blocks that carry no signature.
    pub allow_empty_signature: bool,
    /// google-*: function calls and responses carry ids.
    pub requires_tool_call_id: Option<bool>,
    /// bedrock-converse-stream: reasoning may be sent back. `None`: yes.
    pub reasoning_replay: Option<bool>,
    /// Send [`crate::Options::session`] as headers, so one conversation stays on one server.
    pub session_headers: bool,
    /// Which headers. `None`: the api's own default.
    pub session_format: Option<SessionFormat>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingFormat {
    /// anthropic-messages (default): `thinking: {type: "adaptive"}` plus `output_config.effort`.
    Adaptive,
    /// anthropic-messages: `thinking: {type: "enabled", budget_tokens}`; google-*: `thinkingBudget`.
    Budget,
    /// google-*: `thinkingLevel`.
    Level,
    /// openai-completions (default): `reasoning_effort`.
    OpenAi,
    OpenRouter,
    DeepSeek,
    Qwen,
    Together,
    Zai,
    Baseten,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SessionFormat {
    #[serde(rename = "openai")]
    OpenAi,
    /// As `OpenAi`, without the `session_id` header.
    #[serde(rename = "openai-nosession")]
    OpenAiNoSession,
    /// `x-session-affinity` alone.
    Affinity,
    #[serde(rename = "openrouter")]
    OpenRouter,
    #[serde(rename = "opencode")]
    OpenCode,
}

/// Where a provider's models are served and how it may be keyed, as configured.
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    /// May hold `{NAME}` settings, filled in at request time.
    pub base_url: String,
    /// An environment variable that, when set, overrides `base_url`.
    pub base_url_env: Option<String>,
    pub auth: Auth,
    /// The sign-in that can key this provider.
    pub login: Option<String>,
    /// Optional settings the provider's adapter reads.
    pub vars: Vec<String>,
    /// Extra request headers. They replace an adapter's default of the same name.
    pub headers: BTreeMap<String, String>,
}

/// A model record: what it is, how to reach it, what it can do, what it costs.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// The provider's own id for the model.
    pub id: String,
    pub name: String,
    pub provider: ProviderId,
    pub api: ApiId,
    pub endpoint: Endpoint,
    pub input: Vec<Modality>,
    /// Thinking levels the model accepts. Empty: no reasoning control.
    pub thinking: Vec<ThinkingLevel>,
    /// The provider's own word for a level, where it is not the level's name.
    pub thinking_words: BTreeMap<ThinkingLevel, String>,
    pub context_window: u32,
    pub max_output: u32,
    pub pricing: Pricing,
    pub compat: Compat,
}

impl Model {
    pub fn reference(&self) -> ModelRef {
        ModelRef {
            provider: self.provider.clone(),
            api: self.api.clone(),
            id: self.id.clone(),
        }
    }

    /// What the provider calls `level`.
    pub fn thinking_word(&self, level: ThinkingLevel) -> &str {
        self.thinking_words
            .get(&level)
            .map_or(level.as_str(), String::as_str)
    }

    pub fn accepts_images(&self) -> bool {
        self.input.contains(&Modality::Image)
    }
}
