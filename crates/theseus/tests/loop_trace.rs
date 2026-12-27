//! Agent loop trace validation against `spec/AgentLoop.tla`, on real runs.
//!
//! Binary scenarios drive `theseus run` on canned model turns: several calls in one message,
//! thrown and malformed scripts, a report before the last call, a final answer, the turn budget,
//! a provider failure, petitions. Each runs once clean, then once per loop event of each of its
//! processes with `THESEUS_CRASH_AT` aborting right after that event, and is resumed (its
//! petitions answered) until the run ends. The binary never steers or aborts a run here, so in-process
//! scenarios drive theseus-loop's `Agent` itself, steering and aborting after chosen events, and
//! metering it against a spend budget that runs out.
//!
//! With `THESEUS_TRACE_OUT=<file>`, `export_loop_traces` writes each scenario's loop events and
//! the transcript its run ended with as TLA+ definitions (`TraceNames`, `Traces`, `Durable`) for
//! `spec/AgentLoopTrace.tla`; `spec/loop-trace-check.sh` splices them in and checks them with TLC.
//! `THESEUS_TRACE_SET=sample` writes only the traces kept in `AgentLoopTrace.tla` itself. With
//! `THESEUS_LOOP_GAPS_OUT=<dir>` it also writes the scenarios in which the loop is known to break
//! the spec, one block each, which the script expects TLC to reject.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use theseus_ai::{AiError, CancellationToken, Client, Message, MockApi, MockEnd, MockTurn};
use theseus_host::ledger::{EntryKind, Ledger, RunId, RunStatus};
use theseus_loop::{
    Agent, Config, Entry, Executed, Executor, Meter, MeterError, RunCall, RunOutput, Spent,
    StopReason, ToolError, Transcript, TurnLimit,
};

/// Events after which an in-process run is taken to loop forever; every scenario has fewer than 40.
const RUNAWAY: usize = 200;

/// The events `spec/AgentLoopTrace.tla` matches. `MessageUpdate` (the stream) commits nothing.
const LOOP_EVENTS: [&str; 8] = [
    "AgentStart",
    "TurnStart",
    "MessageStart",
    "MessageEnd",
    "ToolExecutionStart",
    "ToolExecutionEnd",
    "TurnEnd",
    "AgentEnd",
];

struct Trace {
    name: String,
    /// Loop events in order, with `{"event":"Crash"}` where a process died and `Steer` or `Abort`
    /// where the user steered or aborted.
    events: Vec<Value>,
    /// The most turns the run was allowed; one of `Limits` in `spec/AgentLoopTrace.cfg`.
    limit: Option<u32>,
    /// How many of its messages a run before it wrote.
    trunk: usize,
    /// The run's messages at the end, as the transcript stores them.
    messages: Vec<Value>,
    /// Its end entry's reason, `none` without one.
    end: String,
}

// ── the binary ──────────────────────────────────────────────────────────────────────────────

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A World in git whose Goal serves its Vision, and a notes file for scripts to read.
fn world() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path().join("world");
    write(
        &w,
        "world.md",
        "---\ntype: World\ntitle: Notes\nstatus: stable\ntheseus:\n  vision: Keep the notes tidy.\n---\n\n# Notes\n",
    );
    write(
        &w,
        "goals/voyage.md",
        "---\ntype: Goal\ntitle: Sorted notes\nstatus: stable\ntheseus:\n  horizon: voyage\n  relations:\n    - {rel: serves, to: ../world.md}\n---\n\nSort the notes.\n",
    );
    write(dir.path(), "notes.txt", "pear\napple\nfig\n");
    git(dir.path(), &["init", "--quiet", "--initial-branch=main"]);
    git(dir.path(), &["config", "user.name", "Test"]);
    git(
        dir.path(),
        &["config", "user.email", "test@example.invalid"],
    );
    git(dir.path(), &["config", "commit.gpgsign", "false"]);
    git(dir.path(), &["add", "world"]);
    git(dir.path(), &["commit", "--quiet", "-m", "seed"]);
    dir
}

