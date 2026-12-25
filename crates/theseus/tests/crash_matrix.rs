//! Crash injection against the real binary. The script's host calls have exactly the grades of
//! `spec/Journal.tla`'s `Prog == <<pure, once, park, safe, once>>`. Each scenario aborts the
//! process at chosen (seq, point)s, then resumes (and answers) until the execution is done.
//!
//! With `THESEUS_TRACE_OUT=<file>`, `export_traces_for_tlc` writes the observed event sequences
//! as TLA+ definitions (`TraceNames`, `Traces`) for `spec/JournalTrace.tla`; `spec/trace-check.sh`
//! splices them in and checks them against `Journal` with TLC. `THESEUS_TRACE_SET=sample` writes
//! only the few traces kept in `spec/JournalTrace.tla` itself.

use std::collections::VecDeque;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use serde_json::{Value, json};
use theseus_host::ledger::{ExecutionId, JournalState, Ledger, Status, content_hash};

const SCRIPT: &str = r#"
const interrupted: string[] = [];
async function once(label: string, cmd: string): Promise<void> {
  try {
    await sh(cmd);
  } catch (e: any) {
    if (e.name !== "Interrupted") throw e;
    interrupted.push(label);
  }
}
const input: string = await fs.read("input.txt");              // 1 pure
await once("first", "echo first >> once-2.log");                // 2 once
const answer = await petition.ask({ question: "Proceed?" });    // 3 park
await fs.write("out.txt", `${input.trim()} ${answer}`);         // 4 safe
await once("second", "echo second >> once-5.log");              // 5 once
report({ status: interrupted.length ? "partial" : "done", summary: interrupted.join(",") || "clean" });
"#;

const POINTS: [&str; 3] = ["after-intent", "after-effect", "after-outcome"];
const ONCE_SEQS: [u32; 2] = [2, 5];
const RETRYABLE_SEQS: [u32; 2] = [1, 4];
const EXEC: ExecutionId = ExecutionId(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Crash {
    seq: u32,
    point: &'static str,
}

impl Crash {
    fn env(self) -> String {
        format!("{}:{}", self.seq, self.point)
    }
}

struct Scenario {
    planned: Vec<Crash>,
    fired: Vec<Crash>,
    /// Engine events in order, with a `{"event":"Crash"}` marker where a process died.
    trace: Vec<Value>,
    dir: tempfile::TempDir,
}

impl Scenario {
    fn name(&self) -> String {
        if self.planned.is_empty() {
            return "no crash".into();
        }
        let fired: Vec<String> = self.fired.iter().map(|c| c.env()).collect();
        let planned: Vec<String> = self.planned.iter().map(|c| c.env()).collect();
        format!(
            "planned [{}] fired [{}]",
            planned.join(" "),
            fired.join(" ")
        )
    }

    fn lines(&self, file: &str) -> usize {
        std::fs::read_to_string(self.dir.path().join(file))
            .map(|s| s.lines().count())
            .unwrap_or(0)
    }
}

/// Core dumps off for the injected aborts. With a pipe `core_pattern` the kernel ignores a core
/// limit of 0 but skips the dump at exactly 1 byte.
fn launcher() -> Vec<String> {
    static PRLIMIT: OnceLock<bool> = OnceLock::new();
    let bin = env!("CARGO_BIN_EXE_theseus").to_owned();
    let has_prlimit = *PRLIMIT.get_or_init(|| {
        Command::new("prlimit")
            .arg("--version")
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    });
    if has_prlimit {
        vec!["prlimit".into(), "--core=1".into(), "--".into(), bin]
    } else {
        vec![bin]
    }
}

/// Runs one process; returns whether it was aborted by the crash injection.
fn theseus(dir: &Path, args: &[&str], crash: Option<Crash>) -> bool {
    let argv = launcher();
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .args(args)
        .current_dir(dir)
        .env_remove("THESEUS_UNDER")
        .env_remove("THESEUS_CRASH_AT");
    if let Some(c) = crash {
        cmd.env("THESEUS_CRASH_AT", c.env());
    }
    let out = cmd.output().expect("spawn theseus");
    let aborted = out.status.signal() == Some(6) || out.status.code() == Some(134);
    assert!(
        aborted || out.status.success(),
        "theseus {args:?} failed: {}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    aborted
}

fn run_scenario(planned: &[Crash]) -> Scenario {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("input.txt"), "hello\n").unwrap();
    std::fs::write(dir.path().join("script.ts"), SCRIPT).unwrap();
    let events_path: PathBuf = dir.path().join("events.jsonl");
    let events = events_path.to_str().unwrap().to_owned();
    let mut pending: VecDeque<Crash> = planned.iter().copied().collect();
    let mut fired = Vec::new();
    let mut trace = Vec::new();
    let mut seen = 0;
    let mut next: Vec<String> = [
        "exec",
        "script.ts",
        "--db",
        "ledger.db",
        "--events",
        &events,
    ]
    .map(String::from)
    .to_vec();
    for _ in 0..30 {
        let args: Vec<&str> = next.iter().map(String::as_str).collect();
        let journaled = args[0] != "answer";
        let aborted = theseus(
            dir.path(),
            &args,
            if journaled {
                pending.front().copied()
            } else {
                None
            },
        );
        let lines: Vec<Value> = std::fs::read_to_string(&events_path)
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).expect("event line is JSON"))
            .collect();
        trace.extend(lines[seen..].iter().cloned());
        seen = lines.len();
        if aborted {
            fired.push(
                pending
                    .pop_front()
                    .expect("abort only from a planned crash"),
            );
            trace.push(json!({ "event": "Crash" }));
        }
        let ledger = Ledger::open(&dir.path().join("ledger.db")).unwrap();
        next = match ledger.execution(EXEC).unwrap().status {
            // Any end is recorded; `check_properties` decides whether it was the right one.
            Status::Done | Status::Failed | Status::Diverged => {
                return Scenario {
                    planned: planned.to_vec(),
                    fired,
                    trace,
                    dir,
                };
            }
            Status::Running => ["resume", "--db", "ledger.db", "--events", &events]
                .map(String::from)
                .to_vec(),
            Status::Parked => {
                let open = (1..=5)
                    .filter_map(|seq| ledger.petition_at(EXEC, seq).unwrap())
                    .find(|p| p.answer.is_none())
                    .expect("a parked execution has an open petition");
                let id = open.id.0.to_string();
                [
                    "answer",
                    "--db",
                    "ledger.db",
                    &id,
                    "yes",
                    "--events",
                    &events,
                ]
                .map(String::from)
                .to_vec()
            }
        };
    }
    panic!("planned {planned:?}: no progress after 30 processes");
}

