//! The Theseus host: runs a script durably against the ledger.
//!
//! Each host call follows `spec/Journal.tla`: assign `seq` → [`Policy::before_effect`] → commit
//! intent → effect → commit outcome → return. A rerun (`resume`) executes the same code from
//! scratch; calls the journal already holds are answered from it, and an intent left without an
//! outcome is settled by its grade. Event names are the spec's action names.

pub mod bridge;
mod brief;
mod effects;
mod folder;
mod goal;
pub mod keep;
mod listing;
mod policy;
pub mod quote;
pub mod record;
mod registry;
pub mod talk;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use theseus_canon::Canon;
use theseus_lang::{Lang, Phrase};
use theseus_ledger::{
    CallKey, Execution, ExecutionId, Grade, JournalState, Ledger, NewExecution, Origin, PetitionId,
    PlankSet, ProposalAuthor, Ref, RunId, Seq, Status, VERDICTS, Verdict, args_hash,
};
use theseus_script::{Ending, Host, Limits, QuickJs, Reply, ScriptError, ScriptRuntime, run_ts};
use theseus_shield::Shield;

pub use brief::MAX_BRIEF;
pub use effects::{servable, thread_path};
pub use goal::{GoalOrder, GoalStep};
pub use policy::{Decision, Guarded, HostCall, Policy, RunCtx, Yolo};
pub use registry::{Grant, declarations, host_api_hash, host_functions};
pub use theseus_canon as canon;
pub use theseus_ledger as ledger;
pub use theseus_script as script;
pub use theseus_shield as shield;

/// The name of the error an execution ends with, and a call that was cut short throws, when the run
/// was stopped. It is the sovereign's doing and no failure of the script's.
pub const STOPPED: &str = "Stopped";

/// Set for every command a script runs with `sh`, to the execution that ran it. Under it `theseus`
/// refuses what only the sovereign decides. It stops accidents and plain attempts: a command can
/// take the variable away, and nothing here is a sandbox.
pub const UNDER: &str = "THESEUS_UNDER";

use registry::{Call, HostFn, Kind, lookup};

/// What a journaled call produced. Stored in `journal.result` and replayed verbatim. A [`NOTE`] may
/// be stored beside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", try_from = "Map<String, Value>")]
pub enum CallResult {
    Ok(Value),
    Err(ScriptError),
}

/// The key in `journal.result` of what a call told the model beside its result.
const NOTE: &str = "note";

impl TryFrom<Map<String, Value>> for CallResult {
    type Error = String;

    fn try_from(mut stored: Map<String, Value>) -> Result<CallResult, String> {
        if let Some(value) = stored.remove("ok") {
            return Ok(CallResult::Ok(value));
        }
        let error = stored.remove("err").ok_or("neither `ok` nor `err`")?;
        let error = serde_json::from_value(error).map_err(|e| e.to_string())?;
        Ok(CallResult::Err(error))
    }
}

