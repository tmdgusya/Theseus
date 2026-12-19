//! `theseus run`: a Task, a Run, and the agent loop wired to the host engine and the ledger.

use std::cell::RefCell;
use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{Value, json};
use theseus_ai::{CancellationToken, Message};
use theseus_host::canon::Canon;
use theseus_host::ledger::{
    EntryKind, ExecutionId, Ledger, NewRun, NewTask, Origin, PlankSet, RunId, Status, Task,
    TaskStatus,
};
use theseus_host::{
    Completion, Engine, Grant, Launch, RunOutcome, Sovereign, Yolo, host_api_hash, servable,
};
use theseus_loop::{
    Agent, Config, Entry, Executed, Executor, Exit, LoopEvent, RunCall, RunOutput, StopReason,
    ToolError, Transcript,
};

use crate::Sink;
use crate::model;

const SYSTEM: &str = "\
You are one of Theseus's crew, working a single Task. You act only by calling the `run` tool with a \
TypeScript script. Every host call a script makes is journaled: after a crash the script is run again \
from the top and calls already made are answered from the journal, so write each script as a plan you \
would be content to see replayed.

- `thread.task()` tells you your Task and the thread from it up to the Vision. The Canon (`canon.*`) \
  holds the World's knowledge; you can only propose changes to it.
- Errors come back as data. Look at them; never hide one.
- Log what matters with `log.write`, citing the records you speak of. Put numbers and ids in \
  `{ref.field}` placeholders; the engine fills them from the cited record.
- What only the sovereign may decide goes through `petition.ask`; the run waits for the answer.
- Finish by calling `report({ status, summary })` with `done`, `partial`, `blocked` or `failed`. \
  Report what happened, not what you hoped.";

/// Which binary this is: the `binary` plank.
pub const BINARY: &str = env!("THESEUS_GIT_SHA");

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Human-readable progress on stdout.
    Print,
    /// Every event as a JSON line on stdout.
    Json,
}

pub struct RunArgs {
    pub goal: String,
    pub serves: Option<String>,
    pub model: String,
    pub role: String,
}

/// Where a run reads and writes, and how it reports.
pub struct Setup<'a> {
    pub db: &'a Path,
    pub catalog: Option<&'a Path>,
    pub max_turns: u32,
    pub mode: Mode,
    pub sink: Rc<RefCell<Sink>>,
}

#[derive(Debug)]
pub struct Failure(pub String);

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Failure {}

fn fail(e: impl fmt::Display) -> Failure {
    Failure(e.to_string())
}

