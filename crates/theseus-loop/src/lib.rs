//! A code-mode agent loop. The model's only tool is `run(code)`; a caller-supplied [`Executor`]
//! runs the code. The loop knows nothing else about what the code can do: the caller hands it a
//! system prompt and the declarations of whatever API the code may call.
//!
//! Semantics follow `spec/AgentLoop.tla`, and event names are its action names:
//! - every tool call gets exactly one result, in call order, right after its assistant message;
//! - the model is asked again only when every call of its last message has a result;
//! - the transcript is append-only;
//! - after an abort no answer is committed and no call starts, and the calls left get an
//!   "aborted" result;
//! - what the model had said of an answer that never finished is kept beside the loop's end
//!   ([`Entry::Cut`]) and is never sent to a model as something it answered;
//! - what the caller's transcript has waiting for the run ([`Transcript::append_heard`]) goes in
//!   before the model is asked again, and before an answer or a report may end the loop;
//! - the loop goes on until the model finishes, the caller aborts it or the provider fails. It ends
//!   sooner only by a limit that somebody set: on its turns ([`Config::turn_limit`]), or on what
//!   may be spent, once its [`Meter`] says at the request step that this ran out
//!   (`SpendExhausted`).
//!
//! **Length.** A transcript may grow past what the model can take. All of it stays, and a request
//! carries what there is room for ([`room`]).
//!
//! **Durability.** The loop's state is its [`Transcript`]; nothing else survives a crash. Each step
//! is derived from what the transcript holds, so [`Agent::run`] on a transcript that already has
//! entries resumes where it stopped: the model is never asked again for a turn already recorded,
//! and calls without results go to the executor again. The executor must therefore answer a
//! repeated call id from its own record instead of running the code twice.

mod render;
mod room;

use std::convert::Infallible;
use std::future::Future;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use theseus_ai::{
    AiError, AssistantMessage, CancellationToken, Client, Context, Message, Model, Options,
    Pricing, StopReason as AiStop, StreamEvent, ToolCall, ToolCallId, ToolSpec,
};
use theseus_lang::Phrase;

pub use render::render;

use room::Room;

/// The one tool's name.
pub const RUN: &str = "run";

/// What the caller decides about every run.
#[derive(Clone, Debug)]
pub struct Config {
    /// The caller's instructions, put before the API declarations in the system prompt.
    pub system: String,
    /// TypeScript declarations of the API scripts may call.
    pub declarations: String,
    /// The most model requests the loop may make, if somebody set that (AgentLoop.tla `limit`).
    pub turn_limit: Option<TurnLimit>,
    /// How many entries at the start of the transcript another loop wrote, which this one goes on
    /// from: `prompt` comes after them, and their turns count toward no limit here.
    pub goes_on_from: usize,
    /// Console output beyond this many bytes is cut in the middle before the model sees it.
    pub console_limit: usize,
    pub options: Options,
    /// What the model saw and said before this run, sent ahead of the transcript. It is not part
    /// of it: these turns count toward no budget here and are committed nowhere again.
    pub history: Vec<Message>,
}

impl Config {
    pub fn new(system: impl Into<String>, declarations: impl Into<String>) -> Self {
        Config {
            system: system.into(),
            declarations: declarations.into(),
            turn_limit: None,
            goes_on_from: 0,
            console_limit: 8 * 1024,
            options: Options::default(),
            history: Vec::new(),
        }
    }

    /// The system prompt the model sees: the caller's text, then the API declarations.
    pub fn system_prompt(&self) -> String {
        format!(
            "{}\n\n# Host API\n\nThe code you pass to `run` is TypeScript. Top-level `await` and `return` work. It can call these, and nothing else outside the language:\n\n```ts\n{}```\n",
            self.system.trim_end(),
            self.declarations
        )
    }
}

/// A limit on a loop's turns, which nothing sets by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnLimit {
    pub turns: u32,
    /// Where it was set, in words for whoever set it. It is kept with the end the limit makes.
    pub set_by: Phrase,
}

