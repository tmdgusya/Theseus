//! Dispatcher trace validation against `spec/Dispatch.tla`, on real runs.
//!
//! Each scenario is a World whose `crew/<role>.md` docs put the roles on canned turns, a
//! Navigator run that proposes the children, and `theseus dispatch` sending them out: a swarm with
//! a dependency under a cap, provider failures that fall back along the chain or run it out, a
//! Task held because what it waits for failed, the L0/L1/L2 gates with the sovereign answering
//! between processes, an independent Auditor that sails on another provider or is held, and a Task
//! the sovereign stops (`theseus stop`) after a process died in the middle of it. Each
//! runs once clean, then once per crew, loop and gate event of each of its dispatch processes with
//! `THESEUS_CRASH_AT` aborting right after that event, and is dispatched again until it is done.
//!
//! With `THESEUS_TRACE_OUT=<file>`, `export_dispatch_traces` writes each scenario's crew events,
//! its constants and its final ledger as TLA+ definitions (`TraceNames`, `Params`, `Durable`,
//! `Traces`) for `spec/DispatchTrace.tla`; `spec/dispatch-trace-check.sh` splices them in and
//! checks them with TLC. `THESEUS_TRACE_SET=sample` writes only the traces kept in
//! `DispatchTrace.tla` itself. With `THESEUS_DISPATCH_GAPS_OUT=<dir>` it also writes the scenarios
//! in which the dispatcher is known to break the spec (none at present), one block each, which the
//! script expects TLC to reject.

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use theseus_host::ledger::{
    ExecutionId, JournalState, Ledger, PetitionId, RunId, RunStatus, Task, TaskId, TaskStatus,
};

/// The crew events: each is the `Dispatch.tla` action of its name.
const CREW_EVENTS: [&str; 5] = [
    "TaskDecided",
    "CrewStart",
    "RunStart",
    "CrewEnd",
    "TaskSettled",
];

/// The engine events of a dispatcher gate (an execution outside any run) a crash may follow.
const GATE_EVENTS: [&str; 7] = [
    "ExecutionStart",
    "JournalIntent",
    "JournalEffect",
    "JournalOutcome",
    "JournalReplay",
    "ExecutionParked",
    "ExecutionEnd",
];

/// The loop events of a crew run a crash may follow. `MessageUpdate` (the stream) commits nothing.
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

/// What the Navigator proposes, as `thread.propose` takes it.
struct Child {
    title: &'static str,
    role: &'static str,
    /// The children it waits for, by their place in the list.
    after: &'static [usize],
    /// It serves the Epoch, which is in no Voyage, instead of the Voyage.
    outside: bool,
}

const fn child(title: &'static str, role: &'static str, after: &'static [usize]) -> Child {
    Child {
        title,
        role,
        after,
        outside: false,
    }
}