/// Creates the Task and the Run, then drives the loop.
pub async fn start(args: RunArgs, world: &Path, setup: &Setup<'_>) -> Result<Exit, Failure> {
    let ledger = Ledger::open(setup.db).map_err(fail)?;
    let world = std::fs::canonicalize(world).map_err(|e| {
        Failure(format!(
            "{}: {e}; a Task must serve a Goal in a World",
            world.display()
        ))
    })?;
    let canon = Canon::open(&world).map_err(|e| Failure(format!("{}: {e}", world.display())))?;
    let serves = match args.serves {
        Some(id) => {
            let c = canon.bundle().read(&id).ok_or_else(|| {
                Failure(format!(
                    "--serves {id}: not a concept in {}",
                    world.display()
                ))
            })?;
            if !servable(c) {
                return Err(Failure(format!(
                    "--serves {id}: a {} is not a Goal or the Vision; a Task serves a Goal",
                    c.ty.as_deref().unwrap_or("concept without a type")
                )));
            }
            id
        }
        // No Goal named: the Task serves the Vision itself, and says so in its briefing.
        None => canon
            .bundle()
            .concepts()
            .find(|c| c.is_type("World"))
            .or_else(|| canon.bundle().concepts().find(|c| c.is_vision()))
            .map(|c| c.id.to_string())
            .ok_or_else(|| {
                Failure(format!(
                    "{} has no Vision; pass --serves <goal>",
                    world.display()
                ))
            })?,
    };
    let spec = model::canonical_spec(&args.model).map_err(Failure)?;
    let resolved = model::resolve(&spec, setup.catalog, 0).map_err(Failure)?;
    let task = ledger
        .create_task(&NewTask {
            title: args.goal,
            serves,
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .map_err(fail)?;
    let mut planks = planks(&args.role, &resolved);
    planks
        .0
        .insert("host-api".into(), host_api_hash(&Grant::All));
    let run = ledger
        .create_run(&NewRun {
            task,
            origin: Origin::Waking,
            role: args.role,
            model: spec,
            plank_set: planks,
            world: Some(world.display().to_string()),
        })
        .map_err(fail)?;
    drive(run, setup).await
}

/// The planks every execution of a run carries, beside the engine's own.
fn planks(role: &str, model: &model::Resolved) -> PlankSet {
    let mut planks = PlankSet::default();
    planks.0.insert("binary".into(), BINARY.into());
    planks
        .0
        .insert("theseus".into(), env!("CARGO_PKG_VERSION").into());
    planks.0.insert("role".into(), role.into());
    planks.0.insert("model".into(), model.reference.clone());
    if let Some(hash) = &model.turns_hash {
        planks.0.insert("mock-turns".into(), hash.clone());
    }
    planks
}

/// The first user message: the Task and its thread.
fn briefing(task: &Task, canon: Option<&Canon>) -> String {
    let mut out = format!("Your Task is {} \"{}\".\n", task.id, task.title);
    match canon {
        Some(canon) => {
            let bundle = canon.bundle();
            let title = bundle
                .read(&task.serves)
                .and_then(|c| c.title.clone())
                .unwrap_or_default();
            out.push_str(&format!("It serves {} \"{title}\".\n", task.serves));
            if let Some(why) = bundle.why(&task.serves) {
                out.push_str(&format!("The thread to the Vision: {why}\n"));
            }
        }
        None => out.push_str(&format!(
            "It serves {} (the World is not loaded).\n",
            task.serves
        )),
    }
    out.push_str(
        "Read more with thread.task() and canon.*, do the work with run, and end with report.",
    );
    out
}

/// Runs (or resumes) the loop of `run` until it ends or waits on the sovereign.
pub async fn drive(run_id: RunId, setup: &Setup<'_>) -> Result<Exit, Failure> {
    let ledger = Ledger::open(setup.db).map_err(fail)?;
    let run = ledger.run(run_id).map_err(fail)?;
    let task = ledger.task(run.task).map_err(fail)?;
    let canon = match &run.world {
        Some(world) => Some(Rc::new(
            Canon::open(PathBuf::from(world)).map_err(|e| Failure(format!("{world}: {e}")))?,
        )),
        None => None,
    };
    let answered = ledger
        .session(run_id)
        .map_err(fail)?
        .iter()
        .filter(|e| e.kind == EntryKind::Message && e.body["role"] == "assistant")
        .count();
    let resolved = model::resolve(&run.model, setup.catalog, answered).map_err(Failure)?;

    let mut engine = Engine::new(Ledger::open(setup.db).map_err(fail)?);
    engine.planks = planks(&run.role, &resolved);
    if let Some(canon) = &canon {
        engine.canon = Some(canon.clone());
        engine.policy = Box::new(Sovereign {
            canon: canon.clone(),
            then: Box::new(Yolo),
        });
    }
    let sink = setup.sink.clone();
    engine.subscribe(move |event| sink.borrow_mut().emit(event));

    let config = Config {
        max_turns: setup.max_turns,
        ..Config::new(SYSTEM, engine.declarations())
    };
    let mut agent = Agent::new(resolved.client, resolved.model, config);
    let sink = setup.sink.clone();
    let mode = setup.mode;
    agent.subscribe(move |event| {
        sink.borrow_mut().emit(event);
        if mode == Mode::Print {
            print_event(event);
        }
    });
    let prompt = briefing(&task, canon.as_deref());
    let mut executor = HostExecutor {
        engine,
        run: run_id,
        origin: run.origin,
        role: run.role.clone(),
        model: run.model.clone(),
    };
    let mut transcript = LedgerTranscript {
        ledger: &ledger,
        run: run_id,
    };
    let outcome = agent
        .run(&mut transcript, &mut executor, &prompt)
        .await
        .map_err(fail)?;
    if let Exit::Ended(StopReason::Concluded { value, .. }) = &outcome.exit
        && let Some(status) = value
            .pointer("/report/status")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<TaskStatus>().ok())
    {
        ledger.set_task_status(task.id, status).map_err(fail)?;
    }
    if setup.mode == Mode::Print {
        print_exit(&ledger, run_id, &outcome.exit);
    }
    Ok(outcome.exit)
}

/// A run's transcript, in the ledger's append-only `session_entries`.
struct LedgerTranscript<'a> {
    ledger: &'a Ledger,
    run: RunId,
}