/// The `run` tool as the model sees it. `why` is what stays of a step once its result has no room
/// any more ([`room`]); a call without it runs all the same.
pub fn run_tool() -> ToolSpec {
    ToolSpec {
        name: RUN.into(),
        description: "Run a TypeScript script against the host API declared in the system prompt. \
                      You get back the script's return value, its console output, and any error, as JSON."
            .into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "why": {
                    "type": "string",
                    "description": "One sentence: what you want to find out or change with this \
                                    script, and why now. Once the script and its result are too \
                                    old to be shown to you, this sentence still is.",
                },
                "code": { "type": "string", "description": "The TypeScript to run." },
            },
            "required": ["why", "code"],
            "additionalProperties": false,
        }),
    }
}

/// One entry of the transcript.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "entry", rename_all = "snake_case")]
pub enum Entry {
    /// A message the model saw or said.
    Message(Message),
    /// The words of an answer that the abort or a provider failure cut off, right before the end.
    /// It is no message: the model did not finish it, and nobody may take it for an answer.
    Cut(String),
    /// The loop ended. Nothing follows it.
    End(StopReason),
}

/// Why a loop ended (AgentLoop.tla `stopReason`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum StopReason {
    /// The model answered without calling `run`.
    Stop,
    /// A script ended the loop; `value` is what it concluded with.
    Concluded {
        call: ToolCallId,
        value: Value,
    },
    /// A limit was reached after `turns` turns: the one on turns, or, when `spend` says which, a
    /// spend budget the [`Meter`] reported (as it described it; the loop never reads it).
    Budget {
        turns: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spend: Option<Value>,
        /// Where the limit on turns was set ([`TurnLimit::set_by`]). An end without this and
        /// without `spend` was made when a loop had a limit that nobody had set.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        set_by: Option<Phrase>,
    },
    /// The provider failed. The failed turn is not in the transcript.
    Error {
        error: AiError,
    },
    Aborted,
}

/// How a call to [`Agent::run`] returned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "exit", rename_all = "snake_case")]
pub enum Exit {
    Ended(StopReason),
    /// A call is waiting on something outside the loop. The transcript is unchanged since the
    /// assistant message that made the call; run the loop again later to go on.
    Suspended {
        call: ToolCallId,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub exit: Exit,
}

/// A `run` call with valid arguments.
#[derive(Clone, Debug, PartialEq)]
pub struct RunCall {
    pub id: ToolCallId,
    pub code: String,
}

/// An error, as data for the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolError {
    pub name: String,
    pub message: String,
}

/// What a finished `run` produced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunOutput {
    /// Where the full record lives (an execution id); shown to the model with the result.
    pub reference: Option<String>,
    /// The script's return value, or what it concluded with.
    pub value: Value,
    pub console: Vec<String>,
    pub error: Option<ToolError>,
    /// The exit codes of its commands that were not 0: what is left of a failure when its output
    /// is not shown any more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exits: Vec<i64>,
    /// The script ended the loop.
    pub concludes: bool,
}

pub enum Executed {
    Finished(RunOutput),
    /// The call cannot finish now: it waits on something outside the loop.
    Suspended,
}

/// Runs the code of `run` calls. Called again with the same call id after a crash or a
/// suspension, it must answer from its record rather than run the code a second time.
pub trait Executor {
    type Error: std::error::Error + Send + Sync + 'static;

    fn execute(
        &mut self,
        call: &RunCall,
        cancel: &CancellationToken,
    ) -> impl Future<Output = Result<Executed, Self::Error>>;
}

/// Where the transcript lives. `append` must be atomic and durable before it returns.
pub trait Transcript {
    type Error: std::error::Error + Send + Sync + 'static;

    fn load(&self) -> Result<Vec<Entry>, Self::Error>;
    fn append(&mut self, entries: &[Entry]) -> Result<(), Self::Error>;