/// One `theseus` process, core dumps off for the injected abort. Returns whether it was aborted.
fn theseus(dir: &Path, args: &[&str], crash: Option<&str>) -> bool {
    let bin = env!("CARGO_BIN_EXE_theseus");
    let prlimit = Command::new("prlimit")
        .arg("--version")
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    // A process that hangs is killed after a minute, and fails the scenario below.
    let mut cmd = Command::new("timeout");
    cmd.args(["--signal=KILL", "60"]);
    if prlimit {
        cmd.args(["prlimit", "--core=1", "--"]);
    }
    cmd.arg(bin);
    cmd.args(args)
        .args(["--db", "ledger.db", "--events", "events.jsonl"])
        .current_dir(dir)
        .env_remove("THESEUS_UNDER")
        .env_remove("THESEUS_CRASH_AT");
    if let Some(at) = crash {
        cmd.env("THESEUS_CRASH_AT", at);
    }
    let out = cmd.output().unwrap();
    let aborted = out.status.signal() == Some(6) || out.status.code() == Some(134);
    // A run that ended by its budget or a provider failure exits 1, and says nothing on stderr.
    assert!(
        aborted || out.status.success() || (out.status.code() == Some(1) && out.stderr.is_empty()),
        "theseus {args:?} ({crash:?}): {}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    aborted
}

struct Canned {
    name: &'static str,
    turns: Value,
    /// `--max-turns`.
    limit: Option<u32>,
}

fn canned() -> Vec<Canned> {
    vec![
        Canned {
            name: "a petition, answered between processes",
            turns: json!([
                { "run": ["return (await fs.read('notes.txt')).trim().split('\\n').length;"] },
                { "run": ["const a = await petition.ask({ question: 'Sort them?' });\nreport({ status: 'done', summary: a });"] }
            ]),
            limit: None,
        },
        Canned {
            name: "a petition after a finished call of the same message",
            turns: json!([
                { "run": ["return 1;", "return await petition.ask({ question: 'Go on?' });"] },
                { "run": ["report({ status: 'done', summary: 'asked' });"] }
            ]),
            limit: None,
        },
        Canned {
            name: "three calls: thrown, fine, malformed",
            turns: json!([
                { "run": ["throw new Error('boom');", "return 2;"],
                  "calls": [{ "name": "run", "arguments": {} }] },
                { "run": ["report({ status: 'partial', summary: 'one of three' });"] }
            ]),
            limit: None,
        },
        Canned {
            name: "a report before the last call",
            turns: json!([
                { "run": ["report({ status: 'done', summary: 'early' });", "return 2;"] }
            ]),
            limit: None,
        },
        Canned {
            name: "a final answer without a call",
            turns: json!([
                { "run": ["return 1;"] },
                { "text": "Nothing left to do." }
            ]),
            limit: None,
        },
        Canned {
            name: "a limit on turns is reached",
            turns: json!([
                { "run": ["return 1;"] },
                { "run": ["return 2;"] },
                { "run": ["return 3;"] },
                { "run": ["return 4;"] }
            ]),
            limit: Some(3),
        },
        Canned {
            name: "the model fails on the second turn",
            turns: json!([{ "run": ["return 1;"] }]),
            limit: None,
        },
    ]
}

/// A crash planned for the `process`-th `run` or `resume` (from 0), right after `at`
/// (`<Event>:<n>`, the n-th event of that name the process emits).
#[derive(Clone)]
struct Crash {
    process: usize,
    at: String,
}

/// Runs `c` to its end: `theseus run`, then while the run is open, an answer to every open
/// petition and `theseus resume`.
fn sail(c: &Canned, crash: Option<&Crash>) -> Trace {
    let dir = world();
    let d = dir.path();
    std::fs::write(d.join("turns.json"), c.turns.to_string()).unwrap();
    let model = format!("mock:{}", d.join("turns.json").display());
    let limit = c.limit.map(|n| n.to_string());
    let name = match crash {
        None => c.name.to_owned(),
        Some(k) => format!("{}; crash after {} of process {}", c.name, k.at, k.process),
    };
    let mut events = Vec::new();
    let mut read = 0;
    for process in 0..12 {
        let mut args: Vec<&str> = if process == 0 {
            vec![
                "run",
                "Trace the loop",
                "--serves",
                "goals/voyage.md",
                "--model",
                &model,
            ]
        } else {
            vec!["resume"]
        };
        if let Some(limit) = &limit {
            args.extend(["--max-turns", limit]);
        }
        let at = crash
            .filter(|k| k.process == process)
            .map(|k| k.at.as_str());
        let crashed = theseus(d, &args, at);
        let lines: Vec<Value> = std::fs::read_to_string(d.join("events.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).expect("an event line is JSON"))
            .collect();
        events.extend(
            lines[read..]
                .iter()
                .filter(|e| LOOP_EVENTS.contains(&e["event"].as_str().unwrap_or_default()))
                .cloned(),
        );
        read = lines.len();
        if crashed {
            events.push(json!({ "event": "Crash" }));
        }
        assert_eq!(crashed, at.is_some(), "{name}: the planned crash fired");
        let ledger = Ledger::open(&d.join("ledger.db")).unwrap();
        if ledger.run(RunId(1)).unwrap().status == RunStatus::Ended {
            let mut messages = Vec::new();
            let mut end = "none".to_owned();
            for e in ledger.session(RunId(1)).unwrap() {
                match e.kind {
                    EntryKind::Message => messages.push(e.body),
                    EntryKind::End => end = reason(&e.body),
                }
            }
            return Trace {
                name,
                limit: c.limit,
                trunk: 0,
                events,
                messages,
                end,
            };
        }
        for p in ledger.open_petitions().unwrap() {
            assert!(!theseus(d, &["answer", &p.id.0.to_string(), "yes"], None));
        }
    }
    panic!("{name}: the run did not end after 12 processes");
}

/// Why a loop ended, in AgentLoop's words, which tell the two limits apart.
fn reason(stop: &Value) -> String {
    match stop["reason"].as_str().unwrap() {
        "budget" if stop.get("spend").is_some() => "spend",
        "budget" => "turns",
        other => other,
    }
    .to_owned()
}

/// A crash after every loop event of every process of a clean run.
fn crashes(clean: &Trace) -> Vec<Crash> {
    let mut out = Vec::new();
    let mut process = 0;
    let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
    for (i, e) in clean.events.iter().enumerate() {
        let name = e["event"].as_str().unwrap();
        if name == "AgentStart" && i > 0 {
            process += 1;
            counts.clear();
        }
        let n = counts.entry(name).or_default();
        *n += 1;
        out.push(Crash {
            process,
            at: format!("{name}:{n}"),
        });
    }
    out
}

// ── the loop in process ─────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
enum Act {
    Steer,
    Abort,
}

#[derive(Default)]
struct InProcess {
    name: &'static str,
    /// It goes on from a loop that a limit ended.
    goes_on: bool,
    limit: Option<u32>,
    turns: Vec<MockTurn>,
    /// After the n-th loop event of this name, the user does this.
    acts: Vec<(&'static str, u32, Act)>,
    /// A spend budget of this many model requests; `None`: unmetered.
    spend: Option<u32>,
}

/// A spend budget counted in requests: it runs out once `allowed` have gone out.
struct Requests {
    allowed: u32,
    spent: u32,
}

impl Meter for Requests {
    fn exhausted(&mut self) -> Result<Option<Value>, MeterError> {
        Ok((self.spent >= self.allowed).then(|| json!({ "requests": self.spent })))
    }

    fn spent(&mut self, _: &Spent<'_>) -> Result<(), MeterError> {
        self.spent += 1;
        Ok(())
    }
}

/// Runs `run` calls by their code: `throw` fails, `conclude` ends the loop, anything else
/// returns itself.
struct Fake;

impl Executor for Fake {
    type Error = std::io::Error;

    fn execute(
        &mut self,
        call: &RunCall,
        _cancel: &CancellationToken,
    ) -> impl Future<Output = Result<Executed, std::io::Error>> {
        let (value, error, concludes) = match call.code.as_str() {
            "throw" => (
                Value::Null,
                Some(ToolError {
                    name: "Error".into(),
                    message: "boom".into(),
                }),
                false,
            ),
            "conclude" => (json!({ "report": { "status": "done" } }), None, true),
            code => (json!(code), None, false),
        };
        let output = RunOutput {
            reference: None,
            value,
            console: Vec::new(),
            error,
            exits: Vec::new(),
            concludes,
        };
        async move { Ok(Executed::Finished(output)) }
    }
}

/// Turn `turn`'s `run` calls, with ids `t<turn>-<n>` as the binary's canned turns have.
fn calls(turn: u32, codes: &[&str]) -> MockTurn {
    codes
        .iter()
        .enumerate()
        .fold(MockTurn::new(), |t, (i, code)| {
            t.tool_call(format!("t{turn}-{}", i + 1), "run", json!({ "code": code }))
        })
}

fn text(s: &str) -> MockTurn {
    MockTurn::new().text(s)
}

fn in_process_scenarios() -> Vec<InProcess> {
    use Act::{Abort, Steer};
    vec![
        InProcess {
            name: "steer while a call runs",
            turns: vec![calls(1, &["1", "throw"]), text("noted")],
            acts: vec![("ToolExecutionStart", 1, Steer)],
            ..InProcess::default()
        },
        InProcess {
            name: "steer while the model answers",
            turns: vec![text("hello"), text("noted")],
            acts: vec![("MessageStart", 1, Steer)],
            ..InProcess::default()
        },
        InProcess {
            name: "a report waits for what was said",
            turns: vec![calls(1, &["conclude", "never"]), calls(3, &["conclude"])],
            acts: vec![("MessageStart", 1, Steer), ("ToolExecutionStart", 1, Steer)],
            ..InProcess::default()
        },
        InProcess {
            name: "steering left over at a report on the last turn",
            turns: vec![calls(1, &["1"]), calls(2, &["2"]), calls(3, &["conclude"])],
            acts: vec![("ToolExecutionStart", 3, Steer)],
            ..InProcess::default()
        },
        InProcess {
            name: "steering left over at a report that spent the last money",
            turns: vec![calls(1, &["conclude"])],
            acts: vec![("ToolExecutionStart", 1, Steer)],
            spend: Some(1),
            ..InProcess::default()
        },
        InProcess {
            name: "steering left over at a limit on turns",
            limit: Some(3),
            turns: vec![
                calls(1, &["1"]),
                calls(2, &["2"]),
                calls(3, &["3"]),
                calls(4, &["4"]),
            ],
            acts: vec![("TurnEnd", 3, Steer)],
            ..InProcess::default()
        },
        InProcess {
            name: "steering left over at a provider failure",
            turns: vec![
                calls(1, &["1"]),
                text("partial").end(MockEnd::Fail(AiError::Provider {
                    message: "overloaded".into(),
                })),
            ],
            acts: vec![("TurnEnd", 1, Steer)],
            ..InProcess::default()
        },
        InProcess {
            name: "abort while a call runs",
            turns: vec![calls(1, &["1", "2"])],
            acts: vec![("ToolExecutionStart", 1, Abort)],
            ..InProcess::default()
        },
        InProcess {
            name: "abort while the model streams",
            turns: vec![text("thinking").end(MockEnd::Hang)],
            acts: vec![("MessageUpdate", 1, Abort)],
            ..InProcess::default()
        },
        InProcess {
            name: "abort between turns",
            turns: vec![calls(1, &["1"]), calls(2, &["2"])],
            acts: vec![("TurnEnd", 1, Abort)],
            ..InProcess::default()
        },
        // The provider sends these answers in full after the abort; the loop takes neither.
        InProcess {
            name: "abort after an answer with a call has streamed",
            turns: vec![calls(1, &["1"])],
            acts: vec![("MessageUpdate", 1, Abort)],
            ..InProcess::default()
        },
        InProcess {
            name: "abort after a final answer has streamed",
            turns: vec![text("done")],
            acts: vec![("MessageUpdate", 1, Abort)],
            ..InProcess::default()
        },
        InProcess {
            name: "a spend budget runs out between turns",
            turns: vec![
                calls(1, &["1", "throw"]),
                calls(2, &["2"]),
                text("never asked"),
            ],
            spend: Some(2),
            ..InProcess::default()
        },
        InProcess {
            name: "steering left over at a spend budget",
            turns: vec![calls(1, &["1"]), text("never asked")],
            acts: vec![("ToolExecutionStart", 1, Steer)],
            spend: Some(1),
            ..InProcess::default()
        },
        InProcess {
            name: "no limit: the model finishes when it wants",
            turns: (1..=5)
                .map(|n| calls(n, &["1"]))
                .chain([text("done")])
                .collect(),
            ..InProcess::default()
        },
        InProcess {
            name: "a loop goes on from one that a limit ended, and takes its own turns",
            turns: vec![calls(1, &["1"]), calls(2, &["2"]), text("never asked")],
            goes_on: true,
            limit: Some(2),
            ..InProcess::default()
        },
    ]
}

/// What a loop that a limit ended left behind (AgentLoop.tla `Earlier`).
fn earlier() -> Vec<Entry> {
    let id = theseus_ai::ToolCallId("t0-1".into());
    let call = theseus_ai::ToolCall {
        id: id.clone(),
        name: "run".into(),
        arguments: json!({ "code": "0" }),
        opaque: None,
    };
    let answer = theseus_ai::AssistantMessage {
        content: vec![theseus_ai::AssistantContent::ToolCall(call.clone())],
        stop_reason: theseus_ai::StopReason::ToolUse,
        usage: theseus_ai::Usage::default(),
        model: MockApi::model().reference(),
        response_id: None,
    };
    [
        Message::user("go"),
        Message::Assistant(answer),
        Message::tool_result(&call, "0", false),
    ]
    .into_iter()
    .map(Entry::Message)
    .collect()
}

/// Scenarios in which the loop is known to break AgentLoop.tla; TLC must reject each. Each
/// should move to `in_process_scenarios` once fixed.
fn gaps() -> Vec<InProcess> {
    Vec::new()
}

/// A transcript that hands over what was said to the run, as many messages as one.
struct Told {
    entries: Vec<Entry>,
    said: Rc<RefCell<usize>>,
}

impl Transcript for Told {
    type Error = std::convert::Infallible;

    fn load(&self) -> Result<Vec<Entry>, Self::Error> {
        Ok(self.entries.clone())
    }

    fn append(&mut self, entries: &[Entry]) -> Result<(), Self::Error> {
        Transcript::append(&mut self.entries, entries)
    }

    fn append_heard(
        &mut self,
        entries: &[Entry],
        end: Option<StopReason>,
    ) -> Result<Vec<Entry>, Self::Error> {
        let mut all = entries.to_vec();
        match self.said.take() {
            0 => all.extend(end.map(Entry::End)),
            _ => all.push(Entry::Message(Message::user("also this"))),
        }
        self.append(&all)?;
        Ok(all)
    }
}

fn in_process(s: InProcess) -> Trace {
    let trunk = if s.goes_on { earlier() } else { Vec::new() };
    let begun = trunk.len();
    let mock = MockApi::new(s.turns);
    let mut agent = Agent::new(
        Client::new().with(mock),
        MockApi::model(),
        Config {
            turn_limit: s.limit.map(|turns| TurnLimit {
                turns,
                set_by: "the trace".into(),
            }),
            goes_on_from: trunk.len(),
            ..Config::new("You are traced.", "")
        },
    );
    if let Some(allowed) = s.spend {
        agent.meter(Requests { allowed, spent: 0 });
    }
    let log = Rc::new(RefCell::new(Vec::new()));
    let events = log.clone();
    let said = Rc::new(RefCell::new(0));
    let says = said.clone();
    let cancel = agent.cancel_token();
    let mut counts: HashMap<String, u32> = HashMap::new();
    let acts = s.acts;
    agent.subscribe(move |event| {
        let value = serde_json::to_value(event).unwrap();
        let name = value["event"].as_str().unwrap().to_owned();
        let n = counts.entry(name.clone()).or_default();
        *n += 1;
        let n = *n;
        if LOOP_EVENTS.contains(&name.as_str()) {
            events.borrow_mut().push(value);
        }
        // A loop that does not end within its budget is stopped, and its trace says so (no
        // AgentLoop step matches `Runaway`).
        if events.borrow().len() == RUNAWAY {
            cancel.cancel();
            events.borrow_mut().push(json!({ "event": "Runaway" }));
        }
        for &(at, nth, act) in &acts {
            if at == name && nth == n {
                let marker = match act {
                    Act::Steer => {
                        *says.borrow_mut() += 1;
                        "Steer"
                    }
                    Act::Abort => {
                        cancel.cancel();
                        "Abort"
                    }
                };
                events.borrow_mut().push(json!({ "event": marker }));
            }
        }
    });
    let mut transcript = Told {
        entries: trunk,
        said: said.clone(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime
        .block_on(agent.run(&mut transcript, &mut Fake, "go"))
        .unwrap();
    let mut events = log.take();
    // What the run left unheard is no event of the loop.
    if let Some(end) = events.iter_mut().rfind(|e| e["event"] == "AgentEnd") {
        end["left"] = json!(*said.borrow());
    }
    let mut messages = Vec::new();
    let mut end = "none".to_owned();
    for entry in transcript.entries {
        match entry {
            Entry::Message(m) => messages.push(serde_json::to_value(m).unwrap()),
            // beside the end, and no part of the transcript (AgentLoop.tla `cut`)
            Entry::Cut(_) => {}
            Entry::End(r) => end = reason(&serde_json::to_value(r).unwrap()),
        }
    }
    Trace {
        limit: s.limit,
        trunk: begun,
        name: format!("in process: {}", s.name),
        events,
        messages,
        end,
    }
}

// ── export ──────────────────────────────────────────────────────────────────────────────────

/// Runs `f` over `items` on every core, keeping their order.
fn in_parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<R>>> = Mutex::new(items.iter().map(|_| None).collect());
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(i) else { break };
                    let r = f(item);
                    results.lock().unwrap()[i] = Some(r);
                }
            });
        }
    });
    results
        .into_inner()
        .unwrap()
        .into_iter()
        .map(Option::unwrap)
        .collect()
}