struct Scenario {
    name: &'static str,
    children: Vec<Child>,
    /// `crew/<role>.md`: the role's mock files, first model then fallbacks, and extra YAML.
    roles: Vec<(&'static str, &'static [&'static str], &'static str)>,
    max: usize,
    autonomy: &'static str,
    /// `Chain` in Dispatch.tla: the length of every chain on which a provider fails.
    chain: u32,
    /// The sovereign's answer to the gate of each Task, by title.
    answers: Vec<(&'static str, &'static str)>,
    /// The Task, by title, that the sovereign stops once a dispatch process has died, if it is
    /// under way then.
    stops: Option<&'static str>,
}

/// One trace: what `DispatchTrace.tla` checks, and where a crash can be planned in it.
struct Trace {
    name: String,
    /// `Params[t]`.
    params: String,
    events: Vec<Ev>,
    /// `Durable[t]`.
    durable: String,
    /// The events of each dispatch process a crash may follow, in order, as `THESEUS_CRASH_AT`
    /// names them: `<Event>:<n>`, the n-th event of that name the process emitted.
    points: Vec<Vec<String>>,
}

/// An event as `DispatchTrace.tla` reads it: `task` a Task id; `s` a decision, how a run ended or
/// a status; `n` the crews at sea after it, or a run; `r` the run a retry retries.
#[derive(Clone)]
struct Ev {
    ev: &'static str,
    task: i64,
    s: String,
    n: i64,
    r: i64,
}

fn ev(ev: &'static str, task: i64, s: &str, n: i64, r: i64) -> Ev {
    Ev {
        ev,
        task,
        s: s.to_owned(),
        n,
        r,
    }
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

fn turn(code: &str) -> Value {
    json!({ "run": [code] })
}

fn report(status: &str) -> Value {
    turn(&format!(
        "report({{ status: '{status}', summary: '{status}' }});"
    ))
}

/// The Navigator's one turn: propose every child, then report done.
fn navigator(children: &[Child]) -> Value {
    let mut code = String::new();
    for (i, c) in children.iter().enumerate() {
        let mut fields = format!("title: {}, role: {}", json!(c.title), json!(c.role));
        if !c.after.is_empty() {
            let after: Vec<String> = c.after.iter().map(|a| format!("c{a}")).collect();
            fields.push_str(&format!(", after: [{}]", after.join(", ")));
        }
        if c.outside {
            fields.push_str(", serves: 'goals/epoch.md'");
        }
        code.push_str(&format!(
            "const c{i} = await thread.propose({{ {fields} }});\n"
        ));
    }
    code.push_str("report({ status: 'done', summary: 'proposed' });");
    json!([turn(&code)])
}

/// A World in git (a Voyage serves an Epoch serves the Vision), its roles on canned turns.
fn fixture(s: &Scenario) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let w = d.join("world");
    write(
        &w,
        "world.md",
        "---\ntype: World\ntitle: Notes\nstatus: stable\ntheseus:\n  vision: Keep the notes tidy and trustworthy.\n---\n\n# Notes\n",
    );
    write(
        &w,
        "goals/epoch.md",
        "---\ntype: Goal\ntitle: Trustworthy notes\nstatus: stable\ntheseus:\n  horizon: epoch\n  relations:\n    - {rel: serves, to: ../world.md}\n---\n\nNotes anyone can trust.\n",
    );
    write(
        &w,
        "goals/voyage.md",
        "---\ntype: Goal\ntitle: Sorted notes\nstatus: stable\ntheseus:\n  horizon: voyage\n  relations:\n    - {rel: serves, to: epoch.md}\n---\n\nSort the notes.\n",
    );
    let roles =
        std::iter::once(("navigator", &["navigator.json"][..], "")).chain(s.roles.iter().copied());
    for (role, models, extra) in roles {
        let fallback: Vec<String> = models[1..]
            .iter()
            .map(|m| format!("mock:../mocks/{m}"))
            .collect();
        write(
            &w,
            &format!("crew/{role}.md"),
            &format!(
                "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/{}\n    fallback: [{}]\n{extra}---\n",
                models[0],
                fallback.join(", ")
            ),
        );
    }
    let refusal = json!([{ "text": "I would rather not.", "end": "refusal" }]);
    let mocks: [(&str, Option<&str>, Value); 10] = [
        ("navigator.json", None, navigator(&s.children)),
        ("done.json", None, json!([report("done")])),
        ("fails.json", None, json!([report("failed")])),
        (
            "slow.json",
            None,
            json!([turn(
                "await sh('sleep 0.3');\nreport({ status: 'done', summary: 'slow' });"
            )]),
        ),
        // A call, then the provider fails on the next turn.
        (
            "half.json",
            None,
            json!([turn("return 1;"), { "end": "error" }]),
        ),
        ("refuses.json", None, refusal.clone()),
        ("refuses-too.json", None, refusal),
        ("build-alpha.json", Some("alpha"), json!([report("done")])),
        ("audit-alpha.json", Some("alpha"), json!([report("done")])),
        ("audit-beta.json", Some("beta"), json!([report("done")])),
    ];
    for (name, provider, turns) in mocks {
        let body = match provider {
            Some(p) => json!({ "provider": p, "turns": turns }),
            None => turns,
        };
        write(d, &format!("mocks/{name}"), &body.to_string());
    }
    git(d, &["init", "--quiet", "--initial-branch=main"]);
    git(d, &["config", "user.name", "Test"]);
    git(d, &["config", "user.email", "test@example.invalid"]);
    git(d, &["config", "commit.gpgsign", "false"]);
    git(d, &["add", "world"]);
    git(d, &["commit", "--quiet", "-m", "seed"]);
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
        cmd.args(["prlimit", "--core=0", "--"]);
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
    assert!(
        aborted || out.status.success(),
        "theseus {args:?} ({crash:?}): {}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    aborted
}

fn log(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join("events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).expect("an event line is JSON"))
        .collect()
}

/// How a run ended, as Dispatch's RunEnd has it: a provider failure, stopped by the sovereign, a
/// report of done, or no report or a failed one, which leave the Task failed. A report of partial
/// or blocked is named as it is; Dispatch has no such end. `stop` is a StopReason, or an `Exit`
/// that ended.
fn how(stop: &Value) -> &str {
    if stop["reason"] == "error" {
        return "error";
    }
    if stop["reason"] == "aborted" {
        return "stopped";
    }
    match stop.pointer("/value/report/status").and_then(Value::as_str) {
        None | Some("failed") => "failed",
        Some(status) => status,
    }
}

fn number(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
}

/// What the trace has told of the ledger so far, to restore what a process wrote to the ledger
/// but died before telling.
struct Told {
    parent: i64,
    children: Vec<i64>,
    status: BTreeMap<i64, String>,
    decisions: BTreeMap<i64, usize>,
    started: BTreeSet<i64>,
    ended: BTreeSet<i64>,
}

impl Told {
    fn decided(&mut self, task: i64, decision: &str) {
        *self.decisions.entry(task).or_default() += 1;
        match decision {
            "dispatched" => self.status.insert(task, "active".into()),
            "held" | "declined" => self.status.insert(task, "blocked".into()),
            _ => None,
        };
    }

    /// The Dispatch event an event-log line tells, if any.
    fn event(&mut self, e: &Value, ledger: &Ledger) -> Option<Ev> {
        let task = number(&e["task"]);
        Some(match e["event"].as_str()? {
            "TaskDecided" => {
                let decision = e["decision"].as_str().unwrap();
                self.decided(task, decision);
                ev("TaskDecided", task, decision, 0, 0)
            }
            "CrewStart" => ev("CrewStart", task, "", number(&e["crews"]), 0),
            "RunStart" => {
                self.started.insert(number(&e["run"]));
                ev(
                    "RunStart",
                    task,
                    "",
                    number(&e["run"]),
                    number(&e["retry_of"]),
                )
            }
            "CrewEnd" => ev("CrewEnd", task, "", number(&e["crews"]), 0),
            "TaskSettled" => {
                let status = e["status"].as_str().unwrap();
                self.status.insert(task, status.into());
                ev("TaskSettled", task, status, 0, 0)
            }
            // A crew run that waits on the sovereign has not ended; Dispatch has no such crew.
            "AgentEnd" if e["exit"]["exit"] == "ended" => {
                let run: i64 = e["run"].as_str()?.strip_prefix("run/")?.parse().ok()?;
                self.ended.insert(run);
                let task = ledger.run(RunId(run)).unwrap().task.0;
                ev("RunEnd", task, how(&e["exit"]), run, 0)
            }
            _ => return None,
        })
    }

    /// What the ledger holds that the events of a process that died did not tell: decisions, run
    /// starts, run ends, then statuses, children before their parent.
    fn restore(&mut self, ledger: &Ledger) -> Vec<Ev> {
        let mut out = Vec::new();
        for t in self.children.clone() {
            let decisions = ledger.dispatches(TaskId(t)).unwrap();
            for d in &decisions[self.decisions.get(&t).copied().unwrap_or(0)..] {
                self.decided(t, d.decision.as_str());
                out.push(ev("TaskDecided", t, d.decision.as_str(), 0, 0));
            }
        }
        let runs: Vec<_> = self
            .children
            .iter()
            .flat_map(|&t| ledger.runs_of(TaskId(t)).unwrap())
            .collect();
        for r in &runs {
            if self.started.insert(r.id.0) {
                let retry_of = r.retry_of.map_or(0, |of| of.0);
                out.push(ev("RunStart", r.task.0, "", r.id.0, retry_of));
            }
        }
        for r in &runs {
            if r.status == RunStatus::Ended && self.ended.insert(r.id.0) {
                let stop = r.stop.clone().unwrap();
                out.push(ev("RunEnd", r.task.0, how(&stop), r.id.0, 0));
            }
        }
        for t in self.children.clone().into_iter().chain([self.parent]) {
            let status = ledger.task(TaskId(t)).unwrap().status.as_str();
            if self.status[&t] != status {
                self.status.insert(t, status.into());
                out.push(ev("TaskSettled", t, status, 0, 0));
            }
        }
        out
    }
}

/// A crash planned for the `process`-th `dispatch` (from 0), right after `at` (`<Event>:<n>`,
/// the n-th event of that name the process emits).
#[derive(Clone)]
struct Crash {
    process: usize,
    at: String,
}

/// `theseus stop` with no crew at `task`: the stop, then how the process saw the Task to its end.
/// Nothing when the Task was not under way, which the binary refuses to stop.
fn stop(dir: &Path, task: TaskId, ledger: &Ledger, told: &mut Told) -> Vec<Ev> {
    let read = log(dir).len();
    let out = Command::new(env!("CARGO_BIN_EXE_theseus"))
        .args(["stop", &task.to_string()])
        .args(["--db", "ledger.db", "--events", "events.jsonl"])
        .current_dir(dir)
        .env_remove("THESEUS_CRASH_AT")
        .output()
        .unwrap();
    assert_eq!(out.status.success(), ledger.is_stopped(task).unwrap());
    if !out.status.success() {
        return Vec::new();
    }
    let mut events = vec![ev("Stop", task.0, "", 0, 0)];
    let after = log(dir).split_off(read);
    events.extend(after.iter().filter_map(|e| told.event(e, ledger)));
    events
}

/// Runs `s` to its end: the Navigator's run, then `theseus dispatch` until a process ends that
/// leaves the sovereign nothing it has an answer for, answering the gates after each.
fn sail(s: &Scenario, crash: Option<&Crash>) -> Trace {
    let dir = fixture(s);
    let d = dir.path();
    let name = match crash {
        None => s.name.to_owned(),
        Some(k) => format!("{}; crash after {} of process {}", s.name, k.at, k.process),
    };
    let plan = [
        "run",
        "Plan",
        "--role",
        "navigator",
        "--serves",
        "goals/voyage.md",
    ];
    assert!(!theseus(d, &plan, None));
    let ledger = Ledger::open(&d.join("ledger.db")).unwrap();
    let parent = ledger.tasks(TaskStatus::Active).unwrap().remove(0);
    let children = ledger.children(parent.id).unwrap();
    assert_eq!(
        children.len(),
        s.children.len(),
        "{name}: every child proposed"
    );
    assert!(children.iter().all(|c| c.status == TaskStatus::Proposed));
    let mut told = Told {
        parent: parent.id.0,
        children: children.iter().map(|c| c.id.0).collect(),
        status: std::iter::once(&parent)
            .chain(&children)
            .map(|t| (t.id.0, t.status.as_str().to_owned()))
            .collect(),
        decisions: BTreeMap::new(),
        started: BTreeSet::new(),
        ended: BTreeSet::new(),
    };
    let max = s.max.to_string();
    let mut events = Vec::new();
    let mut points = Vec::new();
    for process in 0..8 {
        let read = log(d).len();
        let at = crash
            .filter(|k| k.process == process)
            .map(|k| k.at.as_str());
        let args = ["dispatch", "--max", &max, "--autonomy", s.autonomy];
        if process > 0 {
            events.push(ev("Word", 0, "", 0, 0));
        }
        let crashed = theseus(d, &args, at);
        assert_eq!(crashed, at.is_some(), "{name}: the planned crash fired");
        let mut names = Vec::new();
        let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
        let process_log = log(d).split_off(read);
        for e in &process_log {
            let event = e["event"].as_str().unwrap();
            let n = counts.entry(event).or_default();
            *n += 1;
            let in_run = e.get("run").is_some();
            if CREW_EVENTS.contains(&event)
                || (LOOP_EVENTS.contains(&event) && in_run)
                || (GATE_EVENTS.contains(&event) && !in_run)
            {
                names.push(format!("{event}:{n}"));
            }
            events.extend(told.event(e, &ledger));
        }
        points.push(names);
        if crashed {
            events.extend(told.restore(&ledger));
            events.push(ev("Crash", 0, "", 0, 0));
            if let Some(title) = s.stops {
                let task = children.iter().find(|c| c.title == title).unwrap().id;
                events.extend(stop(d, task, &ledger, &mut told));
            }
            continue;
        }
        events.push(ev("Exit", 0, "", 0, 0));
        let mut answered = 0;
        for p in ledger.open_petitions().unwrap() {
            let Some(gate) = ledger.dispatch_by_gate(p.execution).unwrap() else {
                continue;
            };
            let title = ledger.task(gate.task).unwrap().title;
            if let Some((_, answer)) = s.answers.iter().find(|(t, _)| *t == title) {
                assert!(!theseus(d, &["answer", &p.id.0.to_string(), answer], None));
                answered += 1;
            }
        }
        if answered == 0 {
            let crashes = events.iter().filter(|e| e.ev == "Crash").count();
            return Trace {
                name,
                params: params(s, &parent, &children, crashes),
                events,
                durable: durable(&ledger, &parent, &children),
                points,
            };
        }
    }
    panic!("{name}: the dispatch did not end after 8 processes");
}

fn set<T: ToString>(items: impl IntoIterator<Item = T>) -> String {
    let items: Vec<String> = items.into_iter().map(|i| i.to_string()).collect();
    format!("{{{}}}", items.join(", "))
}

/// `Params[t]`: the constants of Dispatch this run has.
fn params(s: &Scenario, parent: &Task, children: &[Task], crashes: usize) -> String {
    let deps = children.iter().flat_map(|c| {
        c.after
            .iter()
            .map(move |a| format!("<<{}, {}>>", a.0, c.id.0))
    });
    let voyage = children
        .iter()
        .filter(|c| c.serves == "goals/voyage.md")
        .map(|c| c.id.0);
    format!(
        "[parent |-> {}, children |-> {}, deps |-> {}, max |-> {}, chain |-> {}, autonomy |-> \"{}\", voyage |-> {}, crashes |-> {crashes}]",
        parent.id.0,
        set(children.iter().map(|c| c.id.0)),
        set(deps),
        s.max,
        s.chain,
        s.autonomy,
        set(voyage),
    )
}

/// `Durable[t]`: every status, every child's last decision and count of runs, how many petitions
/// the sovereign was sent, and how many Voyages were proposed to the Canon.
fn durable(ledger: &Ledger, parent: &Task, children: &[Task]) -> String {
    let status = std::iter::once(parent).chain(children).map(|t| {
        let status = ledger.task(t.id).unwrap().status;
        format!("<<{}, \"{}\">>", t.id.0, status.as_str())
    });
    let decision = children.iter().map(|c| {
        let last = ledger.dispatches(c.id).unwrap().pop();
        let d = last.map_or("none", |d| d.decision.as_str());
        format!("<<{}, \"{d}\">>", c.id.0)
    });
    let runs = children
        .iter()
        .map(|c| format!("<<{}, {}>>", c.id.0, ledger.runs_of(c.id).unwrap().len()));
    let petitions = (1..)
        .take_while(|&n| ledger.petition(PetitionId(n)).is_ok())
        .count();
    // Each proposal is the result of a journaled `canon.propose` call, one per call.
    let proposals = (1..)
        .map(ExecutionId)
        .take_while(|&id| ledger.execution(id).is_ok())
        .flat_map(|id| ledger.journal(id).unwrap())
        .filter(|j| j.key.name == "canon.propose" && j.state == JournalState::Done)
        .count();
    format!(
        "  [status |-> {}, decision |-> {}, runs |-> {}, petitions |-> {petitions}, proposals |-> {proposals}]",
        set(status),
        set(decision),
        set(runs)
    )
}

/// A crash after every crew, loop and gate event of every dispatch process of a clean run.
fn crashes(clean: &Trace) -> Vec<Crash> {
    let mut out = Vec::new();
    for (process, points) in clean.points.iter().enumerate() {
        for at in points {
            out.push(Crash {
                process,
                at: at.clone(),
            });
        }
    }
    out
}

fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a swarm of four under --max 2, one waiting for another",
            children: vec![
                child("Survey", "scout", &[]),
                child("Sort", "shipwright", &[]),
                child("Check", "auditor", &[1]),
                child("Tidy", "shipwright", &[]),
            ],
            roles: vec![
                ("scout", &["done.json"], ""),
                ("shipwright", &["slow.json"], ""),
                ("auditor", &["done.json"], ""),
            ],
            max: 2,
            autonomy: "L1",
            chain: 1,
            answers: vec![],
            stops: None,
        },
        Scenario {
            name: "fallbacks: a retry after the provider fails mid-run, a chain that runs out, and the Task that waits for it held",
            children: vec![
                child("Survey", "scout", &[]),
                child("Sort", "shipwright", &[]),
                child("Check", "auditor", &[1]),
            ],
            roles: vec![
                ("scout", &["half.json", "done.json"], ""),
                ("shipwright", &["refuses.json", "refuses-too.json"], ""),
                ("auditor", &["done.json"], ""),
            ],
            max: 2,
            autonomy: "L1",
            chain: 2,
            answers: vec![],
            stops: None,
        },
        Scenario {
            name: "L0 asks before every dispatch: approved, declined, and asked once what it waits for is done",
            children: vec![
                child("A", "scout", &[]),
                child("B", "scout", &[]),
                child("C", "scout", &[0]),
            ],
            roles: vec![("scout", &["done.json"], "")],
            max: 2,
            autonomy: "L0",
            chain: 1,
            answers: vec![("A", "approve"), ("B", "reject: not now"), ("C", "approve")],
            stops: None,
        },
        Scenario {
            name: "L1 sails inside the Voyage and asks outside it, --max 1",
            children: vec![
                child("Inside", "scout", &[]),
                Child {
                    outside: true,
                    ..child("Outside", "scout", &[])
                },
                child("After", "scout", &[1]),
            ],
            roles: vec![("scout", &["done.json"], "")],
            max: 1,
            autonomy: "L1",
            chain: 1,
            answers: vec![("Outside", "approve")],
            stops: None,
        },
        Scenario {
            name: "L2 proposes a Voyage for a Task outside one and sails it",
            children: vec![
                child("Inside", "scout", &[]),
                Child {
                    outside: true,
                    ..child("Outside", "scout", &[])
                },
            ],
            roles: vec![("scout", &["done.json"], "")],
            max: 2,
            autonomy: "L2",
            chain: 1,
            answers: vec![],
            stops: None,
        },
        Scenario {
            name: "an independent Auditor sails on a provider other than the work it reviews",
            children: vec![
                child("Build", "shipwright", &[]),
                child("Review", "auditor", &[0]),
            ],
            roles: vec![
                ("shipwright", &["build-alpha.json"], ""),
                (
                    "auditor",
                    &["audit-alpha.json", "audit-beta.json"],
                    "    independent: true\n",
                ),
            ],
            max: 2,
            autonomy: "L1",
            chain: 1,
            answers: vec![],
            stops: None,
        },
        Scenario {
            name: "a Task waiting for two is held once both have finished, the quick one failed",
            children: vec![
                child("Quick", "scout", &[]),
                child("Slow", "shipwright", &[]),
                child("Last", "auditor", &[0, 1]),
            ],
            roles: vec![
                ("scout", &["fails.json"], ""),
                ("shipwright", &["slow.json"], ""),
                ("auditor", &["done.json"], ""),
            ],
            max: 2,
            autonomy: "L1",
            chain: 1,
            answers: vec![],
            stops: None,
        },
        Scenario {
            name: "an independent Auditor with no other provider is held",
            children: vec![
                child("Build", "shipwright", &[]),
                child("Review", "auditor", &[0]),
            ],
            roles: vec![
                ("shipwright", &["build-alpha.json"], ""),
                ("auditor", &["audit-alpha.json"], "    independent: true\n"),
            ],
            max: 2,
            autonomy: "L1",
            chain: 1,
            answers: vec![],
            stops: None,
        },
        Scenario {
            name: "a Task stopped after the process died, whatever it was at, and the one waiting for it held",
            children: vec![
                child("Sort", "shipwright", &[]),
                child("Survey", "scout", &[]),
                child("Check", "auditor", &[0]),
            ],
            roles: vec![
                ("shipwright", &["half.json", "done.json"], ""),
                ("scout", &["done.json"], ""),
                ("auditor", &["done.json"], ""),
            ],
            max: 1,
            autonomy: "L1",
            chain: 2,
            answers: vec![],
            stops: Some("Sort"),
        },
    ]
}

