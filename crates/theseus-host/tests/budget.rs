//! `budget.remaining`: what a script reads is what the ledger says is left of the budgets that
//! bind its execution.

use serde_json::{Value, json};
use theseus_host::ledger::{
    Budgets, Cap, Ledger, NewRun, NewSpend, NewTask, Origin, PlankSet, Spender, TaskStatus, Tokens,
};
use theseus_host::{Completion, Engine, Launch, RunOutcome};

fn returned(outcome: RunOutcome) -> Value {
    match outcome {
        RunOutcome::Done {
            completion: Completion::Return(v),
            ..
        } => v,
        other => panic!("expected a return, got {other:?}"),
    }
}

fn launch(code: &str) -> Launch {
    Launch {
        code: code.into(),
        origin: Origin::Waking,
        role: "scout".into(),
        model: None,
        run_id: None,
    }
}

const READ: &str = "return await budget.remaining();";

#[test]
fn a_script_reads_what_is_left_of_its_runs_task_and_days_budgets() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.db");
    let mut engine = Engine::new(Ledger::open(&db).unwrap());

    // Nothing capped: every field is null.
    let free = engine.start(launch(READ)).unwrap();
    assert_eq!(
        returned(engine.run(free).unwrap()),
        json!({ "tokens": null, "cost": null, "wallTimeMs": null, "turns": null, "hostCalls": null })
    );

    let ledger = Ledger::open(&db).unwrap();
    ledger
        .set_budgets(
            &Budgets {
                daily: Cap {
                    tokens: Some(10_000),
                    cost: Some(1.0),
                },
                task: Cap::default(),
                run: Cap {
                    tokens: Some(500),
                    cost: None,
                },
                turns: None,
            },
            "test",
        )
        .unwrap();
    let task = ledger
        .create_task(&NewTask {
            title: "t".into(),
            serves: "goals/voyage.md".into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    let run = ledger
        .create_run(&NewRun {
            task,
            origin: Origin::Waking,
            role: "scout".into(),
            model: "mock".into(),
            plank_set: PlankSet::default(),
            world: None,
        })
        .unwrap();
    for turn in 1..=2 {
        ledger
            .record_spend(&NewSpend {
                by: Spender::Turn { run, turn },
                model: "mock/mock".into(),
                tokens: Tokens {
                    input: 150,
                    output: 50,
                    cache_read: 0,
                    cache_write: 0,
                },
                cost: Some(0.25),
            })
            .unwrap();
    }

    // In the run: the run's cap binds tightest on tokens, the day's on money.
    let inside = engine.start_call(launch(READ), run, "t3-1").unwrap();
    let left = returned(engine.run(inside).unwrap());
    assert_eq!(
        (left["tokens"].clone(), left["cost"].clone()),
        (json!(100), json!(0.5))
    );

    // Outside any run only the day's budget binds.
    let outside = engine.start(launch(READ)).unwrap();
    let left = returned(engine.run(outside).unwrap());
    assert_eq!(left["tokens"], json!(9_600));
}
