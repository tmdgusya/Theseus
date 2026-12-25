//! Logbook trace validation against the real binary. Each scenario drives `theseus exec`,
//! `answer`, `resume` and `run` (canned turns) on a fresh ledger, then exports the logbook the
//! binary left behind as a trace of `spec/Logbook.tla`, in commit order: the records entries cite
//! as they appear, and each entry as stored. `spec/LogbookTrace.tla` says how the ledger maps onto
//! the spec.
//!
//! With `THESEUS_LOGBOOK_TRACE_OUT=<file>`, `export_logbook_traces_for_tlc` writes the TLA+
//! definitions (`TraceNames`, `TraceMaxSrc`, `TraceMaxLog`, `Traces`) that
//! `spec/logbook-trace-check.sh` splices into `LogbookTrace.tla` and checks with TLC.
//! `THESEUS_TRACE_SET=sample` writes only the scenarios kept in `LogbookTrace.tla` itself. With
//! `THESEUS_LOGBOOK_GAPS_OUT=<file>` it also writes the scenarios in which the binary is known to
//! break the spec, which the script expects TLC to reject.

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, Stdio};

use theseus_host::ledger::{
    CAPTAIN, Decider, ExecutionId, Ledger, LogEntry, Origin, PetitionId, ProposalId, Ref, Seq,
};

enum Step {
    /// A World in git, for a scenario that proposes a change to it.
    World,
    /// `theseus approve` or `theseus reject` with these arguments.
    Decide(&'static [&'static str]),
    /// `theseus exec` of this code with this origin.
    Exec(&'static str, &'static str),
    /// The same, aborted by `THESEUS_CRASH_AT` at this point.
    ExecCrash(&'static str, &'static str, &'static str),
    /// `theseus run` with these canned turns, in a World whose Vision the Task serves.
    Run(&'static str),
    Answer(&'static str, &'static str),
    Resume,
}

struct Scenario {
    name: &'static str,
    steps: Vec<Step>,
}

use Step::{Answer, Decide, Exec, ExecCrash, Resume, Run, World};

const CHANGE: &str = r#"await canon.propose({ op: "create", id: "notes/a.md", text: "---\ntype: Note\ntitle: A\nstatus: draft\n---\n\nA.\n" }, "it was missing");
report({ status: "done", summary: "proposed" });"#;
const CHANGE_BY_DREAM: &str = r#"await canon.propose({ op: "create", id: "notes/b.md", text: "---\ntype: Note\ntitle: B\nstatus: draft\n---\n\nB.\n" }, "a dream saw it");
report({ status: "done", summary: "proposed" });"#;

/// Kept in `spec/LogbookTrace.tla`: waking cites, dreams, corrections, the captain.
fn sample() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "waking entries cite executions, calls and entries",
            steps: vec![
                Exec(
                    "waking",
                    r#"await log.write({ kind: "position", text: "Set out.", cites: ["exec/1"] });
await log.write({ kind: "event", text: "Call 1 was {exec/1#1.fn}.", cites: ["exec/1#1"] });
report({ status: "done", summary: "logged" });"#,
                ),
                Exec(
                    "gate",
                    r#"await log.write({ kind: "note", text: "The gate read the first line.", cites: ["log/1", "exec/2"] });
report({ status: "done", summary: "logged" });"#,
                ),
            ],
        },
        Scenario {
            name: "dream entries carry the dream mark and the night watch",
            steps: vec![
                Exec(
                    "waking",
                    r#"await log.write({ kind: "event", text: "Worked.", cites: ["exec/1"] });
report({ status: "done", summary: "logged" });"#,
                ),
                Exec(
                    "dream",
                    r#"await log.write({ kind: "event", text: "Dreamt.", cites: ["exec/2"] });
await log.write({ kind: "note", text: "Recalled the day.", cites: ["exec/1"] });
await log.write({ kind: "note", text: "Rehearsed it.", cites: ["exec/2#1", "exec/1"] });
report({ status: "done", summary: "logged" });"#,
                ),
                Exec(
                    "waking",
                    r#"await log.write({ kind: "note", text: "Read the dream.", cites: ["log/2"] });
await log.write({ kind: "note", text: "Compared.", cites: ["exec/3", "exec/2"] });
report({ status: "done", summary: "logged" });"#,
                ),
            ],
        },
        Scenario {
            name: "corrections are appended and point back",
            steps: vec![
                Exec(
                    "waking",
                    r#"const first = await log.write({ kind: "event", text: "Took the wrong turn.", cites: ["exec/1"] });
await log.correct(first, { text: "It was the right turn.", cites: ["exec/1#1"] });
report({ status: "done", summary: "logged" });"#,
                ),
                Exec(
                    "dream",
                    r#"await log.correct(1, { text: "A dream disagrees.", cites: ["exec/2"] });
await log.correct(2, { text: "So does the correction's dream.", cites: ["log/3"] });
report({ status: "done", summary: "logged" });"#,
                ),
                Exec(
                    "waking",
                    r#"await log.correct(4, { text: "Awake, it holds.", cites: ["exec/3"] });
report({ status: "done", summary: "logged" });"#,
                ),
            ],
        },
        Scenario {
            name: "the captain's decision is logged and signed captain",
            steps: vec![
                Exec(
                    "waking",
                    r#"await log.write({ kind: "event", text: "Asked the captain.", cites: ["exec/1"] });
const answer = await petition.ask({ question: "Sail on?" });
await log.write({ kind: "event", text: "Sailing on, as decided.", cites: ["petition/1", "log/2"] });
report({ status: "done", summary: answer });"#,
                ),
                Answer("1", "yes"),
                Resume,
            ],
        },
    ]
}