fn scenario(name: &str) -> Scenario {
    scenarios()
        .into_iter()
        .find(|s| s.name.starts_with(name))
        .unwrap()
}

/// Runs in which the dispatcher is known to break Dispatch.tla; TLC must reject each. None at
/// present: a gap closed moves its scenario to `scenarios()`.
fn gaps() -> Vec<Trace> {
    Vec::new()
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

fn tla_event(e: &Ev) -> String {
    format!(
        "[ev |-> \"{}\", task |-> {}, s |-> \"{}\", n |-> {}, r |-> {}]",
        e.ev, e.task, e.s, e.n, e.r
    )
}

/// The TLA+ block `spec/DispatchTrace.tla` keeps between its TRACES markers.
fn block(traces: &[Trace]) -> String {
    let names: Vec<String> = traces.iter().map(|t| format!("  \"{}\"", t.name)).collect();
    let params: Vec<String> = traces.iter().map(|t| format!("  {}", t.params)).collect();
    let durable: Vec<&str> = traces.iter().map(|t| t.durable.as_str()).collect();
    let events: Vec<String> = traces
        .iter()
        .map(|t| {
            let records: Vec<String> = t.events.iter().map(tla_event).collect();
            format!("  <<\n    {}\n  >>", records.join(",\n    "))
        })
        .collect();
    format!(
        "TraceNames == <<\n{}\n>>\nParams == <<\n{}\n>>\nDurable == <<\n{}\n>>\nTraces == <<\n{}\n>>\n",
        names.join(",\n"),
        params.join(",\n"),
        durable.join(",\n"),
        events.join(",\n")
    )
}

/// Every scenario clean, then crashed after each crew and loop event of each of its processes.
fn full() -> Vec<Trace> {
    let scenarios = scenarios();
    let clean = in_parallel(&scenarios, |s| sail(s, None));
    let plans: Vec<(usize, Crash)> = clean
        .iter()
        .enumerate()
        .flat_map(|(i, t)| crashes(t).into_iter().map(move |k| (i, k)))
        .collect();
    let crashed = in_parallel(&plans, |(i, k)| sail(&scenarios[*i], Some(k)));
    clean.into_iter().chain(crashed).collect()
}

/// The traces kept in `spec/DispatchTrace.tla`: the swarm crashed with two crews at sea, the
/// fallbacks, the L0 gates over three processes crashed as the first parks, the L2 proposal
/// crashed as its gate ends, a Task held once both it waits for have finished, the Auditor held,
/// and a Task stopped after a crash in the middle of its run.
fn sample() -> Vec<Trace> {
    let crash = |at: &str| Crash {
        process: 0,
        at: at.into(),
    };
    vec![
        sail(&scenario("a swarm"), Some(&crash("RunStart:2"))),
        sail(&scenario("fallbacks"), None),
        sail(&scenario("L0"), Some(&crash("ExecutionParked:1"))),
        sail(&scenario("L2"), Some(&crash("ExecutionEnd:1"))),
        sail(&scenario("a Task waiting for two"), None),
        sail(&scenario("an independent Auditor with no"), None),
        sail(&scenario("a Task stopped"), Some(&crash("TurnEnd:1"))),
    ]
}

#[test]
fn export_dispatch_traces() {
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
        .filter(|e| e.ev == "Crash")
        .count();
    println!(
        "wrote {} traces ({events} events, {crashes} crashes) to {out}",
        traces.len()
    );
    // One block per gap, so each must be rejected on its own.
    if let Ok(dir) = std::env::var("THESEUS_DISPATCH_GAPS_OUT") {
        let gaps = gaps();
        std::fs::create_dir_all(&dir).unwrap();
        for (i, gap) in gaps.iter().enumerate() {
            let file = format!("{dir}/gap-{}.tla", i + 1);
            std::fs::write(file, block(std::slice::from_ref(gap))).unwrap();
        }
        println!("wrote {} known gaps to {dir}", gaps.len());
    }
}