/// Call ids numbered 1, 2, … in the order the run's assistant messages name them, as
/// AgentLoop numbers its calls. An id named twice keeps its first number.
fn numbering(messages: &[Value]) -> HashMap<String, u32> {
    let mut ids = HashMap::new();
    for m in messages.iter().filter(|m| m["role"] == "assistant") {
        for c in m["content"].as_array().unwrap() {
            if c["type"] == "tool_call" {
                let next = ids.len() as u32 + 1;
                ids.entry(c["id"].as_str().unwrap().to_owned())
                    .or_insert(next);
            }
        }
    }
    ids
}

/// A call's number; 0, which no call has, for an id the transcript never names.
fn number(ids: &HashMap<String, u32>, id: &Value) -> u32 {
    id.as_str().and_then(|s| ids.get(s)).copied().unwrap_or(0)
}

/// A message as (kind, id, calls): AgentLoop's `Msg`, with steering shown as `user`.
fn message(m: &Value, ids: &HashMap<String, u32>) -> (&'static str, u32, Vec<u32>) {
    match m["role"].as_str() {
        Some("user") => ("user", 0, Vec::new()),
        Some("assistant") => (
            "assistant",
            0,
            m["content"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| c["type"] == "tool_call")
                .map(|c| number(ids, &c["id"]))
                .collect(),
        ),
        Some("tool_result") => ("result", number(ids, &m["call_id"]), Vec::new()),
        other => panic!("a message with role {other:?}"),
    }
}