    /// Appends `entries` and, in the same commit, what somebody has said to this run and it has not
    /// heard yet, as user messages. Only when nothing waits, `end` follows instead. Returns all
    /// that was appended. Here nobody says anything (AgentLoop.tla `Hear`, `RespondFinalFollowUp`,
    /// `ConcludeFollowUp`).
    fn append_heard(
        &mut self,
        entries: &[Entry],
        end: Option<StopReason>,
    ) -> Result<Vec<Entry>, Self::Error> {
        let mut all = entries.to_vec();
        all.extend(end.map(Entry::End));
        if !all.is_empty() {
            self.append(&all)?;
        }
        Ok(all)
    }
}

/// An in-memory transcript.
impl Transcript for Vec<Entry> {
    type Error = Infallible;

    fn load(&self) -> Result<Vec<Entry>, Infallible> {
        Ok(self.clone())
    }

    fn append(&mut self, entries: &[Entry]) -> Result<(), Infallible> {
        self.extend_from_slice(entries);
        Ok(())
    }
}

/// Meters the loop's model requests: told what every request used, and asked before each one
/// whether a spend budget has run out (AgentLoop.tla `SpendExhausted`). An agent without one is
/// unmetered.
pub trait Meter {
    /// Before a model request. `Some(why)` ends the loop with [`StopReason::Budget`], `why` in it.
    fn exhausted(&mut self) -> Result<Option<Value>, MeterError>;
    /// After every model request that went out, before its answer is committed: answered,
    /// failed or aborted, it was spent.
    fn spent(&mut self, spent: &Spent<'_>) -> Result<(), MeterError>;
}

pub type MeterError = Box<dyn std::error::Error + Send + Sync>;

/// One model request, as the loop reports it to its [`Meter`].
#[derive(Clone, Copy, Debug)]
pub struct Spent<'a> {
    /// The turn the request was for, from 1. A request repeated after a crash has the same turn.
    pub turn: u32,
    /// What came back: its `usage` and the `model` that answered.
    pub message: &'a AssistantMessage,
    /// The model has a price in the catalog, so `usage.cost` is money and not just zero.
    pub priced: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum LoopError {
    #[error("transcript: {0}")]
    Transcript(Box<dyn std::error::Error + Send + Sync>),
    #[error("executor: {0}")]
    Executor(Box<dyn std::error::Error + Send + Sync>),
    #[error("meter: {0}")]
    Meter(MeterError),
}

/// Loop events (AgentLoop.tla action names). `MessageUpdate` carries the provider's stream.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "event")]
pub enum LoopEvent {
    AgentStart {
        resumed: bool,
    },
    TurnStart {
        turn: u32,
    },
    /// A request to the model begins.
    MessageStart {
        turn: u32,
    },
    MessageUpdate {
        turn: u32,
        update: StreamEvent,
    },
    /// A message was committed to the transcript.
    MessageEnd {
        message: Message,
    },
    ToolExecutionStart {
        call: ToolCallId,
        code: Option<String>,
    },
    ToolExecutionEnd {
        call: ToolCallId,
        is_error: bool,
    },
    TurnEnd {
        turn: u32,
    },
    AgentEnd {
        exit: Exit,
    },
}

pub struct Agent {
    client: Client,
    model: Model,
    config: Config,
    cancel: CancellationToken,
    subscribers: Vec<Subscriber>,
    meter: Option<Box<dyn Meter>>,
    /// How often the provider said that what there was room for was too much ([`Room::of`]).
    refused: u32,
}

pub type Subscriber = Box<dyn FnMut(&LoopEvent)>;

/// Where the transcript says the loop stands.
enum Phase {
    Ended(StopReason),
    /// The last assistant message has calls without results; `turn` is its turn number.
    Executing {
        calls: Vec<ToolCall>,
        turn: u32,
    },
    /// Every call has a result: the next step is a model request (or a limit's end).
    Requesting {
        turns: u32,
    },
}

/// Where `entries` stand; the turns of the first `before` of them are not this loop's.
fn phase(entries: &[Entry], before: usize) -> Phase {
    if let Some(Entry::End(reason)) = entries.last() {
        return Phase::Ended(reason.clone());
    }
    let messages: Vec<&Message> = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Message(m) => Some(m),
            Entry::Cut(_) | Entry::End(_) => None,
        })
        .collect();
    let own = entries.get(before..).unwrap_or_default().iter();
    let turns = own
        .filter(|e| matches!(e, Entry::Message(Message::Assistant(_))))
        .count() as u32;
    let last_assistant = messages
        .iter()
        .rposition(|m| matches!(m, Message::Assistant(_)));
    if let Some(at) = last_assistant
        && let Message::Assistant(a) = messages[at]
    {
        let results = messages[at + 1..]
            .iter()
            .take_while(|m| matches!(m, Message::ToolResult { .. }))
            .count();
        let calls: Vec<ToolCall> = a.tool_calls().skip(results).cloned().collect();
        if !calls.is_empty() {
            return Phase::Executing { calls, turn: turns };
        }
        // A final answer is committed together with its end entry or what is heard after it, so
        // a transcript ending on one only comes from outside the loop: it ended there.
        if at == messages.len() - 1 && a.tool_calls().next().is_none() {
            return Phase::Ended(StopReason::Stop);
        }
    }
    Phase::Requesting { turns }
}

