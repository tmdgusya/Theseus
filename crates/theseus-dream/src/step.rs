//! A dream phase as a pluggable [`Step`], and [`Cx`], everything a step may do: read the waking
//! ledger, ask the model within the phase's budget, propose to the Canon, write the logbook.
//!
//! Every effect is a call journaled in the phase's execution (origin `dream`), so everything a
//! dream produces cites `exec/N#seq`. A call is keyed by what it is, not by its position: a phase
//! that yielded runs again from the top, and the calls it already made are answered from the
//! journal instead of acting, or spending, twice.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use serde_json::{Value, json};
use theseus_ai::{
    AiError, CancellationToken, Client, Context, Message, Model, Options, Pricing,
    StopReason as AiStop,
};
use theseus_canon::{Canon, Change};
use theseus_host::script::ScriptError;
use theseus_host::{CallResult, Completion, RunOutcome};
use theseus_lang::Phrase;
use theseus_ledger::{
    CallKey, EntryId, Execution, ExecutionId, Grade, JournalState, Ledger, NewExecution,
    NewLogEntry, NewProposal, NewSpend, Origin, PlankSet, ProposalAuthor, Ref, RunId, Seq, Spender,
    Status, TaskId, Tokens, content_hash,
};

use crate::DreamError;
use crate::budget::Allowance;
use crate::config::DreamConfig;
use crate::spec::Phase;
use crate::store::{Cut, Store};
use crate::view::LedgerView;

pub type StepFuture<'a> = Pin<Box<dyn Future<Output = Result<StepEnd, DreamError>> + 'a>>;

/// One dream phase. Replay, Abstract, Rehearse and Anticipate are steps, and any of them can be
/// replaced (`DreamKeeper::with_step`); Report is the night's own and always runs.
pub trait Step {
    /// The phase this step fills.
    fn phase(&self) -> Phase;
    /// The crew role its execution runs as; it signs what the step writes.
    fn role(&self) -> &str;
    /// Runs the phase. Check [`Cx::preempted`] between units of work and return
    /// [`StepEnd::Yielded`] when it is set; the phase runs again at the next sleep.
    fn run<'a>(&'a self, cx: &'a mut Cx<'_>) -> StepFuture<'a>;
}

pub enum StepEnd {
    Done(Done),
    /// The user or a Crew came aboard and the step stopped at a call boundary.
    Yielded,
}

/// What a finished step did.
#[derive(Clone, Debug, Default)]
pub struct Done {
    /// For the record and the morning report. `line` (a string) is the step's line in the morning
    /// report; `cites` (refs) are what that line cites besides the step's execution.
    pub summary: Value,
    /// What the step left undone, and why.
    pub cut: Vec<Cut>,
}

/// The model a dream thinks with.
#[derive(Clone)]
pub struct Mind {
    pub client: Client,
    pub model: Model,
    /// The name signatures carry (`mock`, `deep`).
    pub alias: String,
}

/// The dream a step runs in.
#[derive(Clone, Debug)]
pub struct DreamInfo {
    pub run: RunId,
    /// The standing Task the dream serves.
    pub task: TaskId,
    /// Waking experience that ended by then is this dream's to digest.
    pub window_to: String,
}

/// What a model request came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Answer {
        text: String,
        seq: Seq,
    },
    /// No model is configured for dreaming.
    NoMind,
    /// Even its largest possible cost does not fit the phase's budget; nothing was sent.
    OverBudget,
    Failed(String),
    /// The user or a Crew came aboard while it ran.
    Preempted,
}

/// What a proposal to the Canon came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Proposed {
    Recorded {
        proposal: String,
        seq: Seq,
    },
    /// The Canon refused the change, or it touches Philosophy or the Vision.
    Refused(String),
}

/// Tokens a request costs beyond its text: roles and framing.
const FRAMING: u64 = 64;