fn set(calls: &[u32]) -> String {
    let items: Vec<String> = calls.iter().map(u32::to_string).collect();
    format!("{{{}}}", items.join(", "))
}

/// An event as `[ev, kind, id, calls, n]`: `kind` is a message's kind, an end's reason or
/// `suspended`, or `fresh`/`resumed`; `id` a call; `n` a turn, or the steering handed back.
fn tla_event(e: &Value, ids: &HashMap<String, u32>) -> String {
    let ev = e["event"].as_str().unwrap();
    let (mut kind, mut id, mut calls, mut n) = (String::new(), 0, Vec::new(), 0);
    match ev {
        "AgentStart" => {
            kind = if e["resumed"] == true {
                "resumed"
            } else {
                "fresh"
            }
            .into()
        }
        "TurnStart" | "MessageStart" | "TurnEnd" => n = e["turn"].as_u64().unwrap(),
        "MessageEnd" => {
            let (k, i, c) = message(&e["message"], ids);
            (kind, id, calls) = (k.into(), i, c);
        }
        "ToolExecutionStart" | "ToolExecutionEnd" => id = number(ids, &e["call"]),
        "AgentEnd" => {
            let exit = &e["exit"];
            if exit["exit"] == "suspended" {
                kind = "suspended".into();
                id = number(ids, &exit["call"]);
            } else {
                kind = reason(exit);
            }
            n = e["left"].as_u64().unwrap_or(0);
        }
        _ => {}
    }
    format!(
        "[ev |-> \"{ev}\", kind |-> \"{kind}\", id |-> {id}, calls |-> {}, n |-> {n}]",
        set(&calls)
    )
}