/// The code of a `run` call, or why it cannot run.
fn parse_call(call: &ToolCall) -> Result<RunCall, ToolError> {
    let bad = |message: String| ToolError {
        name: "InvalidCall".into(),
        message,
    };
    if call.name != RUN {
        return Err(bad(format!(
            "there is no tool {:?}; the only tool is `run`",
            call.name
        )));
    }
    match call.arguments.get("code") {
        Some(Value::String(code)) => Ok(RunCall {
            id: call.id.clone(),
            code: code.clone(),
        }),
        Some(other) => Err(bad(format!(
            "`code` must be a string, not {other}; arguments were {}",
            call.arguments
        ))),
        None => Err(bad(format!(
            "`run` needs {{\"code\": string}}; arguments were {}",
            call.arguments
        ))),
    }
}

/// Ends a run that no loop drives any more (AgentLoop.tla `AbortSettle`): every call without a
/// result gets one that says it was stopped, and the loop ends as aborted. One that had ended
/// stays as it was. Returns how the run ended.
pub fn abort<T: Transcript>(transcript: &mut T) -> Result<StopReason, LoopError> {
    let failed = |e: T::Error| LoopError::Transcript(e.into());
    let calls = match phase(&transcript.load().map_err(failed)?, 0) {
        Phase::Ended(reason) => return Ok(reason),
        Phase::Executing { calls, .. } => calls,
        Phase::Requesting { .. } => Vec::new(),
    };
    let mut entries: Vec<Entry> = calls
        .iter()
        .map(|call| {
            Entry::Message(error_result(
                call,
                ToolError {
                    name: "Aborted".into(),
                    message:
                        "the run was stopped before this script ended; the journal has what it did"
                            .into(),
                },
            ))
        })
        .collect();
    entries.push(Entry::End(StopReason::Aborted));
    transcript.append(&entries).map_err(failed)?;
    Ok(StopReason::Aborted)
}

fn error_result(call: &ToolCall, error: ToolError) -> Message {
    Message::tool_result(call, json!({ "error": error }).to_string(), true)
}

impl Agent {
    pub fn new(client: Client, model: Model, config: Config) -> Self {
        Agent {
            client,
            model,
            config,
            cancel: CancellationToken::new(),
            subscribers: Vec::new(),
            meter: None,
            refused: 0,
        }
    }

    /// Meters every model request from now on against `meter`'s budgets.
    pub fn meter(&mut self, meter: impl Meter + 'static) {
        self.meter = Some(Box::new(meter));
    }

    /// Cancelling it aborts the loop (AgentLoop.tla `Abort`).
    pub fn cancel_token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    /// Makes `token` the one that aborts the loop, for a caller that already handed it out.
    pub fn cancel_with(&mut self, token: CancellationToken) {
        self.cancel = token;
    }

    /// Subscribers run synchronously, in order; a commit event follows its durable write.
    pub fn subscribe(&mut self, subscriber: impl FnMut(&LoopEvent) + 'static) {
        self.subscribers.push(Box::new(subscriber));
    }

