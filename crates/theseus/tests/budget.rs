//! Budgets from the configuration and spend for people: `theseus budget`, and what `theseus why`
//! says a run spent and why it stopped. Spend is written through the ledger, as a metered run
//! writes it.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::json;
use theseus_host::ledger::{
    EntryKind, Ledger, NewExecution, NewRun, NewSpend, NewTask, Origin, PlankSet, RunId, Spender,
    TaskId, TaskStatus, Tokens,
};

fn theseus(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_theseus"))
        .env_remove("THESEUS_UNDER")
        .args(args)
        .args(["--db", "ledger.db"])
        .current_dir(dir)
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = theseus(dir, args);
    assert!(
        out.status.success(),
        "theseus {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn ledger(dir: &Path) -> Ledger {
    Ledger::open(&dir.join("ledger.db")).unwrap()
}

fn task(l: &Ledger) -> TaskId {
    l.create_task(&NewTask {
        title: "sort the notes".into(),
        serves: "goals/voyage.md".into(),
        status: TaskStatus::Active,
        parent: None,
        created_by: None,
    })
    .unwrap()
}

fn run(l: &Ledger, task: TaskId, origin: Origin, role: &str) -> RunId {
    l.create_run(&NewRun {
        task,
        origin,
        role: role.into(),
        model: "deep".into(),
        plank_set: PlankSet::default(),
        world: None,
    })
    .unwrap()
}

fn spend(l: &Ledger, by: Spender, model: &str, input: u64, output: u64, cost: Option<f64>) {
    l.record_spend(&NewSpend {
        by,
        model: model.into(),
        tokens: Tokens {
            input,
            output,
            cache_read: 0,
            cache_write: 0,
        },
        cost,
    })
    .unwrap();
}

#[test]
fn the_configured_budgets_are_in_force_and_a_days_spend_is_split_three_ways() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::write(
        d.join("config.toml"),
        "[budget]\ndaily = { tokens = 1000, cost = 2.5 }\nrun = { tokens = 600 }\n\n[dreaming]\ntime = \"03:00\"\n",
    )
    .unwrap();
    let l = ledger(d);
    let out = ok(d, &["budget"]);
    assert!(
        out.contains("budgets  daily 1,000 tokens or $2.50 · task no limit · run 600 tokens"),
        "{out}"
    );
    assert!(out.contains("from config.toml"), "{out}");
    assert!(out.contains("left today 1,000 tokens · $2.5000"), "{out}");

    let t = task(&l);
    let r = run(&l, t, Origin::Waking, "scout");
    spend(
        &l,
        Spender::Turn { run: r, turn: 1 },
        "anthropic/claude",
        200,
        50,
        Some(0.5),
    );
    spend(
        &l,
        Spender::Turn { run: r, turn: 2 },
        "anthropic/claude",
        300,
        50,
        Some(0.75),
    );
    let dream = l
        .create_execution(&NewExecution {
            run_id: None,
            code: "replay".into(),
            origin: Origin::Dream,
            plank_set: PlankSet::default(),
            role: "cartographer".into(),
            model: None,
        })
        .unwrap();
    spend(
        &l,
        Spender::Call {
            execution: dream,
            seq: 1,
        },
        "local/llama",
        90,
        10,
        None,
    );

    let out = ok(d, &["budget"]);
    assert!(
        out.contains("spent 700 tokens (in 590 · out 110) · $1.2500 + 1 unpriced · 3 requests"),
        "{out}"
    );
    assert!(out.contains("left today 300 tokens · $1.2500"), "{out}");
    for line in [
        "by origin\n  waking  600 tokens",
        "  dream   100 tokens (in 90 · out 10) · cost unknown (no price) · 1 request",
        "by role\n  scout         600 tokens",
        "by model\n  anthropic/claude  600 tokens",
    ] {
        assert!(out.contains(line), "{line:?} in:\n{out}");
    }
    // Another day has its own spend.
    assert!(ok(d, &["budget", "--date", "2020-01-01"]).contains("spent 0 tokens"));

    // A changed configuration is in force at the next command.
    std::fs::write(
        d.join("config.toml"),
        "[budget]\ndaily = { tokens = 2000 }\n",
    )
    .unwrap();
    assert!(ok(d, &["budget"]).contains("left today 1,300 tokens"));
    // So does taking it away.
    std::fs::remove_file(d.join("config.toml")).unwrap();
    let out = ok(d, &["budget"]);
    assert!(
        out.contains("budgets  daily no limit · task no limit · run no limit"),
        "{out}"
    );
    // What dreams spent is told, and that nothing limits them either.
    assert!(out.contains("left today unlimited"), "{out}");
    let dreamt = out.lines().find(|l| l.contains("dreams spent")).unwrap();
    assert!(dreamt.ends_with(" tokens; no limit is set"), "{dreamt}");
    assert!(!dreamt.contains(" of "), "{dreamt}");
    assert!(out.contains("from config.toml does not exist"), "{out}");
}

#[test]
fn a_mistyped_budget_is_refused_before_anything_runs() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::write(d.join("config.toml"), "[budget]\ndaly = { tokens = 1 }\n").unwrap();
    let out = theseus(d, &["budget"]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("config.toml, line 2, column 1: ") && err.contains("there are daily"),
        "{err}"
    );
}

#[test]
fn why_says_what_a_run_spent_turn_by_turn_and_which_budget_stopped_it() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let l = ledger(d);
    let t = task(&l);
    let r = run(&l, t, Origin::Waking, "scout");
    let exec = l
        .create_call_execution(
            r,
            "t1-1",
            &NewExecution {
                run_id: None,
                code: "return 1".into(),
                origin: Origin::Waking,
                plank_set: PlankSet::default(),
                role: "scout".into(),
                model: None,
            },
        )
        .unwrap();
    for turn in 1..=3 {
        spend(
            &l,
            Spender::Turn { run: r, turn },
            "mock/mock",
            200,
            50,
            None,
        );
    }
    let stop = json!({
        "reason": "budget",
        "turns": 3,
        "spend": { "budget": "run", "measure": "tokens", "limit": 600, "spent": 750 }
    });
    l.append_session(
        r,
        &[
            (EntryKind::Message, json!({ "role": "user", "content": [] })),
            (EntryKind::End, stop),
        ],
    )
    .unwrap();

    let out = ok(d, &["why", &exec.to_string()]);
    for line in [
        "ended (budget: the run token budget ran out: 750 of 600 tokens spent, after 3 turns)",
        "spend    run/1: 750 tokens (in 600 · out 150) · cost unknown (no price) · 3 requests",
        "turn 1: 250 · turn 2: 250 · turn 3: 250",
        "spend    task/1: 750 tokens",
    ] {
        assert!(out.contains(line), "{line:?} in:\n{out}");
    }
}