impl Transcript for LedgerTranscript<'_> {
    type Error = Failure;

    fn load(&self) -> Result<Vec<Entry>, Failure> {
        self.ledger
            .session(self.run)
            .map_err(fail)?
            .into_iter()
            .map(|e| match e.kind {
                EntryKind::Message => serde_json::from_value(e.body).map(Entry::Message),
                EntryKind::End => serde_json::from_value(e.body).map(Entry::End),
            })
            .collect::<Result<_, _>>()
            .map_err(|e| Failure(format!("{}: unreadable transcript entry: {e}", self.run)))
    }

    fn append(&mut self, entries: &[Entry]) -> Result<(), Failure> {
        let rows: Vec<(EntryKind, Value)> = entries
            .iter()
            .map(|e| match e {
                Entry::Message(m) => (EntryKind::Message, json!(m)),
                Entry::End(r) => (EntryKind::End, json!(r)),
            })
            .collect();
        self.ledger.append_session(self.run, &rows).map_err(fail)
    }
}

/// Runs a `run` call as an execution bound to the call id: the first request creates and runs
/// it, a later one (after a crash, or once a petition is answered) resumes it or reads its
/// stored outcome. A script never runs twice for one call.
struct HostExecutor {
    engine: Engine,
    run: RunId,
    origin: Origin,
    role: String,
    model: String,
}

impl HostExecutor {
    fn execute_now(&mut self, call: &RunCall) -> Result<Executed, Failure> {
        let launch = Launch {
            code: call.code.clone(),
            origin: self.origin,
            role: self.role.clone(),
            model: Some(model_alias(&self.model)),
            run_id: None,
        };
        let id = self
            .engine
            .start_call(launch, self.run, &call.id.0)
            .map_err(fail)?;
        let execution = self.engine.ledger.execution(id).map_err(fail)?;
        let outcome = match execution.status {
            Status::Running => self.engine.run(id).map_err(fail)?,
            Status::Parked => return Ok(Executed::Suspended),
            Status::Done | Status::Failed | Status::Diverged => {
                let stored = execution
                    .outcome
                    .ok_or_else(|| Failure(format!("{id} ended without an outcome")))?;
                serde_json::from_value(stored)
                    .map_err(|e| Failure(format!("{id}: unreadable outcome: {e}")))?
            }
        };
        Ok(match outcome {
            RunOutcome::Parked { .. } => Executed::Suspended,
            other => Executed::Finished(output(id, other)),
        })
    }
}

impl Executor for HostExecutor {
    type Error = Failure;

    fn execute(
        &mut self,
        call: &RunCall,
        _cancel: &CancellationToken,
    ) -> impl Future<Output = Result<Executed, Failure>> {
        let result = self.execute_now(call);
        async move { result }
    }
}

/// The short model name a signer carries: the alias, or `mock` for canned turns.
fn model_alias(spec: &str) -> String {
    if spec.starts_with("mock:") {
        "mock".into()
    } else {
        spec.into()
    }
}