    fn emit(&mut self, event: LoopEvent) {
        for s in &mut self.subscribers {
            s(&event);
        }
    }

    /// Runs the loop on `transcript` until it ends or a call suspends. One with nothing of this
    /// loop's in it ([`Config::goes_on_from`]) starts with `prompt` as the user message
    /// (AgentLoop.tla `AgentStart`); any other resumes and `prompt` is ignored.
    pub async fn run<T: Transcript, X: Executor>(
        &mut self,
        transcript: &mut T,
        executor: &mut X,
        prompt: impl Into<Message>,
    ) -> Result<Outcome, LoopError> {
        let mut entries = transcript
            .load()
            .map_err(|e| LoopError::Transcript(e.into()))?;
        let before = self.config.goes_on_from;
        let resumed = entries.len() > before;
        self.emit(LoopEvent::AgentStart { resumed });
        if !resumed {
            self.commit(
                transcript,
                &mut entries,
                vec![Entry::Message(prompt.into())],
            )?;
        }
        // The turn this process has started and not yet ended, if any.
        let mut open: Option<u32> = None;
        let exit = loop {
            match phase(&entries, before) {
                Phase::Ended(reason) => break Exit::Ended(reason),
                Phase::Executing { calls, turn } => {
                    if open != Some(turn) {
                        self.emit(LoopEvent::TurnStart { turn });
                    }
                    open = None;
                    if let Some(exit) = self
                        .execute(transcript, executor, &mut entries, &calls, turn)
                        .await?
                    {
                        break exit;
                    }
                }
                Phase::Requesting { turns } => {
                    open = self.request(transcript, &mut entries, turns).await?;
                }
            }
        };
        self.emit(LoopEvent::AgentEnd { exit: exit.clone() });
        Ok(Outcome { exit })
    }

    fn commit<T: Transcript>(
        &mut self,
        transcript: &mut T,
        entries: &mut Vec<Entry>,
        new: Vec<Entry>,
    ) -> Result<(), LoopError> {
        transcript
            .append(&new)
            .map_err(|e| LoopError::Transcript(e.into()))?;
        self.committed(entries, new);
        Ok(())
    }

    /// [`Transcript::append_heard`], and its events.
    fn commit_heard<T: Transcript>(
        &mut self,
        transcript: &mut T,
        entries: &mut Vec<Entry>,
        new: &[Entry],
        end: Option<StopReason>,
    ) -> Result<(), LoopError> {
        let new = transcript
            .append_heard(new, end)
            .map_err(|e| LoopError::Transcript(e.into()))?;
        self.committed(entries, new);
        Ok(())
    }

    fn committed(&mut self, entries: &mut Vec<Entry>, new: Vec<Entry>) {
        for entry in &new {
            if let Entry::Message(message) = entry {
                self.emit(LoopEvent::MessageEnd {
                    message: message.clone(),
                });
            }
        }
        entries.extend(new);
    }

    /// The spend budget that has run out, if one has.
    fn exhausted(&mut self) -> Result<Option<Value>, LoopError> {
        match &mut self.meter {
            Some(meter) => meter.exhausted().map_err(LoopError::Meter),
            None => Ok(None),
        }
    }

    /// The limit on turns, once `turns` turns are all it allows.
    fn out_of_turns(&self, turns: u32) -> Option<&TurnLimit> {
        let limit = self.config.turn_limit.as_ref();
        limit.filter(|limit| turns >= limit.turns)
    }

    /// What the model is sent: the system prompt, the history, and what there is room for of the
    /// transcript.
    fn context(&self, entries: &[Entry]) -> Context {
        let system = self.config.system_prompt();
        let tools = vec![run_tool()];
        let messages: Vec<&Message> = entries
            .iter()
            .filter_map(|e| match e {
                Entry::Message(m) => Some(m),
                Entry::Cut(_) | Entry::End(_) => None,
            })
            .collect();
        let history = &self.config.history;
        let fixed = room::tokens(&system)
            + room::tokens(&tools[0].description)
            + room::tokens(&tools[0].parameters.to_string())
            + history.iter().map(room::weight).sum::<u64>();
        let shown = Room::of(&self.model, self.refused).show(fixed, &messages);
        Context {
            system,
            messages: history.iter().cloned().chain(shown).collect(),
            tools,
        }
    }