fn is_interrupted(result: &Value) -> bool {
    result.pointer("/err/name") == Some(&json!("Interrupted"))
}

/// The Journal.tla properties, observed in the world the binary left behind.
fn check_properties(s: &Scenario) {
    let name = s.name();
    let ledger = Ledger::open(&s.dir.path().join("ledger.db")).unwrap();
    let execution = ledger.execution(EXEC).unwrap();
    assert_eq!(execution.status, Status::Done, "{name}");
    let journal = ledger.journal(EXEC).unwrap();
    assert_eq!(journal.len(), 5, "{name}: DoneIsComplete");
    assert!(
        journal.iter().all(|e| e.state == JournalState::Done),
        "{name}: DoneIsComplete"
    );
    let result = |seq: u32| journal[seq as usize - 1].result.clone().unwrap();

    for seq in RETRYABLE_SEQS {
        assert!(
            !is_interrupted(&result(seq)),
            "{name}: RetryableNeverInterrupted at #{seq}"
        );
    }
    let interrupted_events: Vec<u64> = s
        .trace
        .iter()
        .filter(|e| e["event"] == "JournalInterrupted")
        .map(|e| e["seq"].as_u64().unwrap())
        .collect();
    assert!(
        interrupted_events
            .iter()
            .all(|seq| ONCE_SEQS.contains(&(*seq as u32))),
        "{name}: {interrupted_events:?}"
    );

    let mut labels = Vec::new();
    for (seq, label) in ONCE_SEQS.into_iter().zip(["first", "second"]) {
        let lines = s.lines(&format!("once-{seq}.log"));
        assert!(
            lines <= 1,
            "{name}: OnceAtMostOnce: #{seq} ran {lines} times"
        );
        if is_interrupted(&result(seq)) {
            labels.push(label);
        } else {
            assert_eq!(lines, 1, "{name}: #{seq} completed, so its effect happened");
        }
    }
    let report = &execution.outcome.unwrap()["completion"]["report"];
    let expected = if labels.is_empty() {
        json!("done")
    } else {
        json!("partial")
    };
    assert_eq!(
        report["status"], expected,
        "{name}: the script reports what it observed"
    );
    if !labels.is_empty() {
        assert_eq!(report["summary"], json!(labels.join(",")), "{name}");
    }
    let out = std::fs::read_to_string(s.dir.path().join("out.txt")).unwrap();
    assert_eq!(out, "hello yes", "{name}: the safe write converged");
}

fn single_crashes() -> Vec<Crash> {
    (1..=5)
        .flat_map(|seq| POINTS.map(|point| Crash { seq, point }))
        .collect()
}

fn run_all(plans: &[Vec<Crash>]) -> Vec<Scenario> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = plans
            .iter()
            .map(|p| scope.spawn(move || run_scenario(p)))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    })
}