/// As much of `prompt` as `model` takes beside `system` and an answer of `answer` tokens: of a
/// longer one the lines at both ends.
fn fitting<'p>(model: &Model, system: &str, answer: u32, prompt: &'p str) -> Cow<'p, str> {
    /// Few enough bytes to a token for any script and any model's way to count.
    const BYTES: u64 = 2;
    let window = u64::from(model.context_window);
    let tokens = window.saturating_sub(u64::from(answer) + FRAMING);
    let room = (tokens * BYTES).saturating_sub(system.len() as u64) as usize;
    if window == 0 || prompt.len() <= room {
        return Cow::Borrowed(prompt);
    }
    let half = room.saturating_sub(120) / 2;
    let head = &prompt[..prompt.floor_char_boundary(half)];
    let tail = &prompt[prompt.ceil_char_boundary(prompt.len() - half)..];
    let head = head.rfind('\n').map_or(head, |at| &head[..at]);
    let tail = tail.find('\n').map_or(tail, |at| &tail[at + 1..]);
    let left_out = prompt.len() - head.len() - tail.len();
    Cow::Owned(format!(
        "{head}\n[{left_out} bytes from here on are left out: there is no room for them.]\n{tail}"
    ))
}

/// The planks a dream execution carries: the dream's version, its crew role, its model.
pub(crate) fn planks(role: &str, model: &str) -> PlankSet {
    let mut planks = PlankSet::default();
    planks
        .0
        .insert("theseus-dream".into(), env!("CARGO_PKG_VERSION").into());
    planks.0.insert("role".into(), role.into());
    planks.0.insert("model".into(), model.into());
    planks
}

/// The context a [`Step`] runs with.
pub struct Cx<'c> {
    pub ledger: &'c Ledger,
    pub view: &'c LedgerView,
    pub canon: &'c Canon,
    pub store: &'c Store,
    pub config: &'c DreamConfig,
    pub dream: &'c DreamInfo,
    /// What the phases that already ran in this dream reported, by phase.
    pub earlier: &'c BTreeMap<Phase, Value>,
    execution: &'c Execution,
    mind: Option<&'c Mind>,
    preempt: &'c CancellationToken,
    /// Budget this phase may spend, if anyone limits that, and what it has spent.
    left: Option<u64>,
    used: u64,
}

enum Lookup {
    Done(Seq, CallResult),
    /// An intent without an outcome: the call was cut off; perform it again at this seq.
    Pending(Seq),
    /// Never made: this is the seq it gets.
    New(Seq),
}

/// Hash of a call's arguments, independent of object key order.
fn args_hash(args: &Value) -> String {
    fn canonical(v: &Value) -> Value {
        match v {
            Value::Object(m) => {
                let sorted: BTreeMap<_, _> =
                    m.iter().map(|(k, v)| (k.clone(), canonical(v))).collect();
                Value::Object(sorted.into_iter().collect())
            }
            Value::Array(a) => Value::Array(a.iter().map(canonical).collect()),
            v => v.clone(),
        }
    }
    content_hash(canonical(args).to_string().as_bytes())
}