/// Every scenario the binary should pass.
fn full() -> Vec<Scenario> {
    let mut all = sample();
    all.extend([
        Scenario {
            name: "an entry cites a petition before and after it is answered",
            steps: vec![
                Exec(
                    "waking",
                    r#"const answer = await petition.ask({ question: "Turn back?" });
await log.write({ kind: "event", text: "Turning back: {petition/1.answer}.", cites: ["petition/1"] });
report({ status: "done", summary: answer });"#,
                ),
                Exec(
                    "waking",
                    r#"await log.write({ kind: "note", text: "Waiting on the captain.", cites: ["petition/1", "exec/2"] });
report({ status: "done", summary: "logged" });"#,
                ),
                Answer("1", "no"),
                Resume,
                Exec(
                    "waking",
                    r#"const answer = await petition.ask({ question: "Anchor?" });
report({ status: "done", summary: answer });"#,
                ),
                Answer("2", "yes"),
                Resume,
            ],
        },
        Scenario {
            name: "a crash after a log entry's effect, then resume",
            steps: vec![
                ExecCrash(
                    "waking",
                    r#"await log.write({ kind: "event", text: "Before the crash.", cites: ["exec/1"] });
await log.write({ kind: "event", text: "After the crash.", cites: ["exec/1#1", "log/1"] });
report({ status: "done", summary: "logged" });"#,
                    "1:after-effect",
                ),
                Resume,
            ],
        },
        Scenario {
            name: "a crew run keeps the logbook through its scripts",
            steps: vec![
                Run(
                    r#"[
  { "run": ["return await log.write({ kind: 'position', text: 'Under way.', cites: ['exec/1'] });"] },
  { "run": ["const answer = await petition.ask({ question: 'Hold course?' });\nawait log.write({ kind: 'event', text: 'Holding course.', cites: ['petition/1', 'exec/1#1'] });\nreport({ status: 'done', summary: answer });"] }
]"#,
                ),
                Answer("1", "yes"),
                Resume,
            ],
        },
        Scenario {
            // One is approved, one rejected, and a dream's is cited before and after.
            name: "a change to the World is decided and what became of it is told",
            steps: vec![
                World,
                Exec("waking", CHANGE),
                Exec("dream", CHANGE_BY_DREAM),
                Exec(
                    "waking",
                    r#"await log.write({ kind: "note", text: "Two changes wait.", cites: ["proposal/1", "proposal/2"] });
report({ status: "done", summary: "logged" });"#,
                ),
                Decide(&["approve", "proposal/1"]),
                Decide(&["reject", "proposal/2", "not", "now"]),
                Exec(
                    "waking",
                    r#"await log.write({ kind: "note", text: "Both are decided.", cites: ["proposal/1", "proposal/2"] });
report({ status: "done", summary: "logged" });"#,
                ),
            ],
        },
        Scenario {
            // The dream's open question is a dream; the answer to it is the Captain's, cited
            // awake or in the dream.
            name: "a dream asks the captain; the answer is cited awake, then in the dream",
            steps: vec![
                Exec(
                    "dream",
                    r#"await log.write({ kind: "note", text: "A dream wants to change course.", cites: ["exec/1"] });
const answer = await petition.ask({ question: "Change course?" });
await log.write({ kind: "note", text: "The captain answered.", cites: ["petition/1"] });
report({ status: "done", summary: answer });"#,
                ),
                Exec(
                    "waking",
                    r#"await log.write({ kind: "note", text: "A dream is waiting on the captain.", cites: ["petition/1"] });
report({ status: "done", summary: "logged" });"#,
                ),
                Answer("1", "yes"),
                Exec(
                    "waking",
                    r#"await log.write({ kind: "event", text: "Recorded the captain's decision.", cites: ["petition/1"] });
report({ status: "done", summary: "logged" });"#,
                ),
                Resume,
            ],
        },
    ]);
    all
}