fn tla_durable(t: &Trace, ids: &HashMap<String, u32>) -> String {
    let msgs: Vec<String> = t
        .messages
        .iter()
        .map(|m| {
            let (kind, id, calls) = message(m, ids);
            format!(
                "[kind |-> \"{kind}\", id |-> {id}, calls |-> {}]",
                set(&calls)
            )
        })
        .collect();
    format!(
        "  [end |-> \"{}\", msgs |-> <<{}>>]",
        t.end,
        msgs.join(", ")
    )
}

/// The TLA+ block `spec/AgentLoopTrace.tla` keeps between its TRACES markers.
fn block(traces: &[Trace]) -> String {
    let names: Vec<String> = traces.iter().map(|t| format!("  \"{}\"", t.name)).collect();
    let mut durable = Vec::new();
    let mut events = Vec::new();
    for t in traces {
        let ids = numbering(&t.messages);
        durable.push(tla_durable(t, &ids));
        let records: Vec<String> = t.events.iter().map(|e| tla_event(e, &ids)).collect();
        events.push(format!("  <<\n    {}\n  >>", records.join(",\n    ")));
    }
    let limits = traces.iter().map(|t| match t.limit {
        Some(turns) => turns.to_string(),
        None => "NoLimit".into(),
    });
    let limits: Vec<String> = limits.collect();
    let trunks: Vec<String> = traces.iter().map(|t| t.trunk.to_string()).collect();
    format!(
        "TraceNames == <<\n{}\n>>\nTraceLimits == <<{}>>\nTraceTrunks == <<{}>>\nDurable == <<\n{}\n>>\nTraces == <<\n{}\n>>\n",
        names.join(",\n"),
        limits.join(", "),
        trunks.join(", "),
        durable.join(",\n"),
        events.join(",\n")
    )
}