    /// `sent` was too much for the model by the provider's own count, which this loop only
    /// guesses: from now on it sends less. `None` when there is nothing left to leave out.
    fn with_less(&mut self, sent: &Context, entries: &[Entry]) -> Option<Context> {
        const LEAST: u32 = 12;
        let weigh = |c: &Context| c.messages.iter().map(room::weight).sum::<u64>();
        while self.refused < LEAST {
            self.refused += 1;
            let less = self.context(entries);
            if weigh(&less) < weigh(sent) {
                return Some(less);
            }
        }
        None
    }

    /// One model request, and the commit of its answer. Returns the turn when it stays open
    /// for the calls the model made.
    async fn request<T: Transcript>(
        &mut self,
        transcript: &mut T,
        entries: &mut Vec<Entry>,
        turns: u32,
    ) -> Result<Option<u32>, LoopError> {
        if self.cancel.is_cancelled() {
            self.commit(transcript, entries, vec![Entry::End(StopReason::Aborted)])?;
            return Ok(None);
        }
        // The limit on turns first: a loop out of turns asks its meter nothing.
        let set_by = self.out_of_turns(turns).map(|limit| limit.set_by.clone());
        let spend = match &set_by {
            Some(_) => None,
            None => self.exhausted()?,
        };
        if set_by.is_some() || spend.is_some() {
            let end = StopReason::Budget {
                turns,
                spend,
                set_by,
            };
            self.commit(transcript, entries, vec![Entry::End(end)])?;
            return Ok(None);
        }
        self.commit_heard(transcript, entries, &[], None)?;
        let turn = turns + 1;
        self.emit(LoopEvent::TurnStart { turn });
        self.emit(LoopEvent::MessageStart { turn });
        let mut context = self.context(entries);
        let message = loop {
            let message = self.stream(&context, turn).await;
            if let Some(meter) = &mut self.meter {
                let priced = self.model.pricing != Pricing::default();
                meter
                    .spent(&Spent {
                        turn,
                        message: &message,
                        priced,
                    })
                    .map_err(LoopError::Meter)?;
            }
            // The request was never answered, so it is still the same one that goes out again.
            let too_long = matches!(&message.stop_reason, AiStop::Failed(e) if e.is_too_long());
            if !too_long || self.cancel.is_cancelled() {
                break message;
            }
            match self.with_less(&context, entries) {
                Some(less) => context = less,
                None => break message,
            }
        };
        // AgentLoop.tla takes no answer once aborted, even one the provider sent in full. The
        // token is the abort: a stream it cut short fails `Aborted`, and one that finished first
        // does not.
        let end = if self.cancel.is_cancelled() {
            Some(StopReason::Aborted)
        } else {
            match &message.stop_reason {
                AiStop::Failed(error) => Some(StopReason::Error {
                    error: error.clone(),
                }),
                AiStop::Stop | AiStop::Length | AiStop::ToolUse => None,
            }
        };
        // A failed turn never enters the transcript (AgentLoop.tla `ProviderError`). What it had
        // said was read by whoever watched, so its words stay beside the end (`cut`).
        if let Some(end) = end {
            let said = message.text().trim().to_owned();
            let cut = (!said.is_empty()).then_some(Entry::Cut(said));
            let new = cut.into_iter().chain([Entry::End(end)]).collect();
            self.commit(transcript, entries, new)?;
            self.emit(LoopEvent::TurnEnd { turn });
            return Ok(None);
        }
        let has_calls = message.tool_calls().next().is_some();
        let answer = Entry::Message(Message::Assistant(message));
        if has_calls {
            self.commit(transcript, entries, vec![answer])?;
            return Ok(Some(turn));
        }
        self.commit_heard(transcript, entries, &[answer], Some(StopReason::Stop))?;
        self.emit(LoopEvent::TurnEnd { turn });
        Ok(None)
    }

