//! A scripted api for deterministic tests: each request plays the next canned turn.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::api::{Api, Options};
use crate::auth::Auth;
use crate::error::AiError;
use crate::event::{Assembler, BlockKind, EventStream, Finish};
use crate::http::driven;
use crate::model::{Compat, Endpoint, Modality, Model};
use crate::types::{ApiId, Context, Pricing, ProviderId, ToolCallId, Usage};

/// Plays scripted turns in order and records every request it receives.
///
/// ```
/// # use theseus_ai::{MockApi, MockTurn};
/// # use serde_json::json;
/// let mock = MockApi::new([
///     MockTurn::new().tool_call("c1", "run", json!({"code": "1 + 1"})),
///     MockTurn::new().text("2"),
/// ]);
/// let client = theseus_ai::Client::new().with(mock.clone());
/// # let _ = client;
/// ```
#[derive(Default)]
pub struct MockApi {
    turns: Mutex<VecDeque<MockTurn>>,
    requests: Mutex<Vec<Context>>,
}

impl MockApi {
    pub fn new(turns: impl IntoIterator<Item = MockTurn>) -> Arc<Self> {
        Arc::new(MockApi {
            turns: Mutex::new(turns.into_iter().collect()),
            requests: Mutex::default(),
        })
    }

    pub fn push(&self, turn: MockTurn) {
        self.turns
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(turn);
    }

    /// Every context this api was asked to answer, in order.
    pub fn requests(&self) -> Vec<Context> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// A ready-made model record routed to this api.
    pub fn model() -> Model {
        Model {
            id: "mock".into(),
            name: "Mock".into(),
            provider: ProviderId("mock".into()),
            api: ApiId::MOCK,
            endpoint: Endpoint {
                base_url: String::new(),
                base_url_env: None,
                auth: Auth::None,
                login: None,
                vars: Vec::new(),
                headers: BTreeMap::new(),
            },
            input: vec![Modality::Text, Modality::Image],
            thinking: Vec::new(),
            thinking_words: BTreeMap::new(),
            context_window: 1_000_000,
            max_output: 100_000,
            pricing: Pricing::default(),
            compat: Compat::default(),
        }
    }
}

impl Api for MockApi {
    fn id(&self) -> ApiId {
        ApiId::MOCK
    }

    fn stream(
        &self,
        model: &Model,
        context: &Context,
        _options: &Options,
        cancel: CancellationToken,
    ) -> EventStream {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(context.clone());
        let turn = self
            .turns
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        let model = model.clone();
        driven(move |tx| async move {
            let asm = Assembler::new(&model, tx, Vec::new());
            match turn {
                Some(turn) => turn.play(asm, cancel).await,
                None => asm.fail(AiError::config("mock: no scripted turn left")),
            }
        })
    }
}

#[derive(Clone, Debug)]
enum MockBlock {
    Text(Vec<String>),
    Thinking(Vec<String>),
    ToolCall {
        id: String,
        name: String,
        chunks: Vec<String>,
    },
}

/// How a scripted turn ends.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum MockEnd {
    /// A normal stop; `ToolUse` when the turn has tool calls.
    #[default]
    Stop,
    Length,
    /// Blocks complete, then the model refuses.
    Refusal,
    /// The stream breaks right after the last delta, its block left open.
    Fail(AiError),
    /// The stream stalls after the last delta until the request is cancelled.
    Hang,
    /// The request is rejected before anything streams: a single `Error` event.
    Reject(AiError),
}

/// One scripted assistant turn. Chunked variants control exactly which deltas stream.
#[derive(Clone, Debug, Default)]
pub struct MockTurn {
    blocks: Vec<MockBlock>,
    end: MockEnd,
    usage: Usage,
}

fn owned<S: Into<String>>(chunks: impl IntoIterator<Item = S>) -> Vec<String> {
    chunks.into_iter().map(Into::into).collect()
}

impl MockTurn {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(self, text: impl Into<String>) -> Self {
        self.text_chunks([text])
    }

    pub fn text_chunks<S: Into<String>>(mut self, chunks: impl IntoIterator<Item = S>) -> Self {
        self.blocks.push(MockBlock::Text(owned(chunks)));
        self
    }

    pub fn thinking(self, text: impl Into<String>) -> Self {
        self.thinking_chunks([text])
    }

    pub fn thinking_chunks<S: Into<String>>(mut self, chunks: impl IntoIterator<Item = S>) -> Self {
        self.blocks.push(MockBlock::Thinking(owned(chunks)));
        self
    }

    pub fn tool_call(
        self,
        id: impl Into<String>,
        name: impl Into<String>,
        arguments: Value,
    ) -> Self {
        self.tool_call_chunks(id, name, [arguments.to_string()])
    }

    /// A tool call whose raw JSON arguments stream in these pieces.
    pub fn tool_call_chunks<S: Into<String>>(
        mut self,
        id: impl Into<String>,
        name: impl Into<String>,
        chunks: impl IntoIterator<Item = S>,
    ) -> Self {
        self.blocks.push(MockBlock::ToolCall {
            id: id.into(),
            name: name.into(),
            chunks: owned(chunks),
        });
        self
    }

    pub fn usage(mut self, usage: Usage) -> Self {
        self.usage = usage;
        self
    }

    pub fn end(mut self, end: MockEnd) -> Self {
        self.end = end;
        self
    }

    async fn play(self, mut asm: Assembler, cancel: CancellationToken) {
        if let MockEnd::Reject(error) = self.end {
            return asm.fail(error);
        }
        if cancel.is_cancelled() {
            return asm.fail(AiError::Aborted);
        }
        asm.start();
        *asm.usage_mut() = self.usage;
        let interrupted = matches!(self.end, MockEnd::Fail(_) | MockEnd::Hang);
        let last = self.blocks.len().saturating_sub(1);
        for (position, block) in self.blocks.into_iter().enumerate() {
            let key = position as u64;
            let chunks = match block {
                MockBlock::Text(chunks) => {
                    asm.begin(key, BlockKind::Text);
                    chunks
                }
                MockBlock::Thinking(chunks) => {
                    asm.begin(key, BlockKind::Thinking);
                    chunks
                }
                MockBlock::ToolCall { id, name, chunks } => {
                    asm.begin(
                        key,
                        BlockKind::ToolCall {
                            id: ToolCallId(id),
                            name,
                        },
                    );
                    chunks
                }
            };
            for chunk in chunks {
                asm.delta(key, &chunk);
            }
            if !(interrupted && position == last) {
                asm.end(key);
            }
        }
        match self.end {
            MockEnd::Stop => asm.finish(Finish::Stop),
            MockEnd::Length => asm.finish(Finish::Length),
            MockEnd::Refusal => asm.finish(Finish::Refusal),
            MockEnd::Fail(error) | MockEnd::Reject(error) => asm.fail(error),
            MockEnd::Hang => {
                cancel.cancelled().await;
                asm.fail(AiError::Aborted)
            }
        }
    }
}
