//! A metered `theseus run` end to end: the real binary, canned turns that report their usage at a
//! price, budgets from the configuration. Every turn is a spend row, each script reads what is
//! left shrinking, and the run stops for budget with the reason in the ledger and in `why`.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};
use theseus_host::ledger::{Ledger, RunId, SpendOf, Spender};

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
    assert!(out.status.success(), "git {args:?}");
}

/// A World in git whose Goal reaches its Vision.
fn fixture() -> tempfile::TempDir {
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

fn theseus(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_theseus"))
        .env_remove("THESEUS_UNDER")
        .args(args)
        .args(["--db", "ledger.db"])
        .current_dir(dir)
        .output()
        .unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_run_spends_turn_by_turn_and_stops_when_its_budget_runs_out() {
    let dir = fixture();
    let d = dir.path();
    write(
        d,
        "config.toml",
        "[budget]\nrun = { tokens = 600 }\ndaily = { tokens = 100000, cost = 5.0 }\n",
    );
    let read = "return await budget.remaining();";
    let turn = || json!({ "run": [read], "usage": { "input": 200, "output": 50 } });
    write(
        d,
        "turns.json",
        &json!({
            "provider": "mock",
            "pricing": { "input": 3.0, "output": 15.0 },
            "turns": [turn(), turn(), turn(), { "text": "never asked" }],
        })
        .to_string(),
    );
    let out = theseus(
        d,
        &[
            "run",
            "sort the notes",
            "--serves",
            "goals/voyage.md",
            "--model",
            "mock:turns.json",
        ],
    );
    assert!(
        !out.status.success(),
        "a run stopped for budget did not finish its work"
    );
    let printed = stdout(&out);
    assert!(
        printed.contains("the run token budget ran out: 750 of 600 tokens spent, after 3 turns"),
        "{printed}"
    );
    assert!(
        printed.contains("spent 750 tokens (in 600 · out 150) · $0.0040 · 3 requests"),
        "{printed}"
    );

    let l = Ledger::open(&d.join("ledger.db")).unwrap();
    let run = RunId(1);
    // One spend row per model request, its turn, its usage, its price.
    let rows = l.spend_rows(SpendOf::Run(run)).unwrap();
    let seen: Vec<(Spender, u64, String)> = rows
        .iter()
        .map(|r| (r.by, r.tokens.total(), format!("{:.6}", r.cost.unwrap())))
        .collect();
    let at = |turn| (Spender::Turn { run, turn }, 250, "0.001350".to_owned());
    assert_eq!(seen, [at(1), at(2), at(3)]);
    assert!(
        rows.iter()
            .all(|r| r.role == "crew" && r.model == "mock/mock")
    );

    // Each script saw what was left of the run's 600 tokens after its own turn.
    let left: Vec<Value> = (1..=3)
        .map(|n| {
            let e = l.call_execution(run, &format!("t{n}-1")).unwrap().unwrap();
            l.execution(e).unwrap().outcome.unwrap()["completion"]["return"]["tokens"].clone()
        })
        .collect();
    assert_eq!(left, [json!(350), json!(100), json!(0)]);

    let stop = l.run(run).unwrap().stop.unwrap();
    assert_eq!(
        stop,
        json!({ "reason": "budget", "turns": 3,
                "spend": { "budget": "run", "measure": "tokens", "limit": 600, "spent": 750 } })
    );
    let why = stdout(&theseus(d, &["why", "exec/1"]));
    assert!(
        why.contains(
            "ended (budget: the run token budget ran out: 750 of 600 tokens spent, after 3 turns)"
        ),
        "{why}"
    );
    assert!(
        why.contains("turn 1: 250 · turn 2: 250 · turn 3: 250"),
        "{why}"
    );
    let budget = stdout(&theseus(d, &["budget"]));
    assert!(
        budget.contains("spent 750 tokens (in 600 · out 150) · $0.0040 · 3 requests"),
        "{budget}"
    );
    assert!(budget.contains("by role\n  crew  750 tokens"), "{budget}");
}

/// Nothing limits the turns of a run until the user does, and then the limit that ended it is
/// named: the lower of the role's page and the configuration, or `--max-turns` before both.
#[test]
fn a_run_takes_the_turns_it_needs_unless_the_user_limits_them() {
    let dir = fixture();
    let d = dir.path();
    let turns: Vec<Value> = (0..60)
        .map(|_| json!({ "run": ["return 1;"] }))
        .chain([json!({ "text": "Sorted." })])
        .collect();
    write(d, "turns.json", &json!(turns).to_string());
    let page = |turns: u32| {
        write(
            d,
            "world/crew/crew.md",
            &format!("---\ntype: Crew Role\ntheseus:\n  role:\n    turns: {turns}\n---\n"),
        );
    };
    let config = |turns: u32| {
        let text = format!("[budget]\nrun = {{ turns = {turns} }}\n");
        write(d, "config.toml", &text);
    };
    let run = |more: &[&str]| {
        let mut args = vec!["run", "sort the notes", "--model", "mock:turns.json"];
        args.extend(more);
        theseus(d, &args)
    };
    let stopped = |out: Output, turns: u32, by: &str| {
        let said = stdout(&out);
        assert!(!out.status.success(), "{said}");
        let why = format!("it took all {turns} turns that {by} allows");
        assert!(said.contains(&why), "{why}: {said}");
        assert!(said.contains("raise that or take it out"), "{said}");
    };

    let out = run(&[]);
    assert!(out.status.success(), "{}", stdout(&out));
    let l = Ledger::open(&d.join("ledger.db")).unwrap();
    assert_eq!(l.run(RunId(1)).unwrap().stop.unwrap()["reason"], "stop");
    assert_eq!(l.calls_of(RunId(1)).unwrap().len(), 60);
    let roles = stdout(&theseus(d, &["crew", "crew"]));
    assert!(roles.contains("turns     no limit"), "{roles}");

    config(5);
    stopped(
        run(&[]),
        5,
        "the configuration (`run.turns` under [budget])",
    );
    let budget = stdout(&theseus(d, &["budget"]));
    assert!(budget.contains("· run 5 turns"), "{budget}");

    page(9);
    stopped(
        run(&[]),
        5,
        "the configuration (`run.turns` under [budget])",
    );
    page(3);
    stopped(run(&[]), 3, "crew/crew.md in the World (`turns`)");
    let roles = stdout(&theseus(d, &["crew", "crew"]));
    assert!(roles.contains("turns     at most 3"), "{roles}");

    stopped(run(&["--max-turns", "7"]), 7, "`--max-turns`");
    let why = stdout(&theseus(
        d,
        &[
            "why",
            &format!("exec/{}", l.calls_of(RunId(5)).unwrap()[6].0),
        ],
    ));
    assert!(why.contains("`--max-turns`"), "{why}");
}