/// What the model is told an execution produced.
fn output(id: ExecutionId, outcome: RunOutcome) -> RunOutput {
    let finished =
        |value: Value, console: Vec<String>, error: Option<ToolError>, concludes| RunOutput {
            reference: Some(id.to_string()),
            value,
            console,
            error,
            concludes,
        };
    match outcome {
        RunOutcome::Done {
            completion: Completion::Return(v),
            console,
        } => finished(v, console, None, false),
        RunOutcome::Done {
            completion: Completion::Report(r),
            console,
        } => finished(json!({ "report": r }), console, None, true),
        RunOutcome::Failed { error, console } => finished(
            Value::Null,
            console,
            Some(ToolError {
                name: error.name,
                message: error.message,
            }),
            false,
        ),
        RunOutcome::Diverged { seq, expected, got } => finished(
            Value::Null,
            Vec::new(),
            Some(ToolError {
                name: "Diverged".into(),
                message: format!(
                    "on replay, call #{seq} was {got:?} but the journal holds {expected:?}; the execution stopped and its journal is unchanged"
                ),
            }),
            false,
        ),
        RunOutcome::Parked { .. } => unreachable!("a parked execution suspends the call"),
    }
}

fn indent(text: &str, prefix: &str) -> String {
    text.lines()
        .map(|l| format!("{prefix}{l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn print_event(event: &LoopEvent) {
    match event {
        LoopEvent::AgentStart { resumed: true } => println!("… resuming"),
        LoopEvent::TurnStart { turn } => println!("── turn {turn}"),
        LoopEvent::MessageEnd {
            message: Message::Assistant(a),
        } => {
            let text = a.text();
            if !text.trim().is_empty() {
                println!("{}", indent(text.trim(), "  "));
            }
        }
        LoopEvent::ToolExecutionStart { call, code } => {
            println!("▶ run {call}");
            if let Some(code) = code {
                println!("{}", indent(code.trim(), "  │ "));
            }
        }
        LoopEvent::MessageEnd {
            message: Message::ToolResult {
                content, is_error, ..
            },
        } => {
            for c in content {
                if let theseus_ai::UserContent::Text { text } = c {
                    let mark = if *is_error { "✗" } else { "◀" };
                    let shown: String = text.chars().take(600).collect();
                    let more = if text.chars().count() > 600 {
                        " …"
                    } else {
                        ""
                    };
                    println!("{mark} {shown}{more}");
                }
            }
        }
        _ => {}
    }
}

fn print_exit(ledger: &Ledger, run: RunId, exit: &Exit) {
    match exit {
        Exit::Ended(StopReason::Concluded { call, value }) => {
            let report = &value["report"];
            println!(
                "■ {run} ended: {call} reported {} — {}",
                report["status"].as_str().unwrap_or("?"),
                report["summary"].as_str().unwrap_or("")
            );
        }
        Exit::Ended(StopReason::Stop) => {
            println!("■ {run} ended: the model stopped without a report")
        }
        Exit::Ended(StopReason::Budget { turns }) => {
            println!("■ {run} ended: the turn budget ({turns}) ran out")
        }
        Exit::Ended(StopReason::Error { error }) => println!("■ {run} ended: {error}"),
        Exit::Ended(StopReason::Aborted) => println!("■ {run} ended: aborted"),
        Exit::Suspended { call } => {
            let execution = ledger.call_execution(run, &call.0).ok().flatten();
            let open = ledger.open_petitions().unwrap_or_default();
            match open.iter().find(|p| Some(p.execution) == execution) {
                Some(p) => println!(
                    "⏸ {run} waits for the sovereign: {} asks {:?}\n  answer with: theseus answer {} \"<answer>\", then: theseus resume",
                    p.id, p.question, p.id.0
                ),
                None => println!("⏸ {run} waits on {call}"),
            }
        }
    }
}