impl CallResult {
    fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("CallResult serializes")
    }

    fn reply(self) -> Reply {
        match self {
            CallResult::Ok(v) => Reply::Return(v),
            CallResult::Err(e) => Reply::Throw(e),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportStatus {
    Done,
    Partial,
    Blocked,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub status: ReportStatus,
    pub summary: String,
    #[serde(default)]
    pub evidence: Vec<Ref>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Completion {
    Return(Value),
    Report(Report),
}

/// How one pass over an execution ended. A finished execution stores it as its `outcome`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum RunOutcome {
    Done {
        completion: Completion,
        console: Vec<String>,
    },
    Parked {
        petition: PetitionId,
        question: String,
    },
    Failed {
        error: ScriptError,
        console: Vec<String>,
    },
    /// The code issued a different call than the journal recorded at `seq` (`got: None`: the code
    /// ended before it). The journal is left as it was.
    Diverged {
        seq: Seq,
        expected: Option<CallKey>,
        got: Option<CallKey>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event")]
pub enum Event {
    ExecutionStart {
        execution: ExecutionId,
    },
    JournalIntent {
        execution: ExecutionId,
        seq: Seq,
        #[serde(rename = "fn")]
        name: String,
        grade: Grade,
    },
    JournalEffect {
        execution: ExecutionId,
        seq: Seq,
        result: CallResult,
    },
    JournalOutcome {
        execution: ExecutionId,
        seq: Seq,
        result: CallResult,
    },
    JournalReplay {
        execution: ExecutionId,
        seq: Seq,
        result: CallResult,
    },
    JournalInterrupted {
        execution: ExecutionId,
        seq: Seq,
    },
    ExecutionParked {
        execution: ExecutionId,
        seq: Seq,
        petition: PetitionId,
    },
    ExecutionEnd {
        execution: ExecutionId,
        outcome: RunOutcome,
    },
    ExecutionDiverged {
        execution: ExecutionId,
        seq: Seq,
        expected: Option<CallKey>,
        got: Option<CallKey>,
    },
    SovereignAnswer {
        execution: ExecutionId,
        seq: Seq,
        petition: PetitionId,
        result: CallResult,
    },
}

pub type Subscriber = Box<dyn FnMut(&Event)>;

fn emit(subscribers: &mut [Subscriber], event: Event) {
    for s in subscribers.iter_mut() {
        s(&event);
    }
}

/// Everything an engine-launched execution needs besides what the engine stamps itself.
#[derive(Debug, Clone)]
pub struct Launch {
    pub code: String,
    pub origin: Origin,
    pub role: String,
    pub model: Option<String>,
    pub run_id: Option<String>,
}

pub struct Engine {
    /// Ends with the engine, and so with the run it works for. It is over before the ledger closes
    /// (fields end in this order): with its last connection the files beside the ledger go, and a
    /// command that is left could put others there.
    background: effects::Background,
    pub ledger: Ledger,
    pub policy: Box<dyn Policy>,
    pub grant: Grant,
    pub limits: Limits,
    pub runtime: Box<dyn ScriptRuntime>,
    /// The World that `canon.*` and `thread.*` read. Without one, `canon.*` throws `NoCanon`.
    pub canon: Option<Rc<Canon>>,
    /// Planks the caller stamps on every execution it starts (binary sha, model, role), beside
    /// the ones the engine stamps itself.
    pub planks: PlankSet,
    /// Whose words a `canon.propose` carries: a crew's, unless the caller runs a script that only
    /// passes on what the sovereign said.
    pub author: ProposalAuthor,
    /// What the bridge speaks to the sovereign, for what a script is told of its buttons.
    pub lang: Lang,
    /// Whether the run this engine works for was stopped (AgentLoop.tla `Abort`). Asked before
    /// every call and during long ones: from then on no call starts.
    pub stopped: Stopped,
    subscribers: Vec<Subscriber>,
    /// What keeps Theseus's own things from the scripts and their commands, when the user has it on.
    shield: Shield,
}

pub type Stopped = Box<dyn Fn() -> bool>;

impl Engine {
    pub fn new(ledger: Ledger) -> Engine {
        let mut engine = Engine {
            ledger,
            policy: Box::new(Yolo),
            grant: Grant::All,
            limits: Limits::default(),
            runtime: Box::new(QuickJs),
            canon: None,
            planks: PlankSet::default(),
            author: ProposalAuthor::Crew,
            lang: Lang::En,
            stopped: Box::new(|| false),
            subscribers: Vec::new(),
            shield: Shield::ours(),
            background: effects::Background::default(),
        };
        engine.keep_behind(Shield::ours());
        engine
    }

    /// Puts what its scripts do behind `shield`, which keeps this engine's ledger too.
    pub fn keep_behind(&mut self, shield: Shield) {
        if let Some(db) = self.ledger.path() {
            shield.ledger(db);
        }
        self.shield = shield;
    }

    /// Subscribers run synchronously, in order, after the ledger write the event reports.
    pub fn subscribe(&mut self, subscriber: impl FnMut(&Event) + 'static) {
        self.subscribers.push(Box::new(subscriber));
    }

    pub fn declarations(&self) -> String {
        declarations(&self.grant, self.canon.is_some())
    }

    /// Records a new execution. The engine stamps the plank set; `origin` comes from the caller,
    /// never from the script.
    pub fn start(&self, launch: Launch) -> theseus_ledger::Result<ExecutionId> {
        self.ledger.create_execution(&self.new_execution(launch))
    }

    /// The execution answering tool call `call_id` of `run`: created on the first request, the
    /// same one on every later request (after a crash, the loop asks again).
    pub fn start_call(
        &self,
        launch: Launch,
        run: RunId,
        call_id: &str,
    ) -> theseus_ledger::Result<ExecutionId> {
        self.ledger
            .create_call_execution(run, call_id, &self.new_execution(launch))
    }

    /// The execution `start` would record for `launch`, plank set stamped, for a caller that
    /// commits it together with what owns it.
    pub fn new_execution(&self, launch: Launch) -> NewExecution {
        let mut planks = self.planks.clone();
        planks
            .0
            .insert("theseus-host".into(), env!("CARGO_PKG_VERSION").into());
        planks.0.insert(
            "host-api".into(),
            host_api_hash(&self.grant, self.canon.is_some()),
        );
        NewExecution {
            run_id: launch.run_id,
            code: launch.code,
            origin: launch.origin,
            plank_set: planks,
            role: launch.role,
            model: launch.model,
        }
    }

    /// Runs (or reruns) a `running` execution from the top of its code against its journal.
    pub fn run(&mut self, id: ExecutionId) -> theseus_ledger::Result<RunOutcome> {
        let execution = self.ledger.execution(id)?;
        if execution.status != Status::Running {
            return Err(theseus_ledger::Error::Invalid(format!(
                "{id} is {}, not running",
                execution.status
            )));
        }
        if (self.stopped)() {
            return self.abort(id, Vec::new());
        }
        let dir = elsewhere(self.ledger.execution_dir(id)?)
            .map_err(|e| theseus_ledger::Error::Invalid(format!("{id}: {e}")))?;
        emit(
            &mut self.subscribers,
            Event::ExecutionStart { execution: id },
        );
        // Every host function is bound, granted or not: an ungranted call reaches the engine,
        // which refuses it in the journal. The grant decides what is declared and what runs.
        let bindings: Vec<&str> = host_functions().collect();
        let code = execution.code.clone();
        let mut pass = Pass {
            ledger: &self.ledger,
            canon: self.canon.as_deref(),
            policy: self.policy.as_ref(),
            grant: &self.grant,
            author: self.author,
            lang: self.lang,
            stopped: self.stopped.as_ref(),
            dir,
            subscribers: &mut self.subscribers,
            shield: &self.shield,
            background: &self.background,
            execution,
            seq: 0,
            stop: None,
        };
        let mut run = run_ts(
            self.runtime.as_ref(),
            &code,
            &bindings,
            &mut pass,
            &self.limits,
        );
        let (stop, seq) = (pass.stop.take(), pass.seq);
        let along = self.ledger.verdicts_with_words(id)?;
        let along = along.into_iter().map(|(petition, verdict, words)| {
            format!(
                "The sovereign answered {petition} with {}, and said: {words}",
                verdict.word()
            )
        });
        let mut beside: Vec<String> = along.collect();
        for call in self.ledger.journal(id)? {
            let note = call.result.as_ref().and_then(|r| r[NOTE].as_str());
            if let Some(note) = note.filter(|n| !beside.iter().any(|b| b == n)) {
                beside.push(note.to_owned());
            }
        }
        run.console.splice(0..0, beside);
        let finished = match stop {
            Some(Stop::Broken(e)) => return Err(e),
            Some(Stop::Parked { petition, question }) => {
                return Ok(RunOutcome::Parked { petition, question });
            }
            Some(Stop::Diverged(outcome)) => return Ok(outcome),
            Some(Stop::Stopped) => return self.abort(id, run.console),
            Some(Stop::Report(report)) => RunOutcome::Done {
                completion: Completion::Report(report),
                console: run.console,
            },
            Some(Stop::BadReport(error)) => RunOutcome::Failed {
                error,
                console: run.console,
            },
            None => match run.ending {
                Ending::Returned(v) => RunOutcome::Done {
                    completion: Completion::Return(v),
                    console: run.console,
                },
                Ending::Threw(error) => RunOutcome::Failed {
                    error,
                    console: run.console,
                },
                Ending::Halted if (self.stopped)() => return self.abort(id, run.console),
                Ending::Halted => {
                    return Err(theseus_ledger::Error::Invalid(format!(
                        "{id}: script halted without a reason"
                    )));
                }
            },
        };
        // Calls the journal holds beyond this pass's last one mean the code took another path.
        if let Some(extra) = self.ledger.journal_entry(id, seq + 1)? {
            let outcome = RunOutcome::Diverged {
                seq: seq + 1,
                expected: Some(extra.key),
                got: None,
            };
            return diverge(&self.ledger, &mut self.subscribers, id, outcome);
        }
        let status = match finished {
            RunOutcome::Done { .. } => Status::Done,
            _ => Status::Failed,
        };
        self.ledger.finish(
            id,
            status,
            &serde_json::to_value(&finished).expect("outcome serializes"),
        )?;
        emit(
            &mut self.subscribers,
            Event::ExecutionEnd {
                execution: id,
                outcome: finished.clone(),
            },
        );
        Ok(finished)
    }

    /// Ends a `running` execution whose run was stopped, without running its code
    /// (`ExecutionAborted`): a `once` call a crash cut off is settled as interrupted first.
    pub fn abort(
        &mut self,
        id: ExecutionId,
        console: Vec<String>,
    ) -> theseus_ledger::Result<RunOutcome> {
        for call in self.ledger.journal(id)? {
            if call.state == JournalState::Intent && call.grade == Grade::Once {
                let result = CallResult::Err(interrupted(&call.key.name, call.seq));
                self.ledger.commit_done(id, call.seq, &result.to_value())?;
                emit(
                    &mut self.subscribers,
                    Event::JournalInterrupted {
                        execution: id,
                        seq: call.seq,
                    },
                );
            }
        }
        let outcome = RunOutcome::Failed {
            error: ScriptError::new(STOPPED, "its run was stopped before the script ended"),
            console,
        };
        self.ledger.finish(
            id,
            Status::Failed,
            &serde_json::to_value(&outcome).expect("outcome serializes"),
        )?;
        emit(
            &mut self.subscribers,
            Event::ExecutionEnd {
                execution: id,
                outcome: outcome.clone(),
            },
        );
        Ok(outcome)
    }

    /// The sovereign answers a petition; its execution becomes resumable.
    pub fn answer(&mut self, petition: PetitionId, text: &str) -> theseus_ledger::Result<()> {
        // a script reads a verdict as the one word; the words that came with it are on its console
        let said = match Verdict::said(text) {
            Some((verdict, _)) if self.ledger.petition(petition)?.asks_verdict() => verdict.word(),
            _ => text,
        };
        let result = CallResult::Ok(Value::String(said.to_owned()));
        let p = self.ledger.answer(petition, text, &result.to_value())?;
        emit(
            &mut self.subscribers,
            Event::SovereignAnswer {
                execution: p.execution,
                seq: p.seq,
                petition,
                result,
            },
        );
        Ok(())
    }
}

/// Where work that began in `dir` goes on: `None` in this process's own folder. `Err`: it is gone,
/// and the work would touch other files than it means to anywhere else.
pub fn elsewhere(dir: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    let Some(dir) = dir else { return Ok(None) };
    if !dir.is_dir() {
        return Err(format!(
            "it began in the folder {}, which is not there any more; it goes on only there",
            dir.display()
        ));
    }
    let same = std::env::current_dir().is_ok_and(|here| here == dir);
    Ok((!same).then_some(dir))
}

fn diverge(
    ledger: &Ledger,
    subscribers: &mut [Subscriber],
    id: ExecutionId,
    outcome: RunOutcome,
) -> theseus_ledger::Result<RunOutcome> {
    let RunOutcome::Diverged { seq, expected, got } = &outcome else {
        unreachable!("diverge takes a Diverged outcome")
    };
    ledger.finish(
        id,
        Status::Diverged,
        &serde_json::to_value(&outcome).expect("outcome serializes"),
    )?;
    emit(
        subscribers,
        Event::ExecutionDiverged {
            execution: id,
            seq: *seq,
            expected: expected.clone(),
            got: got.clone(),
        },
    );
    Ok(outcome)
}

/// Why a pass stopped before the script ended on its own.
enum Stop {
    Report(Report),
    BadReport(ScriptError),
    Parked {
        petition: PetitionId,
        question: String,
    },
    Diverged(RunOutcome),
    Stopped,
    /// The ledger failed: no effect may follow. The execution stays `running` for a later resume.
    Broken(theseus_ledger::Error),
}

/// What `petition.ask` was given.
struct Asked {
    question: Phrase,
    options: Vec<String>,
}

impl Asked {
    /// Most answers a question offers, and the longest of them in characters: each is a button.
    const OPTIONS: usize = 6;
    const OPTION: usize = 60;

    fn read(arg: Option<&Value>) -> Result<Asked, String> {
        let needs = "needs { question: string, options?: string[] }";
        let given = arg.ok_or(needs)?;
        // what Theseus asks itself comes in every language of the bridge
        let question = Phrase::deserialize(&given["question"]).map_err(|_| needs)?;
        let options = match &given["options"] {
            Value::Null => Vec::new(),
            Value::Array(all) => all
                .iter()
                .map(|o| o.as_str().map(|o| o.trim().to_owned()).ok_or(needs))
                .collect::<Result<_, _>>()?,
            _ => return Err(needs.into()),
        };
        if options.is_empty() {
            return Ok(Asked { question, options });
        }
        if !(2..=Self::OPTIONS).contains(&options.len()) {
            return Err(format!(
                "takes 2 to {} options; leave them out when any answer will do",
                Self::OPTIONS
            ));
        }
        for (i, o) in options.iter().enumerate() {
            if o.is_empty() || o.chars().count() > Self::OPTION || o.contains(char::is_control) {
                return Err(format!(
                    "takes options of 1 to {} characters on one line, not {o:?}",
                    Self::OPTION
                ));
            }
            if options[..i]
                .iter()
                .any(|p| p.to_lowercase() == o.to_lowercase())
            {
                return Err(format!("was given the option {o:?} twice"));
            }
        }
        Ok(Asked { question, options })
    }
}

/// One run of an execution's code: the host the script calls into.
struct Pass<'e> {
    ledger: &'e Ledger,
    canon: Option<&'e Canon>,
    policy: &'e dyn Policy,
    grant: &'e Grant,
    author: ProposalAuthor,
    lang: Lang,
    stopped: &'e dyn Fn() -> bool,
    dir: Option<PathBuf>,
    subscribers: &'e mut Vec<Subscriber>,
    shield: &'e Shield,
    background: &'e effects::Background,
    execution: Execution,
    seq: Seq,
    stop: Option<Stop>,
}

impl Host for Pass<'_> {
    fn call(&mut self, name: &str, args: Value) -> Reply {
        if self.stop.is_some() {
            return Reply::Halt;
        }
        // Not even a report: a script that goes on after its effect was cut short would report
        // on what did not happen.
        if (self.stopped)() {
            self.stop = Some(Stop::Stopped);
            return Reply::Halt;
        }
        match self.step(name, args) {
            Ok(reply) => reply,
            Err(e) => {
                self.stop = Some(Stop::Broken(e));
                Reply::Halt
            }
        }
    }

    fn halted(&self) -> bool {
        (self.stopped)()
    }
}

fn interrupted(name: &str, seq: Seq) -> ScriptError {
    ScriptError::new(
        "Interrupted",
        format!(
            "{name} (call #{seq}) was cut off by a crash and may or may not have taken effect; check before retrying"
        ),
    )
}

impl Pass<'_> {
    fn emit(&mut self, event: Event) {
        emit(self.subscribers, event);
    }

    fn step(&mut self, name: &str, args: Value) -> theseus_ledger::Result<Reply> {
        let Some(f) = lookup(name) else {
            return Ok(Reply::Throw(ScriptError::new(
                "TypeError",
                format!("{name} is not a host function"),
            )));
        };
        let args = match args {
            Value::Array(a) => a,
            other => vec![other],
        };
        let granted = self.grant.allows(f);
        // Argument shapes the engine itself relies on are checked before a seq is spent.
        let (grade, asked) = match f.kind {
            // `report` never returns, so a malformed one ends the execution as failed.
            Kind::Report => {
                self.stop = Some(match self.parse_report(&args) {
                    Ok(report) => Stop::Report(report),
                    Err(error) => Stop::BadReport(error),
                });
                return Ok(Reply::Halt);
            }
            // Refused whatever its arguments: a call the role may not make is not read.
            Kind::Park if !granted => (Grade::Park, None),
            Kind::Park => match Asked::read(args.first()) {
                Ok(asked) => (Grade::Park, Some(asked)),
                Err(why) => {
                    return Ok(Reply::Throw(ScriptError::new(
                        "TypeError",
                        format!("petition.ask {why}"),
                    )));
                }
            },
            Kind::Effect(rule, _) => (rule.grade(&args), None),
        };

        self.seq += 1;
        let seq = self.seq;
        let id = self.execution.id;
        let key = CallKey {
            name: name.to_owned(),
            args_hash: args_hash(&args),
        };

        let Some(entry) = self.ledger.journal_entry(id, seq)? else {
            if !granted {
                let refusal = ScriptError::new(
                    "NotGranted",
                    format!(
                        "{name} is not granted to the {} role, so it is not among your declarations",
                        self.execution.role
                    ),
                );
                return self.settle(seq, &key, grade, refusal);
            }
            return self.fresh(f, &args, seq, key, grade, asked);
        };
        if entry.key != key {
            let outcome = RunOutcome::Diverged {
                seq,
                expected: Some(entry.key),
                got: Some(key),
            };
            self.stop = Some(Stop::Diverged(diverge(
                self.ledger,
                self.subscribers,
                id,
                outcome,
            )?));
            return Ok(Reply::Halt);
        }
        match (entry.state, grade) {
            (JournalState::Done, _) => {
                let stored = entry.result.unwrap_or(Value::Null);
                let result: CallResult = serde_json::from_value(stored).map_err(|e| {
                    theseus_ledger::Error::Invalid(format!("exec/{}#{seq}: bad result: {e}", id.0))
                })?;
                self.emit(Event::JournalReplay {
                    execution: id,
                    seq,
                    result: result.clone(),
                });
                Ok(result.reply())
            }
            (JournalState::Intent, Grade::Pure | Grade::Safe) => self.perform(f, &args, seq),
            (JournalState::Intent, Grade::Once) => {
                let result = CallResult::Err(interrupted(name, seq));
                self.ledger.commit_done(id, seq, &result.to_value())?;
                self.emit(Event::JournalInterrupted { execution: id, seq });
                Ok(result.reply())
            }
            // A park intent commits together with its petition and the parked status, and the
            // answer completes it, so a running execution never holds one.
            (JournalState::Intent, Grade::Park) => Err(theseus_ledger::Error::Invalid(format!(
                "exec/{}#{seq}: park intent without an answer in a running execution",
                id.0
            ))),
        }
    }

    /// A call the journal has not seen: ask the policy, commit the intent, then act.
    fn fresh(
        &mut self,
        f: &HostFn,
        args: &[Value],
        seq: Seq,
        key: CallKey,
        grade: Grade,
        asked: Option<Asked>,
    ) -> theseus_ledger::Result<Reply> {
        let id = self.execution.id;
        let earlier = self.ledger.petition_at(id, seq)?;
        let decision = self.policy.before_effect(
            &HostCall {
                name: f.name,
                args,
                seq,
            },
            grade,
            &RunCtx {
                execution: &self.execution,
                answer: earlier.as_ref().and_then(|p| p.answer.as_deref()),
            },
        );
        match decision {
            Decision::Deny { reason } => {
                self.settle(seq, &key, grade, ScriptError::new("Denied", reason))
            }
            Decision::Park { question } => {
                let options = VERDICTS.map(str::to_owned);
                let petition = self
                    .ledger
                    .park(id, seq, question.as_str(), None, &options)?;
                self.emit(Event::ExecutionParked {
                    execution: id,
                    seq,
                    petition,
                });
                self.stop = Some(Stop::Parked { petition, question });
                Ok(Reply::Halt)
            }
            Decision::Allow => match asked {
                Some(Asked { question, options }) => {
                    let intent = Some((&key, Grade::Park));
                    let said = question.en().to_owned();
                    let petition = self.ledger.park(id, seq, question, intent, &options)?;
                    self.emit(Event::JournalIntent {
                        execution: id,
                        seq,
                        name: key.name,
                        grade,
                    });
                    self.emit(Event::ExecutionParked {
                        execution: id,
                        seq,
                        petition,
                    });
                    self.stop = Some(Stop::Parked {
                        petition,
                        question: said,
                    });
                    Ok(Reply::Halt)
                }
                None => {
                    self.ledger.commit_intent(id, seq, &key, grade)?;
                    self.emit(Event::JournalIntent {
                        execution: id,
                        seq,
                        name: key.name,
                        grade,
                    });
                    self.perform(f, args, seq)
                }
            },
        }
    }

    /// A call refused before any effect, journaled done with the refusal as its result.
    fn settle(
        &mut self,
        seq: Seq,
        key: &CallKey,
        grade: Grade,
        refusal: ScriptError,
    ) -> theseus_ledger::Result<Reply> {
        let id = self.execution.id;
        let result = CallResult::Err(refusal);
        self.ledger
            .commit_settled(id, seq, key, grade, &result.to_value())?;
        self.emit(Event::JournalOutcome {
            execution: id,
            seq,
            result: result.clone(),
        });
        Ok(result.reply())
    }

    /// The effect, then its outcome. The intent is already committed.
    fn perform(&mut self, f: &HostFn, args: &[Value], seq: Seq) -> theseus_ledger::Result<Reply> {
        let Kind::Effect(_, handler) = f.kind else {
            unreachable!("only effects are performed")
        };
        let id = self.execution.id;
        let call = Call {
            ledger: self.ledger,
            canon: self.canon,
            execution: &self.execution,
            seq,
            author: self.author,
            lang: self.lang,
            stopped: self.stopped,
            dir: self.dir.as_deref(),
            shield: self.shield,
            background: self.background,
            note: Cell::default(),
        };
        let result = match handler(&call, args) {
            Ok(v) => CallResult::Ok(v),
            Err(e) => CallResult::Err(e),
        };
        let note = call.note.take();
        self.emit(Event::JournalEffect {
            execution: id,
            seq,
            result: result.clone(),
        });
        let mut stored = result.to_value();
        if let Some(note) = note {
            stored[NOTE] = Value::String(note);
        }
        self.ledger.commit_done(id, seq, &stored)?;
        self.emit(Event::JournalOutcome {
            execution: id,
            seq,
            result: result.clone(),
        });
        Ok(result.reply())
    }

    fn parse_report(&self, args: &[Value]) -> Result<Report, ScriptError> {
        let report: Report = serde_json::from_value(args.first().cloned().unwrap_or(Value::Null)).map_err(|e| {
            ScriptError::new(
                "TypeError",
                format!("report needs {{ status: \"done\" | \"partial\" | \"blocked\" | \"failed\", summary, evidence? }}: {e}"),
            )
        })?;
        for r in &report.evidence {
            let exists = self
                .ledger
                .origin_of(r)
                .map_err(|e| ScriptError::new("LedgerError", e.to_string()))?;
            if exists.is_none() {
                return Err(ScriptError::new(
                    "Uncited",
                    format!("evidence {r} does not exist"),
                ));
            }
        }
        Ok(report)
    }
}
