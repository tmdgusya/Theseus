//! A provider-agnostic LLM layer.
//!
//! Three concepts stay separate. An [`Api`] is a wire protocol (`anthropic-messages`,
//! `openai-completions`, `mock`). A provider is an endpoint plus credentials, defined in the
//! TOML [`Catalog`]. A [`Model`] is a record that names both, with its limits, capabilities
//! and prices. Callers speak in aliases (`deep`, `fast`) that the catalog maps to models, so
//! switching vendors is a config change.
//!
//! A request is a serde [`Context`]; a response is a stream of [`StreamEvent`]s ending in an
//! [`AssistantMessage`]. Transcripts are never edited: when a stored transcript goes to a
//! different model, the adapter projects it (thinking from another model becomes text,
//! tool call ids are remapped) while building the request.
//!
//! ```toml
//! [providers.anthropic.models."claude-opus-5-5"]
//! context_window = 1000000
//! max_output = 128000
//! input = ["text", "image"]
//! thinking = ["low", "medium", "high", "xhigh", "max"]
//! pricing = { input = 4.0, output = 20.0, cache_read = 0.2, cache_write = 5.0 }
//!
//! [aliases]
//! deep = "anthropic/claude-opus-5-5"
//! ```

mod adapter;
mod anthropic;
mod api;
mod auth;
mod aws_event_stream;
mod azure;
mod bedrock;
mod catalog;
mod error;
mod event;
mod google;
mod headers;
mod http;
mod json;
mod mistral;
mod mock;
mod model;
mod openai;
mod openai_responses;
mod pi_messages;
mod project;
mod types;

pub use api::{Api, Client, Options};
pub use auth::{Access, Auth, Credential, Keyring, Question, Secret, SignInEvent, Standing};
pub use catalog::{Catalog, Provider};
pub use error::{AiError, toml_flaw};
pub use event::{EventStream, StreamEvent};
pub use mock::{MockApi, MockEnd, MockTurn};
pub use model::{Compat, Endpoint, Modality, Model, SessionFormat, ThinkingFormat, ThinkingLevel};
pub use tokio_util::sync::CancellationToken;
pub use types::{
    ApiId, AssistantContent, AssistantMessage, Context, Cost, Message, ModelRef, Pricing,
    PricingTier, ProviderId, StopReason, ToolCall, ToolCallId, ToolSpec, Usage, UserContent,
};
