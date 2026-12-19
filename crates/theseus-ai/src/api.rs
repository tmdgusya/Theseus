//! The `Api` trait (one wire protocol) and the `Client` that routes a model to its api.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::anthropic::AnthropicMessages;
use crate::error::AiError;
use crate::event::{EventStream, StreamEvent};
use crate::http::rejected;
use crate::model::{Model, ThinkingLevel};
use crate::openai::OpenAiCompletions;
use crate::types::{ApiId, AssistantMessage, Context, StopReason};

/// Normalized request options. An option the target model cannot honor yields a
/// `StreamEvent::Warning` saying what was done instead; nothing is dropped silently.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// `None` sends nothing and leaves the provider default.
    pub thinking: Option<ThinkingLevel>,
    /// Output token cap. `None`: the model's `max_output` where the api requires a cap.
    pub max_output: Option<u32>,
    pub stop: Vec<String>,
    /// Retries for 429, 5xx and connection failures. `None`: 2.
    pub max_retries: Option<u32>,
    /// Escape hatch: a JSON object merged into the request body of the named api.
    pub extra: BTreeMap<ApiId, Value>,
}

/// One wire protocol. Implementations stream a single assistant turn.
pub trait Api: Send + Sync {
    fn id(&self) -> ApiId;

    /// Never fails up front: every failure arrives as a `StreamEvent::Error`.
    fn stream(
        &self,
        model: &Model,
        context: &Context,
        options: &Options,
        cancel: CancellationToken,
    ) -> EventStream;
}

/// Routes each model to the `Api` its record names.
#[derive(Clone)]
pub struct Client {
    apis: BTreeMap<ApiId, Arc<dyn Api>>,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    /// A client with the HTTP apis registered: `anthropic-messages`, `openai-completions`.
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .build()
            .expect("the TLS backend initializes");
        Client {
            apis: BTreeMap::new(),
        }
        .with(Arc::new(AnthropicMessages::new(http.clone())))
        .with(Arc::new(OpenAiCompletions::new(http)))
    }

    /// Registers an api, replacing any with the same id.
    pub fn with(mut self, api: Arc<dyn Api>) -> Self {
        self.apis.insert(api.id(), api);
        self
    }

    pub fn stream(
        &self,
        model: &Model,
        context: &Context,
        options: &Options,
        cancel: CancellationToken,
    ) -> EventStream {
        match self.apis.get(&model.api) {
            Some(api) => api.stream(model, context, options, cancel),
            None => rejected(
                model,
                AiError::config(format!("no api registered for `{}`", model.api)),
            ),
        }
    }

    /// Streams to the end and returns the final message. A failed turn comes back with
    /// `StopReason::Failed` and whatever content arrived.
    pub async fn complete(
        &self,
        model: &Model,
        context: &Context,
        options: &Options,
        cancel: CancellationToken,
    ) -> AssistantMessage {
        let mut events = self.stream(model, context, options, cancel);
        while let Some(event) = events.next().await {
            match event {
                StreamEvent::Done { message }
                | StreamEvent::Error {
                    partial: message, ..
                } => return message,
                _ => {}
            }
        }
        let mut message = AssistantMessage::empty(model.reference());
        message.stop_reason =
            StopReason::Failed(AiError::protocol("stream ended without Done or Error"));
        message
    }
}