impl<'c> Cx<'c> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        ledger: &'c Ledger,
        view: &'c LedgerView,
        canon: &'c Canon,
        store: &'c Store,
        config: &'c DreamConfig,
        dream: &'c DreamInfo,
        earlier: &'c BTreeMap<Phase, Value>,
        execution: &'c Execution,
        mind: Option<&'c Mind>,
        preempt: &'c CancellationToken,
        left: Option<u64>,
    ) -> Self {
        Cx {
            ledger,
            view,
            canon,
            store,
            config,
            dream,
            earlier,
            execution,
            mind,
            preempt,
            left,
            used: 0,
        }
    }

    /// The phase's execution.
    pub fn execution(&self) -> ExecutionId {
        self.execution.id
    }

    /// The model this dream thinks with, if one is set.
    pub fn mind(&self) -> Option<&Mind> {
        self.mind
    }

    /// The user or a Crew came aboard: stop at the next call boundary.
    pub fn preempted(&self) -> bool {
        self.preempt.is_cancelled()
    }

    /// Budget this phase may still spend; `None`: as much as it takes.
    pub fn left(&self) -> Option<u64> {
        self.left.map(|left| left - self.used)
    }

    /// Budget this phase has spent, counting calls answered from the journal.
    pub fn used(&self) -> u64 {
        self.used
    }

    fn charge(&mut self, tokens: u64) {
        self.used += self.left().map_or(tokens, |left| tokens.min(left));
    }

    fn lookup(&self, on: ExecutionId, key: &CallKey) -> Result<Lookup, DreamError> {
        let journal = self.ledger.journal(on)?;
        match journal.iter().find(|e| e.key == *key) {
            Some(e) if e.state == JournalState::Done => {
                let result = serde_json::from_value(e.result.clone().unwrap_or(Value::Null))?;
                Ok(Lookup::Done(e.seq, result))
            }
            Some(e) => Ok(Lookup::Pending(e.seq)),
            None => Ok(Lookup::New(journal.last().map_or(1, |e| e.seq + 1))),
        }
    }

    fn begin(
        &self,
        on: ExecutionId,
        key: &CallKey,
        seq: Seq,
        fresh: bool,
    ) -> Result<(), DreamError> {
        if fresh {
            self.ledger.commit_intent(on, seq, key, Grade::Safe)?;
        }
        Ok(())
    }

    fn end(&self, on: ExecutionId, seq: Seq, result: &CallResult) -> Result<(), DreamError> {
        let value = serde_json::to_value(result)?;
        self.ledger.commit_done(on, seq, &value)?;
        Ok(())
    }

    /// A journaled call: `perform` runs once for `name(args)` in this execution, under the seq it
    /// is given; a later call with the same name and arguments gets the journaled value back.
    pub fn call(
        &mut self,
        name: &str,
        args: &Value,
        perform: impl FnOnce(Seq) -> Result<Value, DreamError>,
    ) -> Result<(Seq, Value), DreamError> {
        let key = CallKey {
            name: name.to_owned(),
            args_hash: args_hash(args),
        };
        let on = self.execution.id;
        let (seq, fresh) = match self.lookup(on, &key)? {
            Lookup::Done(seq, CallResult::Ok(v)) => return Ok((seq, v)),
            Lookup::Done(seq, CallResult::Err(e)) => {
                return Err(DreamError::Call(format!("{name} (#{seq}): {}", e.message)));
            }
            Lookup::Pending(seq) => (seq, false),
            Lookup::New(seq) => (seq, true),
        };
        self.begin(on, &key, seq, fresh)?;
        let value = perform(seq)?;
        self.end(on, seq, &CallResult::Ok(value.clone()))?;
        Ok((seq, value))
    }

    /// The most a request of `system` and `prompt` can cost: its text, framing, and the output
    /// cap. [`Cx::ask`] sends it only if this fits what is left; a step that keeps a share of its
    /// budget for one kind of work compares against it the same way.
    pub fn ceiling(&self, system: &str, prompt: &str) -> u64 {
        (system.len() + prompt.len()) as u64 + FRAMING + u64::from(self.config.max_output)
    }

    /// Asks the model, within this phase's budget and what dreams may still spend today
    /// ([`Allowance`]), where either is limited. A request goes out only if its largest possible
    /// cost (its text, framing, and the output cap) fits both; it is recorded in the ledger's spend
    /// as a call of this phase's execution, and charged to the phase what the provider reports,
    /// of a budget never more than that ceiling. Of a prompt that is longer than the model can take it gets
    /// both ends: more than one night's evidence would else be put off every night.
    pub async fn ask(&mut self, system: &str, prompt: &str) -> Result<Asked, DreamError> {
        let Some(mind) = self.mind else {
            return Ok(Asked::NoMind);
        };
        let prompt = fitting(&mind.model, system, self.config.max_output, prompt);
        self.request(self.execution.id, mind, system, &prompt).await
    }

    /// Asks another crew role of the dream, on a model of its own: the request is the one call of
    /// an execution of its own in the dream's run (`call` names it; created on first use), run as
    /// `role` on `mind`, journaled and metered there and charged to this phase. Asked again, it is
    /// answered from that execution's journal.
    pub async fn consult(
        &mut self,
        call: &str,
        role: &str,
        mind: &Mind,
        system: &str,
        prompt: &str,
    ) -> Result<(ExecutionId, Asked), DreamError> {
        let id = self.ledger.create_call_execution(
            self.dream.run,
            call,
            &NewExecution {
                run_id: None,
                code: format!(
                    "// theseus-dream {}: `{call}`, asked of the {role} on {}. The request is in the journal.\n",
                    env!("CARGO_PKG_VERSION"),
                    mind.alias
                ),
                origin: Origin::Dream,
                plank_set: planks(role, &mind.alias),
                role: role.into(),
                model: Some(mind.alias.clone()),
            },
        )?;
        let asked = self.request(id, mind, system, prompt).await?;
        let ended = match &asked {
            Asked::Answer { text, .. } => Some((
                Status::Done,
                RunOutcome::Done {
                    completion: Completion::Return(json!(text)),
                    console: Vec::new(),
                },
            )),
            Asked::Failed(why) => Some((
                Status::Failed,
                RunOutcome::Failed {
                    error: ScriptError::new("ModelError", why.clone()),
                    console: Vec::new(),
                },
            )),
            _ => None,
        };
        if let Some((status, outcome)) = ended
            && self.ledger.execution(id)?.status == Status::Running
        {
            self.ledger
                .finish(id, status, &serde_json::to_value(&outcome)?)?;
        }
        Ok((id, asked))
    }

    /// One model request as call `model.ask` of execution `on`, keyed by what is asked.
    async fn request(
        &mut self,
        on: ExecutionId,
        mind: &Mind,
        system: &str,
        prompt: &str,
    ) -> Result<Asked, DreamError> {
        let args = json!({ "model": mind.alias, "system": system, "prompt": prompt });
        let key = CallKey {
            name: "model.ask".into(),
            args_hash: args_hash(&args),
        };
        let ceiling = self.ceiling(system, prompt);
        let (seq, fresh) = match self.lookup(on, &key)? {
            Lookup::Done(seq, CallResult::Ok(v)) => {
                self.charge(v["tokens"].as_u64().unwrap_or(0));
                let text = v["text"].as_str().unwrap_or_default().to_owned();
                return Ok(Asked::Answer { text, seq });
            }
            Lookup::Done(_, CallResult::Err(e)) => return Ok(Asked::Failed(e.message)),
            Lookup::Pending(seq) => (seq, false),
            Lookup::New(seq) => (seq, true),
        };
        let allowance = Allowance::today(self.ledger, self.config)?;
        let fits = |left: Option<u64>| left.is_none_or(|left| ceiling <= left);
        if !fits(self.left()) || !fits(allowance.left()) {
            return Ok(Asked::OverBudget);
        }
        self.begin(on, &key, seq, fresh)?;
        let context = Context {
            system: system.to_owned(),
            messages: vec![Message::user(prompt)],
            tools: Vec::new(),
        };
        let options = Options {
            max_output: Some(self.config.max_output),
            ..Options::default()
        };
        let reply = mind
            .client
            .complete(&mind.model, &context, &options, self.preempt.child_token())
            .await;
        // Answered, failed or cut off, the request went out: it is spent before its answer is
        // kept, so a crash in between counts it twice rather than never.
        let u = &reply.usage;
        self.ledger.record_spend(&NewSpend {
            by: Spender::Call { execution: on, seq },
            model: format!("{}/{}", reply.model.provider, reply.model.id),
            tokens: Tokens {
                input: u.input,
                output: u.output,
                cache_read: u.cache_read,
                cache_write: u.cache_write,
            },
            cost: (mind.model.pricing != Pricing::default()).then_some(u.cost.total),
        })?;
        match reply.stop_reason {
            // The intent stays: the next sleep asks again.
            AiStop::Failed(AiError::Aborted) => Ok(Asked::Preempted),
            AiStop::Failed(e) => {
                let error = ScriptError::new("ModelError", e.to_string());
                self.end(on, seq, &CallResult::Err(error))?;
                Ok(Asked::Failed(e.to_string()))
            }
            AiStop::Stop | AiStop::Length | AiStop::ToolUse => {
                let reported = u.input + u.output + u.cache_read + u.cache_write;
                let tokens = self.left.map_or(reported, |_| reported.min(ceiling));
                let text = reply.text();
                let value = json!({ "text": text, "tokens": tokens, "reported": reported });
                self.end(on, seq, &CallResult::Ok(value))?;
                self.charge(tokens);
                Ok(Asked::Answer { text, seq })
            }
        }
    }

    /// Proposes a Canon change whose evidence is `provenance`: every ref must point into a
    /// waking execution, or the proposal is refused before anything is written. The change is
    /// checked against the World as it is, and recorded for Inscribe with its provenance.
    pub fn propose(
        &mut self,
        change: &Change,
        rationale: &str,
        provenance: &[Ref],
    ) -> Result<Proposed, DreamError> {
        for r in provenance {
            if self.ledger.origin_of(r)? != Some(Origin::Waking) {
                return Err(DreamError::NotWaking(r.to_string()));
            }
        }
        let checked = match self.canon.check(change) {
            Ok(c) => c,
            Err(e) => return Ok(Proposed::Refused(e.to_string())),
        };
        if checked.sovereign {
            return Ok(Proposed::Refused(format!(
                "{} says what the project is for or how its work is done; only the sovereign changes it (charter article 1)",
                change.target()
            )));
        }
        let mut body = match change {
            Change::Create { id, text } => {
                json!({ "op": "create", "id": id.as_str(), "text": text })
            }
            Change::Update { id, text } => {
                json!({ "op": "update", "id": id.as_str(), "text": text })
            }
            Change::Deprecate { id, superseded_by } => json!({
                "op": "deprecate", "id": id.as_str(), "supersededBy": superseded_by.as_str()
            }),
        };
        body["provenance"] = json!(provenance);
        let base = self.canon.bundle().markdown(change.target().as_str());
        let base = base.map(str::to_owned);
        let ledger = self.ledger;
        let execution = self.execution.id;
        let target = change.target().to_string();
        let args = json!([body, rationale]);
        let (seq, id) = self.call("canon.propose", &args, |seq| {
            let id = ledger.record_proposal(&NewProposal {
                execution,
                seq,
                target,
                change: body.clone(),
                rationale: rationale.to_owned(),
                sovereign: false,
                author: ProposalAuthor::Crew,
                base,
            })?;
            Ok(json!(id.to_string()))
        })?;
        Ok(Proposed::Recorded {
            proposal: id.as_str().unwrap_or_default().to_owned(),
            seq,
        })
    }

    /// Writes a night-watch logbook entry under `label`, the line's name within this execution:
    /// a phase that runs again keeps the line it wrote first. The rules are the engine's: at least
    /// one citation, each pointing at something that exists; the dream mark is stamped from what
    /// is cited; the signature is the execution's role and model.
    pub fn log(
        &mut self,
        label: &str,
        kind: &str,
        text: &Phrase,
        cites: &[Ref],
    ) -> Result<EntryId, DreamError> {
        if cites.is_empty() {
            return Err(DreamError::Uncited(text.en().to_owned()));
        }
        let mut dream = false;
        for r in cites {
            match self.ledger.origin_of(r)? {
                None => return Err(DreamError::Uncited(r.to_string())),
                Some(origin) => dream |= origin == Origin::Dream,
            }
        }
        let e = self.execution;
        let ledger = self.ledger;
        let signer = match &e.model {
            Some(model) => format!("{} ({model})", e.role),
            None => e.role.clone(),
        };
        let (_, id) = self.call("log.write", &json!({ "line": label }), |seq| {
            let id = ledger.append_log(&NewLogEntry {
                execution: e.id,
                seq,
                watch: "night".into(),
                kind: kind.to_owned(),
                text: text.to_owned(),
                template: None,
                cites: cites.to_vec(),
                signer,
                dream,
                corrects: None,
            })?;
            Ok(json!(id.0))
        })?;
        Ok(EntryId(id.as_i64().unwrap_or_default()))
    }
}