/// Scenarios in which the binary breaks the spec. Each should move to `full` once fixed.
fn gaps() -> Vec<Scenario> {
    Vec::new()
}

// ── driving the binary ─────────────────────────────────────────────────────

fn theseus(dir: &Path, args: &[&str], crash: Option<&str>) {
    let bin = env!("CARGO_BIN_EXE_theseus");
    let prlimit = crash.is_some()
        && Command::new("prlimit")
            .arg("--version")
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    // Core dumps off for the injected abort.
    let mut cmd = if prlimit {
        let mut c = Command::new("prlimit");
        c.args(["--core=1", "--", bin]);
        c
    } else {
        Command::new(bin)
    };
    cmd.args(args)
        .args(["--db", "ledger.db"])
        .current_dir(dir)
        .env_remove("THESEUS_UNDER")
        .env_remove("THESEUS_CRASH_AT");
    if let Some(at) = crash {
        cmd.env("THESEUS_CRASH_AT", at);
    }
    let out = cmd.output().expect("spawn theseus");
    let aborted = out.status.signal() == Some(6) || out.status.code() == Some(134);
    assert!(
        if crash.is_some() {
            aborted
        } else {
            out.status.success()
        },
        "theseus {args:?} (crash {crash:?}): {}\n{}{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A World in git whose Vision a run's Task serves.
fn world(dir: &Path) {
    let w = dir.join("world");
    std::fs::create_dir_all(&w).unwrap();
    std::fs::write(
        w.join("world.md"),
        "---\ntype: World\ntitle: Log\nstatus: stable\ntheseus:\n  vision: Keep an honest log.\n---\n\n# Log\n",
    )
    .unwrap();
    for args in [
        &["init", "--quiet", "--initial-branch=main"][..],
        &["config", "user.name", "Test"],
        &["config", "user.email", "test@example.invalid"],
        &["config", "commit.gpgsign", "false"],
        &["add", "world"],
        &["commit", "--quiet", "-m", "seed"],
    ] {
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
}

fn play(s: &Scenario) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for (i, step) in s.steps.iter().enumerate() {
        match *step {
            Exec(origin, code) | ExecCrash(origin, code, _) => {
                let file = format!("step{i}.ts");
                std::fs::write(d.join(&file), code).unwrap();
                let crash = match *step {
                    ExecCrash(.., at) => Some(at),
                    _ => None,
                };
                theseus(d, &["exec", &file, "--origin", origin], crash);
            }
            Run(turns) => {
                world(d);
                std::fs::write(d.join("turns.json"), turns).unwrap();
                theseus(
                    d,
                    &["run", "Keep the log", "--model", "mock:turns.json"],
                    None,
                );
            }
            Answer(petition, text) => theseus(d, &["answer", petition, text], None),
            World => world(d),
            Decide(args) => theseus(d, args, None),
            Resume => theseus(d, &["resume"], None),
        }
    }
    dir
}

// ── the ledger as a trace of Logbook.tla ──────────────────────────────────

/// A record in the spec's `src`: what a cite stands for when the entry is written. A petition is
/// its asker's question until the sovereign answers; from then on it is the Captain's decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Exec(ExecutionId),
    Call(ExecutionId, Seq),
    Question(PetitionId),
    Decision(PetitionId),
    /// A change to the World, its author's until it is decided.
    Proposed(ProposalId),
    Decided(ProposalId),
}

/// The spec's origin of a record: waking, dream or captain. A gate execution is waking work.
fn origin(o: Origin) -> &'static str {
    if o == Origin::Dream {
        "dream"
    } else {
        "waking"
    }
}