    async fn stream(&mut self, context: &Context, turn: u32) -> AssistantMessage {
        let mut events = self.client.stream(
            &self.model,
            context,
            &self.config.options,
            self.cancel.clone(),
        );
        let mut last = None;
        while let Some(event) = events.next().await {
            match event {
                StreamEvent::Done { message }
                | StreamEvent::Error {
                    partial: message, ..
                } => last = Some(message),
                update => self.emit(LoopEvent::MessageUpdate { turn, update }),
            }
        }
        last.unwrap_or_else(|| AssistantMessage {
            content: Vec::new(),
            stop_reason: AiStop::Failed(AiError::Protocol {
                message: "stream ended without Done or Error".into(),
            }),
            usage: Default::default(),
            model: self.model.reference(),
            response_id: None,
        })
    }

    /// Runs the calls still without results, in order, and commits all their results at once
    /// (AgentLoop.tla `CommitResults`; `Conclude` when a script ends the loop, the calls after it
    /// never starting; `AbortSettle` after an abort). Returns an exit when the loop stops here.
    async fn execute<T: Transcript, X: Executor>(
        &mut self,
        transcript: &mut T,
        executor: &mut X,
        entries: &mut Vec<Entry>,
        calls: &[ToolCall],
        turn: u32,
    ) -> Result<Option<Exit>, LoopError> {
        let mut results = Vec::with_capacity(calls.len());
        let mut concluded: Option<(ToolCallId, Value)> = None;
        for call in calls {
            if let Some((by, _)) = &concluded {
                results.push(error_result(
                    call,
                    ToolError {
                        name: "NotRun".into(),
                        message: format!("not run: call {by} already ended the run"),
                    },
                ));
                continue;
            }
            if self.cancel.is_cancelled() {
                results.push(error_result(
                    call,
                    ToolError {
                        name: "Aborted".into(),
                        message: "not run: the run was aborted".into(),
                    },
                ));
                continue;
            }
            let parsed = parse_call(call);
            self.emit(LoopEvent::ToolExecutionStart {
                call: call.id.clone(),
                code: parsed.as_ref().ok().map(|c| c.code.clone()),
            });
            let result = match parsed {
                Err(error) => error_result(call, error),
                Ok(run) => match executor
                    .execute(&run, &self.cancel)
                    .await
                    .map_err(|e| LoopError::Executor(e.into()))?
                {
                    Executed::Suspended => {
                        return Ok(Some(Exit::Suspended {
                            call: call.id.clone(),
                        }));
                    }
                    Executed::Finished(output) => {
                        if output.concludes {
                            concluded = Some((call.id.clone(), output.value.clone()));
                        }
                        let (text, is_error) = render(&output, self.config.console_limit);
                        Message::tool_result(call, text, is_error)
                    }
                },
            };
            let is_error = matches!(result, Message::ToolResult { is_error: true, .. });
            self.emit(LoopEvent::ToolExecutionEnd {
                call: call.id.clone(),
                is_error,
            });
            results.push(result);
        }
        let mut new: Vec<Entry> = results.into_iter().map(Entry::Message).collect();
        let end = if self.cancel.is_cancelled() {
            Some(StopReason::Aborted)
        } else {
            concluded.map(|(call, value)| StopReason::Concluded { call, value })
        };
        match end {
            // A report ends the run only once it has heard what was said to it. With no turn or
            // money left to act on that, the report counts and what was said stays unheard.
            Some(end @ StopReason::Concluded { .. })
                if self.out_of_turns(turn).is_none() && self.exhausted()?.is_none() =>
            {
                self.commit_heard(transcript, entries, &new, Some(end))?;
            }
            end => {
                new.extend(end.map(Entry::End));
                self.commit(transcript, entries, new)?;
            }
        }
        self.emit(LoopEvent::TurnEnd { turn });
        Ok(None)
    }
}
