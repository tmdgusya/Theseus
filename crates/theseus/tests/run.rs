//! `theseus run` end to end: the real binary, a mock model fed canned turns, a temp World whose
//! Goal chain reaches its Vision, and the ledger it leaves behind.

use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};
use theseus_host::ledger::{
    CAPTAIN, EntryKind, ExecutionId, JournalState, Ledger, Ref, RunId, RunStatus, Status, TaskId,
    TaskStatus,
};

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

/// A World in git: Voyage serves Epoch serves the World (the Vision), plus a Goal on no thread.
fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path().join("world");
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
    write(
        &w,
        "goals/stray.md",
        "---\ntype: Goal\ntitle: A stray goal\nstatus: stable\ntheseus:\n  horizon: voyage\n---\n\nServes nothing.\n",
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

fn turns(dir: &Path, turns: Value) -> String {
    let path = dir.join("turns.json");
    std::fs::write(&path, turns.to_string()).unwrap();
    format!("mock:{}", path.display())
}

/// Runs the binary in `dir` with core dumps off (the crash injection aborts). Returns its output
/// and whether the injected crash fired.
fn theseus(dir: &Path, args: &[&str], crash: Option<&str>) -> (Output, bool) {
    let bin = env!("CARGO_BIN_EXE_theseus");
    let prlimit = Command::new("prlimit")
        .arg("--version")
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    let mut cmd = if prlimit {
        let mut c = Command::new("prlimit");
        c.args(["--core=1", "--", bin]);
        c
    } else {
        Command::new(bin)
    };
    cmd.args(args)
        .args(["--db", "ledger.db", "--events", "events.jsonl"])
        .current_dir(dir)
        .env_remove("THESEUS_UNDER")
        .env_remove("THESEUS_CRASH_AT");
    if let Some(c) = crash {
        cmd.env("THESEUS_CRASH_AT", c);
    }
    let out = cmd.output().unwrap();
    let crashed = out.status.signal() == Some(6) || out.status.code() == Some(134);
    (out, crashed)
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let (out, crashed) = theseus(dir, args, None);
    assert!(
        !crashed && out.status.success(),
        "theseus {args:?}: {}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn ledger(dir: &Path) -> Ledger {
    Ledger::open(&dir.join("ledger.db")).unwrap()
}

fn events(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join("events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn count(events: &[Value], name: &str) -> usize {
    events.iter().filter(|e| e["event"] == name).count()
}

/// The transcript as (kind, role or end reason, tool call id) triples, checking the chain.
fn transcript(l: &Ledger, run: RunId) -> Vec<(String, Option<String>)> {
    let entries = l.session(run).unwrap();
    for pair in entries.windows(2) {
        assert_eq!(
            pair[1].parent,
            Some(pair[0].id),
            "the transcript is one chain"
        );
    }
    entries
        .iter()
        .map(|e| match e.kind {
            EntryKind::Message => (
                e.body["role"].as_str().unwrap().to_owned(),
                e.body["call_id"].as_str().map(str::to_owned),
            ),
            EntryKind::End => (format!("end:{}", e.body["reason"].as_str().unwrap()), None),
        })
        .collect()
}

fn result_text(l: &Ledger, run: RunId, call: &str) -> (bool, Value) {
    let entry = l
        .session(run)
        .unwrap()
        .into_iter()
        .find(|e| e.body["call_id"] == call)
        .unwrap();
    let text = entry.body["content"][0]["text"].as_str().unwrap();
    (
        entry.body["is_error"].as_bool().unwrap(),
        serde_json::from_str(text).unwrap(),
    )
}

#[test]
fn a_goal_runs_to_a_report_through_a_petition_and_traces_back_to_the_vision() {
    let dir = fixture();
    let d = dir.path();
    let model = turns(
        d,
        json!([
            { "text": "First, the notes and why they matter.",
              "run": ["const notes = await fs.read('notes.txt');\nconst task = await thread.task();\nconst path = await canon.why(task.serves);\nreturn { lines: notes.trim().split('\\n').length, task: task.id, reaches: path.reachesVision };"] },
            { "run": ["const notes = await fs.read('notes.txt');\nawait fs.write('tidy.txt', notes.trim().split('\\n').sort().join('\\n') + '\\n');\nreturn await log.write({ kind: 'event', text: 'Read the notes in {exec/1.calls} host calls; wrote tidy.txt.', cites: ['exec/1'] });"] },
            { "run": ["const answer = await petition.ask({ question: 'Replace notes.txt with tidy.txt?' });\nif (answer === 'yes') await fs.write('notes.txt', await fs.read('tidy.txt'));\nreport({ status: 'done', summary: `sorted; the sovereign said ${answer}` });"] }
        ]),
    );
    let out = ok(
        d,
        &[
            "run",
            "Sort the notes",
            "--serves",
            "goals/voyage.md",
            "--model",
            &model,
        ],
    );
    assert!(out.contains("waits for the sovereign"), "{out}");

    let l = ledger(d);
    let run = RunId(1);
    assert_eq!(l.run(run).unwrap().status, RunStatus::Running);
    assert_eq!(
        std::fs::read_to_string(d.join("tidy.txt")).unwrap(),
        "apple\nfig\npear\n"
    );
    assert_eq!(
        std::fs::read_to_string(d.join("notes.txt")).unwrap(),
        "pear\napple\nfig\n"
    );
    let petitions = ok(d, &["petitions"]);
    assert!(
        petitions.contains("petition/1") && petitions.contains("Replace notes.txt"),
        "{petitions}"
    );

    let answered = ok(d, &["answer", "1", "yes"]);
    assert!(answered.contains("log/2"), "{answered}");
    let resumed = ok(d, &["resume"]);
    assert!(resumed.contains("reported done"), "{resumed}");

    // The world changed exactly as the scripts said.
    assert_eq!(
        std::fs::read_to_string(d.join("notes.txt")).unwrap(),
        "apple\nfig\npear\n"
    );

    // Ledger: the Task, the Run and its planks, three executions bound to the three calls.
    let l = ledger(d);
    let task = l.task(TaskId(1)).unwrap();
    assert_eq!(
        (task.title.as_str(), task.serves.as_str()),
        ("Sort the notes", "goals/voyage.md")
    );
    assert_eq!(task.status, TaskStatus::Done);
    let r = l.run(run).unwrap();
    assert_eq!(r.status, RunStatus::Ended);
    assert_eq!(r.stop.as_ref().unwrap()["reason"], "concluded");
    for plank in ["role", "model", "host-api", "binary"] {
        assert!(
            r.plank_set.0.contains_key(plank),
            "run planks: {:?}",
            r.plank_set
        );
    }
    for (n, call) in [(1, "t1-1"), (2, "t2-1"), (3, "t3-1")] {
        let id = ExecutionId(n);
        assert_eq!(l.call_execution(run, call).unwrap(), Some(id));
        let e = l.execution(id).unwrap();
        assert_eq!(e.status, Status::Done, "{id}");
        assert_eq!(e.plank_set.0["binary"], r.plank_set.0["binary"]);
        assert!(
            l.journal(id)
                .unwrap()
                .iter()
                .all(|j| j.state == JournalState::Done)
        );
    }
    let journal: Vec<String> = l
        .journal(ExecutionId(1))
        .unwrap()
        .into_iter()
        .map(|j| j.key.name)
        .collect();
    assert_eq!(journal, ["fs.read", "thread.task", "canon.why"]);
    assert_eq!(
        transcript(&l, run),
        [
            ("user".into(), None),
            ("assistant".into(), None),
            ("tool_result".into(), Some("t1-1".into())),
            ("assistant".into(), None),
            ("tool_result".into(), Some("t2-1".into())),
            ("assistant".into(), None),
            ("tool_result".into(), Some("t3-1".into())),
            ("end:concluded".into(), None),
        ]
    );
    let (_, first) = result_text(&l, run, "t1-1");
    assert_eq!(
        first["value"],
        json!({"lines": 3, "task": "task/1", "reaches": true})
    );

    // Logbook: the crew entry with its number filled from the record, and the captain's entry.
    let book = l.logbook(None).unwrap();
    assert_eq!(book.len(), 2, "{book:?}");
    assert_eq!(
        book[0].text,
        "Read the notes in 3 host calls; wrote tidy.txt."
    );
    assert_eq!(book[0].signer, "crew (mock)");
    assert_eq!(book[0].call, Some((ExecutionId(2), 3)));
    assert_eq!(book[1].signer, CAPTAIN);
    assert_eq!(
        book[1].cites,
        [Ref::Petition(theseus_host::ledger::PetitionId(1))]
    );
    assert_eq!(book[1].call, None);

    // `theseus why` from the last execution reaches the Task and the Vision.
    let why = ok(d, &["why", "exec/3"]);
    for needle in [
        "exec/3 · done",
        "planks   binary=",
        "journal  3 calls: #1 petition.ask park",
        "task/1 \"Sort the notes\" · done",
        "goals/voyage.md ─serves→ goals/epoch.md \"Trustworthy notes\" ─serves→ world.md \"Notes\"",
        "✓ reaches the Vision: world.md",
    ] {
        assert!(why.contains(needle), "missing {needle:?} in:\n{why}");
    }
    // From the captain's entry: through the petition to the execution that asked it.
    let why = ok(d, &["why", "log/2"]);
    assert!(why.contains("no script wrote it"), "{why}");
    assert!(
        why.contains("asked by exec/3#1") && why.contains("✓ reaches the Vision"),
        "{why}"
    );

    let log = ok(d, &["log"]);
    assert!(
        log.contains("day watch") && log.contains("log/2 — captain"),
        "{log}"
    );

    // Sealing renders the day into the Canon as a Logbook page, in a commit.
    let day = &book[0].at[..10];
    let sealed = ok(d, &["log", "seal", "--date", day]);
    assert!(sealed.contains("sealed 2 entries"), "{sealed}");
    let page = std::fs::read_to_string(d.join(format!("world/logbook/{day}.md"))).unwrap();
    assert!(
        page.contains("type: Logbook") && page.contains("— captain · `log/2`"),
        "{page}"
    );
    let (out, _) = theseus(d, &["log", "seal", "--date", day], None);
    assert!(!out.status.success(), "a sealed day never reopens");
}

#[test]
fn a_task_on_a_broken_thread_is_traced_honestly() {
    let dir = fixture();
    let d = dir.path();
    let model = turns(
        d,
        json!([{ "run": ["report({ status: 'done', summary: 'nothing to do' });"] }]),
    );
    ok(
        d,
        &[
            "run",
            "Wander",
            "--serves",
            "goals/stray.md",
            "--model",
            &model,
        ],
    );
    let why = ok(d, &["why", "exec/1"]);
    assert!(why.contains("✗ does NOT reach the Vision"), "{why}");
    assert!(!why.contains("✓"), "{why}");
    // A Task must serve a Goal.
    let (out, _) = theseus(
        d,
        &["run", "x", "--serves", "notes.txt", "--model", &model],
        None,
    );
    assert!(!out.status.success());
}

#[test]
fn two_calls_in_one_message_the_first_throwing_each_get_one_result_in_order() {
    let dir = fixture();
    let d = dir.path();
    let model = turns(
        d,
        json!([
            { "run": ["throw new Error('boom');", "return 2;"],
              "calls": [{ "name": "run", "arguments": {} }] },
            { "run": ["report({ status: 'partial', summary: 'one of two' });"] }
        ]),
    );
    ok(
        d,
        &[
            "run",
            "Pair",
            "--serves",
            "goals/voyage.md",
            "--model",
            &model,
        ],
    );
    let l = ledger(d);
    let run = RunId(1);
    let kinds: Vec<(String, Option<String>)> = transcript(&l, run);
    assert_eq!(
        &kinds[1..5],
        [
            ("assistant".into(), None),
            ("tool_result".into(), Some("t1-1".into())),
            ("tool_result".into(), Some("t1-2".into())),
            ("tool_result".into(), Some("t1-3".into())),
        ]
    );
    let (err, first) = result_text(&l, run, "t1-1");
    assert!(err);
    assert_eq!(first["error"]["message"], "boom");
    assert_eq!(first["ref"], "exec/1");
    let (err, second) = result_text(&l, run, "t1-2");
    assert!(!err);
    assert_eq!(second["value"], 2);
    let (err, third) = result_text(&l, run, "t1-3");
    assert!(err, "a call without code is an error result, not a crash");
    assert_eq!(third["error"]["name"], "InvalidCall");
    assert_eq!(l.execution(ExecutionId(1)).unwrap().status, Status::Failed);
    assert_eq!(l.execution(ExecutionId(2)).unwrap().status, Status::Done);
    assert_eq!(l.task(TaskId(1)).unwrap().status, TaskStatus::Partial);
}

/// A crash at `at` during `theseus run`, then `theseus resume`: the loop finishes, the `once`
/// effect happened once, and the model was asked once per turn the transcript holds.
fn crash_then_resume(at: &str) -> (tempfile::TempDir, Vec<Value>) {
    let dir = fixture();
    let d = dir.path();
    let model = turns(
        d,
        json!([
            { "run": ["await sh('echo once >> once.log');\nawait fs.write('a.txt', 'a');\nreturn 1;"] },
            { "run": ["report({ status: 'done', summary: 'after the crash' });"] }
        ]),
    );
    let (out, crashed) = theseus(
        d,
        &[
            "run",
            "Crash",
            "--serves",
            "goals/voyage.md",
            "--model",
            &model,
        ],
        Some(at),
    );
    assert!(
        crashed,
        "{at}: the crash fired: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let before = ledger(d).session(RunId(1)).unwrap();
    assert!(!before.is_empty());

    ok(d, &["resume"]);
    let l = ledger(d);
    let after = l.session(RunId(1)).unwrap();
    assert_eq!(
        &after[..before.len()],
        &before[..],
        "{at}: the transcript only grew"
    );
    let r = l.run(RunId(1)).unwrap();
    assert_eq!(r.status, RunStatus::Ended, "{at}");
    assert_eq!(r.stop.unwrap()["reason"], "concluded", "{at}");
    let once = std::fs::read_to_string(d.join("once.log")).unwrap();
    assert_eq!(
        once.lines().count(),
        1,
        "{at}: the once effect ran {} times",
        once.lines().count()
    );
    let ev = events(d);
    let asked = count(&ev, "MessageStart");
    let answers = after
        .iter()
        .filter(|e| e.body["role"] == "assistant")
        .count();
    assert_eq!(
        (asked, answers),
        (2, 2),
        "{at}: the model was asked once per recorded turn"
    );
    (dir, ev)
}

#[test]
fn a_crash_after_the_effect_resumes_without_repeating_it() {
    let (dir, _) = crash_then_resume("1:after-effect");
    let l = ledger(dir.path());
    // The `once` call's outcome was lost with the process: the script sees `Interrupted`.
    let (err, result) = result_text(&l, RunId(1), "t1-1");
    assert!(err);
    assert_eq!(result["error"]["name"], "Interrupted");
}

#[test]
fn a_crash_after_the_execution_ends_reuses_its_outcome() {
    let (dir, ev) = crash_then_resume("ToolExecutionEnd:1");
    // exec/1 ran once, in the first process; the resume read its stored outcome.
    assert_eq!(count(&ev, "ExecutionStart"), 2);
    let (err, result) = result_text(&ledger(dir.path()), RunId(1), "t1-1");
    assert!(!err);
    assert_eq!(result["value"], 1);
}

#[test]
fn a_crash_right_after_the_model_answers_runs_the_call_once_on_resume() {
    let (dir, ev) = crash_then_resume("MessageEnd:2");
    assert_eq!(count(&ev, "ExecutionStart"), 2);
    let (err, _) = result_text(&ledger(dir.path()), RunId(1), "t1-1");
    assert!(!err);
}

#[test]
fn a_run_without_a_model_catalog_fails_before_creating_anything() {
    let dir = fixture();
    let d = dir.path();
    let empty = d.join("empty.toml");
    std::fs::write(&empty, "").unwrap();
    let (out, _) = theseus(
        d,
        &[
            "run",
            "x",
            "--model",
            "deep",
            "--catalog",
            empty.to_str().unwrap(),
        ],
        None,
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown model or alias"));
    assert!(ledger(d).open_runs().unwrap().is_empty());
}