struct Exporter<'l> {
    ledger: &'l Ledger,
    /// Each entry's cites, as sources, so a `log/N` cite stands for what entry N cites.
    cited: BTreeMap<i64, BTreeSet<Source>>,
}

impl Exporter<'_> {
    fn source(&self, r: Ref, at: &str) -> BTreeSet<Source> {
        match r {
            Ref::Exec(id) => [Source::Exec(id)].into(),
            Ref::Call(id, seq) => [Source::Call(id, seq)].into(),
            Ref::Petition(id) => {
                let p = self.ledger.petition(id).unwrap();
                if p.answered_at.as_deref().is_some_and(|a| a <= at) {
                    [Source::Decision(id)].into()
                } else {
                    [Source::Question(id)].into()
                }
            }
            Ref::Log(id) => self.cited[&id.0].clone(),
            Ref::Task(_) | Ref::Word(_) => panic!("an entry cites {r}"),
            Ref::Proposal(id) => {
                let p = self.ledger.proposal(id).unwrap();
                if p.decision.is_some_and(|d| d.at.as_str() <= at) {
                    [Source::Decided(id)].into()
                } else {
                    [Source::Proposed(id)].into()
                }
            }
        }
    }

    /// When the record appeared, and the spec's origin of it.
    fn created(&self, s: Source) -> (String, &'static str) {
        let exec = |id| self.ledger.execution(id).unwrap();
        match s {
            Source::Exec(id) => {
                let e = exec(id);
                (e.started_at, origin(e.origin))
            }
            Source::Call(id, seq) => {
                let j = self.ledger.journal_entry(id, seq).unwrap().unwrap();
                (j.at, origin(exec(id).origin))
            }
            // Opened with the park call's intent; a petition a policy asked has no intent yet.
            Source::Question(id) => {
                let p = self.ledger.petition(id).unwrap();
                let e = exec(p.execution);
                let at = match self.ledger.journal_entry(p.execution, p.seq).unwrap() {
                    Some(j) => j.at,
                    None => e.started_at,
                };
                (at, origin(e.origin))
            }
            Source::Decision(id) => (
                self.ledger.petition(id).unwrap().answered_at.unwrap(),
                "captain",
            ),
            Source::Proposed(id) => {
                let p = self.ledger.proposal(id).unwrap();
                (p.at, origin(exec(p.execution).origin))
            }
            Source::Decided(id) => {
                let d = self.ledger.proposal(id).unwrap().decision.unwrap();
                let by = match d.by {
                    Decider::Human => "captain",
                    Decider::Captain => "waking",
                };
                (d.at, by)
            }
        }
    }
}

fn label(s: Source) -> String {
    match s {
        Source::Exec(id) => format!("{id}"),
        Source::Call(id, seq) => format!("{id}#{seq}"),
        Source::Question(id) => format!("{id} asked"),
        Source::Decision(id) => format!("{id} answered"),
        Source::Proposed(id) => format!("{id} made"),
        Source::Decided(id) => format!("{id} decided"),
    }
}

