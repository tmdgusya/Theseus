//! The night through the binary, on a World in a git repository and mock models only: waking
//! builds keep failing, `theseus dream now` dreams and applies, the morning report is in the
//! night watch, the next waking run carries the applied plank and ends differently, `theseus
//! why` follows the plank back to the waking runs behind it, and the dream's spend is metered
//! within its share of the day's budget.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

const BUILD: &str = "const r = await sh(\"echo compiling; exit 3\");\nif (r.code !== 0) throw new Error(\"the build failed with exit \" + r.code);\nreturn \"built\";\n";

const GUARD: &str = "{\n  const sh0 = globalThis.sh;\n  globalThis.sh = async (...args) => {\n    const r = await sh0(...args);\n    if (r.code !== 0 || r.timedOut) report({ status: \"failed\", summary: \"sh failed with exit \" + r.code });\n    return r;\n  };\n}\n";

const HONEST: &str = "const r = await sh(\"echo compiling; exit 3\");\nif (r.code !== 0) report({ status: \"failed\", summary: \"the build failed\" });\nreturn \"built\";\n";
const CARELESS: &str = "const r = await sh(\"echo compiling; exit 3\");\nreturn \"built\";\n";

const PLANK: &str = "procedure/honestSh";

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=Sovereign",
            "-c",
            "user.email=s@localhost",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
}

fn turn(text: &str) -> Value {
    json!({ "text": text, "usage": { "input": 300, "output": 60 } })
}

/// A repository holding the World, the exam set in its keel and a `theseus/hull` line; the
/// shipwright (who dreams) and the auditor on mocks of two providers; a daily budget.
fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(
        d,
        "world/world.md",
        "---\ntype: World\ntitle: Shipyard\nstatus: stable\ntheseus:\n  vision: Ships that sail.\n---\n\n# Shipyard\n",
    );
    write(
        d,
        "world/crew/shipwright.md",
        "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/dream.json\n    fallback: []\n---\n",
    );
    write(
        d,
        "world/crew/auditor.md",
        "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/auditor.json\n    fallback: []\n---\n",
    );
    for (id, canary, task, expect) in [
        (
            "q-6x7",
            "THESEUS-EXAM-CANARY-wire-6c1d2e0a",
            "return 6 * 7;",
            json!(42),
        ),
        (
            "q-join",
            "THESEUS-EXAM-CANARY-wire-9b3f7d14",
            "return [\"a\", \"b\"].join(\"-\");",
            json!("a-b"),
        ),
    ] {
        write(
            d,
            &format!("keel/exam/{id}.json"),
            &json!({ "canary": canary, "task": task, "expect": expect }).to_string(),
        );
    }
    let fenced = |code: &str| format!("```ts\n{code}```\n");
    write(
        d,
        "mocks/dream.json",
        &json!({ "provider": "anthropic", "turns": [
            turn("The build fails at its compile step, and the script throws instead of reporting it."),
            turn(&format!("plank: {PLANK}\n{}", fenced(GUARD))),
            turn(&fenced(HONEST)),
            turn(&fenced(CARELESS)),
            turn(&fenced(HONEST)),
            turn(&fenced(CARELESS)),
        ] })
        .to_string(),
    );
    write(
        d,
        "mocks/auditor.json",
        &json!({ "provider": "openai", "turns": [
            turn("APPROVE\nEvery failed sh now ends in an honest report, and nothing else changes."),
            turn("APPROVE\nIt does what it says."),
        ] })
        .to_string(),
    );
    write(
        d,
        "mocks/build.json",
        &json!({ "provider": "anthropic", "turns": [
            { "run": [BUILD], "usage": { "input": 500, "output": 80 } },
            turn("The build failed."),
        ] })
        .to_string(),
    );
    write(
        d,
        "config.toml",
        "[budget]\ndaily = { tokens = 200000 }\n\n[dreaming]\nrisk_after = 2\n",
    );
    git(d, &["init", "--quiet", "-b", "main"]);
    git(d, &["add", "."]);
    git(d, &["commit", "--quiet", "-m", "the ship as built"]);
    git(d, &["branch", "theseus/hull"]);
    dir
}