/// Every binary scenario clean and crashed at each of its loop events, then every in-process
/// scenario.
fn full() -> Vec<Trace> {
    let scenarios = canned();
    let clean = in_parallel(&scenarios, |c| sail(c, None));
    let plans: Vec<(usize, Crash)> = clean
        .iter()
        .enumerate()
        .flat_map(|(i, t)| crashes(t).into_iter().map(move |k| (i, k)))
        .collect();
    let crashed = in_parallel(&plans, |(i, k)| sail(&scenarios[*i], Some(k)));
    clean
        .into_iter()
        .chain(crashed)
        .chain(in_process_scenarios().into_iter().map(in_process))
        .collect()
}

/// The traces kept in `spec/AgentLoopTrace.tla`: a suspension whose resume reruns a finished
/// call, a report before the last call, a crash between two results of one commit, steering,
/// an abort, a run past every limit the others have, and one that goes on from another.
fn sample() -> Vec<Trace> {
    let scenarios = canned();
    let pick = |name: &str| scenarios.iter().find(|c| c.name == name).unwrap();
    let mut scenes = in_process_scenarios();
    let mut take = |name: &str| {
        let at = scenes.iter().position(|s| s.name == name).unwrap();
        in_process(scenes.swap_remove(at))
    };
    vec![
        sail(
            pick("a petition after a finished call of the same message"),
            None,
        ),
        sail(pick("a report before the last call"), None),
        sail(
            pick("three calls: thrown, fine, malformed"),
            Some(&Crash {
                process: 0,
                at: "MessageEnd:3".into(),
            }),
        ),
        take("steer while a call runs"),
        take("abort while a call runs"),
        take("no limit: the model finishes when it wants"),
        take("a loop goes on from one that a limit ended, and takes its own turns"),
    ]
}

#[test]
fn export_loop_traces() {
    let Ok(out) = std::env::var("THESEUS_TRACE_OUT") else {
        return;
    };
    let traces = if std::env::var("THESEUS_TRACE_SET").as_deref() == Ok("sample") {
        sample()
    } else {
        full()
    };
    std::fs::write(&out, block(&traces)).unwrap();
    let events: usize = traces.iter().map(|t| t.events.len()).sum();
    let crashes = traces
        .iter()
        .flat_map(|t| &t.events)
        .filter(|e| e["event"] == "Crash")
        .count();
    println!(
        "wrote {} traces ({events} events, {crashes} crashes) to {out}",
        traces.len()
    );
    // One block per gap, so each must be rejected on its own.
    if let Ok(dir) = std::env::var("THESEUS_LOOP_GAPS_OUT") {
        let gaps: Vec<Trace> = gaps().into_iter().map(in_process).collect();
        std::fs::create_dir_all(&dir).unwrap();
        for (i, gap) in gaps.iter().enumerate() {
            let file = format!("{dir}/gap-{}.tla", i + 1);
            std::fs::write(file, block(std::slice::from_ref(gap))).unwrap();
        }
        println!("wrote {} known gaps to {dir}", gaps.len());
    }
}