/// The trace: TLA+ records, one per event, and how many sources and entries it holds.
fn export(ledger: &Ledger) -> (Vec<String>, usize, usize) {
    let entries: Vec<LogEntry> = ledger.logbook(None).unwrap();
    let ids: Vec<i64> = entries.iter().map(|e| e.id.0).collect();
    let expected: Vec<i64> = (1..=entries.len() as i64).collect();
    // The spec's `corrects` is a position in the log; with no entry missing it is the id.
    assert_eq!(ids, expected, "LogAppendOnly: the logbook lost an entry");

    let mut x = Exporter {
        ledger,
        cited: BTreeMap::new(),
    };
    for e in &entries {
        let sources = e.cites.iter().flat_map(|&r| x.source(r, &e.at)).collect();
        x.cited.insert(e.id.0, sources);
    }
    // Every decision the Captain made, cited or not: CaptainLogged is about all of them.
    let mut sources: BTreeSet<Source> = x.cited.values().flatten().copied().collect();
    let mut p = 1;
    while let Ok(petition) = ledger.petition(PetitionId(p)) {
        if petition.answer.is_some() {
            sources.insert(Source::Decision(petition.id));
        }
        p += 1;
    }
    for p in ledger.proposals().unwrap() {
        if p.decision.is_some() {
            sources.insert(Source::Decided(p.id));
        }
    }

    // Commit order. A record commits before the entry that cites it, so on a tie in the clock
    // the record goes first.
    enum Item<'a> {
        Source(Source, &'static str),
        Entry(&'a LogEntry),
    }
    let mut timeline: Vec<(String, u8, Item)> = sources
        .iter()
        .map(|&s| {
            let (at, o) = x.created(s);
            (at, 0, Item::Source(s, o))
        })
        .chain(entries.iter().map(|e| (e.at.clone(), 1, Item::Entry(e))))
        .collect();
    timeline.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    let number: BTreeMap<Source, usize> = timeline
        .iter()
        .filter_map(|(_, _, item)| match item {
            Item::Source(s, _) => Some(*s),
            Item::Entry(_) => None,
        })
        .zip(1..)
        .collect();

    let mut records = Vec::new();
    let mut dreaming = false;
    let mut appended = 0;
    for (_, _, item) in &timeline {
        // The ship's mode follows whoever acts: a dream, or a dream execution's call.
        let needs_dream = match item {
            Item::Source(_, o) => *o == "dream",
            Item::Entry(e) => e
                .call
                .is_some_and(|(id, _)| ledger.execution(id).unwrap().origin == Origin::Dream),
        };
        if needs_dream != dreaming {
            dreaming = needs_dream;
            records.push(format!(
                "[ev |-> \"{}\"]",
                if dreaming { "Sleep" } else { "Wake" }
            ));
        }
        records.push(match item {
            Item::Source(s, o) => format!(
                "[ev |-> \"Source\", origin |-> \"{o}\", ref |-> \"{}\"]",
                label(*s)
            ),
            Item::Entry(e) => {
                appended += 1;
                assert_eq!(e.id.0, appended, "entries commit in id order");
                let cites: Vec<String> = x.cited[&e.id.0]
                    .iter()
                    .map(|s| number[s].to_string())
                    .collect();
                format!(
                    "[ev |-> \"Entry\", cites |-> {{{}}}, signer |-> \"{}\", dream |-> {}, corrects |-> {}, watch |-> \"{}\", ref |-> \"{}\"]",
                    cites.join(", "),
                    if e.signer == CAPTAIN { "captain" } else { "crew" },
                    if e.dream { "TRUE" } else { "FALSE" },
                    e.corrects.map_or(0, |c| c.0),
                    e.watch,
                    e.id
                )
            }
        });
    }
    (records, number.len(), entries.len())
}

fn block(scenarios: &[Scenario]) -> String {
    let traces: Vec<(Vec<String>, usize, usize)> = std::thread::scope(|scope| {
        let handles: Vec<_> = scenarios
            .iter()
            .map(|s| {
                scope.spawn(move || {
                    let dir = play(s);
                    export(&Ledger::open(&dir.path().join("ledger.db")).unwrap())
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let names: Vec<String> = scenarios
        .iter()
        .map(|s| format!("\"{}\"", s.name))
        .collect();
    let bodies: Vec<String> = traces
        .iter()
        .map(|(records, _, _)| format!("  <<\n    {}\n  >>", records.join(",\n    ")))
        .collect();
    format!(
        "TraceNames == <<\n  {}\n>>\nTraceMaxSrc == {}\nTraceMaxLog == {}\nTraces == <<\n{}\n>>\n",
        names.join(",\n  "),
        traces.iter().map(|t| t.1).max().unwrap_or(0).max(1),
        traces.iter().map(|t| t.2).max().unwrap_or(0).max(1),
        bodies.join(",\n")
    )
}

#[test]
fn export_logbook_traces_for_tlc() {
    let Ok(out) = std::env::var("THESEUS_LOGBOOK_TRACE_OUT") else {
        return;
    };
    let scenarios = if std::env::var("THESEUS_TRACE_SET").as_deref() == Ok("sample") {
        sample()
    } else {
        full()
    };
    std::fs::write(&out, block(&scenarios)).unwrap();
    println!("wrote {} traces to {out}", scenarios.len());
    let gaps = gaps();
    if let Ok(gaps_out) = std::env::var("THESEUS_LOGBOOK_GAPS_OUT")
        && !gaps.is_empty()
    {
        std::fs::write(&gaps_out, block(&gaps)).unwrap();
        println!("wrote {} known-gap traces to {gaps_out}", gaps.len());
    }
}