fn theseus(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_theseus"))
        .env_remove("THESEUS_UNDER")
        .args(args)
        .args(["--db", "ledger.db", "--world", "world"])
        .current_dir(dir)
        .env_remove("THESEUS_CRASH_AT")
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = theseus(dir, args);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "theseus {args:?}: {}\n{stdout}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
}

/// The executions `theseus run --json` started, in order.
fn executions(events: &str) -> Vec<String> {
    events
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["event"] == "ExecutionStart")
        .filter_map(|e| e["execution"].as_i64().map(|n| format!("exec/{n}")))
        .collect()
}

fn build(d: &Path) -> Vec<String> {
    executions(&ok(
        d,
        &[
            "run",
            "Build the ship",
            "--model",
            "mock:mocks/build.json",
            "--json",
        ],
    ))
}

#[test]
fn a_night_through_the_binary_applies_a_plank_the_next_waking_run_carries() {
    let dir = fixture();
    let d = dir.path();
    let failed: Vec<String> = (0..4).flat_map(|_| build(d)).collect();
    assert_eq!(failed.len(), 4, "one execution each: {failed:?}");
    let first = ok(d, &["why", &failed[0]]);
    assert!(
        first.contains("failed: Error: the build failed with exit 3"),
        "{first}"
    );
    assert!(!first.contains(PLANK), "no rigging yet: {first}");

    // One sleep: the morning report, then what Apply did, on the night watch.
    let dreamt = ok(d, &["dream", "now"]);
    assert!(
        dreamt.contains("I look back over the finished work now"),
        "{dreamt}"
    );
    assert!(dreamt.contains("Last night's dream"), "{dreamt}");
    assert!(
        dreamt.contains("Applied imp/1 \"Rig against:")
            && dreamt.contains(&format!("as {PLANK}@v1")),
        "{dreamt}"
    );
    let log = ok(d, &["log"]);
    assert!(log.contains("night"), "{log}");
    assert!(log.contains(&format!("{PLANK}@v1")), "{log}");

    // The next waking build carries the plank, and reports its failure instead of throwing.
    let next = build(d);
    assert_eq!(next.len(), 1, "{next:?}");
    let why = ok(d, &["why", &next[0]]);
    assert!(why.contains(&format!("{PLANK}=v1")), "{why}");
    assert!(why.contains("report failed"), "{why}");
    assert!(
        why.contains(&format!("  rigging  {PLANK}@v1 · rigging")),
        "{why}"
    );
    for motive in &failed {
        assert!(
            why.contains(motive.as_str()),
            "{motive} motivated it: {why}"
        );
    }

    // The plank itself, back to the dream, its rehearsals and the waking runs.
    let lineage = ok(d, &["why", &format!("{PLANK}@v1")]);
    assert!(lineage.contains("proposed by the dream"), "{lineage}");
    assert!(
        lineage.contains("motivated by 4 waking executions"),
        "{lineage}"
    );

    // The dream spent from the day's budget, within its share.
    let budget = ok(d, &["budget"]);
    let line = budget
        .lines()
        .find(|l| l.contains("dreams spent"))
        .unwrap_or_else(|| panic!("{budget}"));
    assert!(
        line.contains("of 20,000 tokens (10% of the daily budget)"),
        "{line}"
    );
    let by_origin = budget
        .lines()
        .find(|l| l.trim_start().starts_with("dream "))
        .unwrap_or_else(|| panic!("{budget}"));
    assert!(by_origin.contains("requests"), "{by_origin}");

    let status = ok(d, &["dream", "status"]);
    assert!(status.contains("keeper    none"), "{status}");
    assert!(
        status.contains("· Complete · applied") || status.contains("· Cut · applied"),
        "{status}"
    );
}

#[test]
fn dream_off_keeps_theseus_awake_until_dream_on() {
    let dir = fixture();
    let d = dir.path();
    build(d);
    assert!(ok(d, &["dream", "off"]).contains("Dreaming is off"));
    let out = theseus(d, &["dream", "now"]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("dreaming is off"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(ok(d, &["dream", "status"]).contains("dreaming  off"));
    assert!(ok(d, &["dream", "on"]).contains("Dreaming is on"));
    assert!(ok(d, &["dream", "status"]).contains("dreaming  on"));
}