#[test]
fn every_single_crash_point_keeps_the_journal_properties() {
    let plans: Vec<Vec<Crash>> = std::iter::once(vec![])
        .chain(single_crashes().into_iter().map(|c| vec![c]))
        .collect();
    for s in run_all(&plans) {
        check_properties(&s);
        let Some(&crash) = s.planned.first() else {
            assert!(s.fired.is_empty());
            continue;
        };
        // A park has no effect and its outcome is the sovereign's answer, so those points never come.
        let reachable = !(crash.seq == 3 && crash.point != "after-intent");
        assert_eq!(
            s.fired,
            if reachable { vec![crash] } else { vec![] },
            "{}",
            s.name()
        );
        for seq in ONCE_SEQS {
            let cut_before_outcome = crash.seq == seq && crash.point != "after-outcome";
            let lines = s.lines(&format!("once-{seq}.log"));
            let expected = if crash.seq == seq && crash.point == "after-intent" {
                0
            } else {
                1
            };
            assert_eq!(lines, expected, "{}: #{seq} effect count", s.name());
            let interrupted = s
                .trace
                .iter()
                .any(|e| e["event"] == "JournalInterrupted" && e["seq"] == seq);
            assert_eq!(
                interrupted,
                cut_before_outcome,
                "{}: #{seq} interrupted",
                s.name()
            );
        }
    }
}

#[test]
fn every_pair_of_crashes_keeps_the_journal_properties() {
    let singles = single_crashes();
    let plans: Vec<Vec<Crash>> = singles
        .iter()
        .flat_map(|a| singles.iter().map(move |b| vec![*a, *b]))
        .collect();
    for s in run_all(&plans) {
        check_properties(&s);
    }
}

/// Abstract a call result to a TLA+ string: the spec's INTERRUPTED, or a short content hash.
fn abstract_result(result: &Value) -> String {
    if is_interrupted(result) {
        return "interrupted".into();
    }
    format!("r{}", &content_hash(result.to_string().as_bytes())[..8])
}

fn tla_record(event: &Value, started: &mut bool) -> String {
    let kind = event["event"].as_str().unwrap();
    let seq = event["seq"].as_u64().unwrap_or(0);
    let res = event
        .get("result")
        .map_or_else(|| "none".to_owned(), abstract_result);
    let ev = match kind {
        "ExecutionStart" => {
            let first = !*started;
            *started = true;
            if first { "Start" } else { "Resume" }
        }
        "ExecutionParked" => "Parked",
        "ExecutionEnd" if event["outcome"]["status"] == "done" => "ScriptDone",
        "ExecutionEnd" => "ExecutionFailed",
        other => other,
    };
    format!("[ev |-> \"{ev}\", seq |-> {seq}, res |-> \"{res}\"]")
}

/// The traces kept in `spec/JournalTrace.tla`: one per way a call can be settled on resume.
fn sample_plans() -> Vec<Vec<Crash>> {
    vec![
        vec![],
        vec![Crash {
            seq: 2,
            point: "after-effect",
        }],
        vec![Crash {
            seq: 3,
            point: "after-intent",
        }],
        vec![Crash {
            seq: 4,
            point: "after-intent",
        }],
    ]
}

#[test]
fn export_traces_for_tlc() {
    let Ok(out) = std::env::var("THESEUS_TRACE_OUT") else {
        return;
    };
    let singles = single_crashes();
    let plans: Vec<Vec<Crash>> = if std::env::var("THESEUS_TRACE_SET").as_deref() == Ok("sample") {
        sample_plans()
    } else {
        std::iter::once(vec![])
            .chain(singles.iter().map(|c| vec![*c]))
            .chain(
                singles
                    .iter()
                    .flat_map(|a| singles.iter().map(move |b| vec![*a, *b])),
            )
            .collect()
    };
    let scenarios = run_all(&plans);
    let names: Vec<String> = scenarios
        .iter()
        .map(|s| format!("\"{}\"", s.name()))
        .collect();
    let traces: Vec<String> = scenarios
        .iter()
        .map(|s| {
            let mut started = false;
            let records: Vec<String> = s
                .trace
                .iter()
                .map(|e| tla_record(e, &mut started))
                .collect();
            format!("  <<\n    {}\n  >>", records.join(",\n    "))
        })
        .collect();
    let mut results: Vec<String> = scenarios
        .iter()
        .flat_map(|s| {
            s.trace
                .iter()
                .filter_map(|e| e.get("result").map(abstract_result))
        })
        .filter(|r| r != "interrupted")
        .map(|r| format!("\"{r}\""))
        .collect();
    results.sort();
    results.dedup();
    let block = format!(
        "TraceNames == <<\n  {}\n>>\nTraceResults == {{{}}}\nTraces == <<\n{}\n>>\n",
        names.join(",\n  "),
        results.join(", "),
        traces.join(",\n")
    );
    std::fs::write(&out, block).unwrap();
    let events: usize = scenarios.iter().map(|s| s.trace.len()).sum();
    let crashes: usize = scenarios.iter().map(|s| s.fired.len()).sum();
    println!(
        "wrote {} traces ({events} events, {crashes} crashes) to {out}",
        scenarios.len()
    );
}
