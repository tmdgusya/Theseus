//! Spend and budgets: what the ledger records for every model request, and how it answers what
//! a day, a Task, a run or an execution spent and what is left.

use std::path::Path;

use rusqlite::Connection;
use serde_json::json;
use theseus_ledger::*;

fn ledger(dir: &Path) -> Ledger {
    Ledger::open(&dir.join("ledger.db")).unwrap()
}

fn raw(dir: &Path) -> Connection {
    Connection::open(dir.join("ledger.db")).unwrap()
}

fn task(l: &Ledger) -> TaskId {
    l.create_task(&NewTask {
        title: "chart the harbour".into(),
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

fn tokens(input: u64, output: u64) -> Tokens {
    Tokens {
        input,
        output,
        cache_read: 0,
        cache_write: 0,
    }
}

fn turn(l: &Ledger, run: RunId, turn: u32, used: Tokens, cost: Option<f64>) {
    l.record_spend(&NewSpend {
        by: Spender::Turn { run, turn },
        model: "anthropic/claude".into(),
        tokens: used,
        cost,
    })
    .unwrap();
}

#[test]
fn every_request_is_charged_where_it_was_made() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let t = task(&l);
    let first = run(&l, t, Origin::Waking, "scout");
    let second = run(&l, t, Origin::Waking, "auditor");
    turn(&l, first, 1, tokens(100, 20), Some(0.5));
    turn(&l, first, 2, tokens(200, 30), None);
    turn(&l, second, 1, tokens(10, 5), Some(0.25));
    // A dream's model.ask: an execution's call, outside any run.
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
    l.record_spend(&NewSpend {
        by: Spender::Call {
            execution: dream,
            seq: 3,
        },
        model: "openai/gpt".into(),
        tokens: Tokens {
            input: 7,
            output: 1,
            cache_read: 40,
            cache_write: 2,
        },
        cost: Some(0.125),
    })
    .unwrap();

    let of_first = l.spend(SpendOf::Run(first)).unwrap();
    assert_eq!(of_first.requests, 2);
    assert_eq!(of_first.tokens, tokens(300, 50));
    assert_eq!((of_first.cost, of_first.unpriced), (0.5, 1));
    let of_task = l.spend(SpendOf::Task(t)).unwrap();
    assert_eq!((of_task.requests, of_task.tokens.total()), (3, 365));
    assert_eq!(of_task.cost, 0.75);
    let of_dream = l.spend(SpendOf::Execution(dream)).unwrap();
    assert_eq!((of_dream.requests, of_dream.tokens.total()), (1, 50));
    let today = l.spend(SpendOf::Day(None)).unwrap();
    assert_eq!((today.requests, today.tokens.total()), (4, 415));

    let by_origin = l.spend_by(None, SpendGroup::Origin).unwrap();
    let totals: Vec<(&str, u64)> = by_origin
        .iter()
        .map(|(o, s)| (o.as_str(), s.tokens.total()))
        .collect();
    assert_eq!(totals, [("waking", 365), ("dream", 50)]);
    let roles: Vec<String> = l
        .spend_by(None, SpendGroup::Role)
        .unwrap()
        .into_iter()
        .map(|(r, _)| r)
        .collect();
    assert_eq!(roles, ["scout", "cartographer", "auditor"]);

    // The ledger stamps origin and role from the run; the turns read back in order.
    let rows = l.spend_rows(SpendOf::Run(first)).unwrap();
    let seen: Vec<(Spender, Origin, &str, Option<f64>)> = rows
        .iter()
        .map(|r| (r.by, r.origin, r.role.as_str(), r.cost))
        .collect();
    assert_eq!(
        seen,
        [
            (
                Spender::Turn {
                    run: first,
                    turn: 1
                },
                Origin::Waking,
                "scout",
                Some(0.5)
            ),
            (
                Spender::Turn {
                    run: first,
                    turn: 2
                },
                Origin::Waking,
                "scout",
                None
            ),
        ]
    );
}

#[test]
fn a_call_from_a_runs_execution_spends_that_runs_budget() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let t = task(&l);
    let r = run(&l, t, Origin::Dream, "scout");
    let e = l
        .create_call_execution(
            r,
            "t1-1",
            &NewExecution {
                run_id: None,
                code: "await model.ask()".into(),
                origin: Origin::Dream,
                plank_set: PlankSet::default(),
                role: "scout".into(),
                model: None,
            },
        )
        .unwrap();
    l.record_spend(&NewSpend {
        by: Spender::Call {
            execution: e,
            seq: 1,
        },
        model: "mock/mock".into(),
        tokens: tokens(30, 3),
        cost: None,
    })
    .unwrap();
    let rows = l.spend_rows(SpendOf::Run(r)).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].run, rows[0].origin), (Some(r), Origin::Dream));
    assert_eq!(l.spend(SpendOf::Task(t)).unwrap().tokens.total(), 33);
}

#[test]
fn spend_names_who_spent_it_and_is_never_changed() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let t = task(&l);
    let r = run(&l, t, Origin::Waking, "scout");
    turn(&l, r, 1, tokens(1, 1), None);
    let unknown = l.record_spend(&NewSpend {
        by: Spender::Turn {
            run: RunId(99),
            turn: 1,
        },
        model: "m".into(),
        tokens: Tokens::default(),
        cost: None,
    });
    assert!(matches!(unknown, Err(Error::Invalid(_))));

    let conn = raw(dir.path());
    for sql in ["UPDATE spend SET input = 0", "DELETE FROM spend"] {
        let msg = conn.execute(sql, []).expect_err(sql).to_string();
        assert!(msg.contains("append-only"), "{msg}");
    }
    // A request is a turn or a call: never both, never neither.
    for (turn, execution, seq) in [("1", "1", "1"), ("NULL", "NULL", "NULL")] {
        let sql = format!(
            "INSERT INTO spend (run_id, turn, execution_id, seq, origin, role, model, input, output, cache_read, cache_write)
             VALUES (1, {turn}, {execution}, {seq}, 'waking', 'scout', 'm', 0, 0, 0, 0)"
        );
        assert!(conn.execute(&sql, []).is_err(), "{sql}");
    }
}

#[test]
fn a_budget_runs_out_at_its_cap_and_the_narrowest_is_named_first() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let t = task(&l);
    let first = run(&l, t, Origin::Waking, "scout");
    assert_eq!(l.overrun(Some(first)).unwrap(), None);
    assert_eq!(l.remaining(Some(first)).unwrap(), Remaining::default());

    let budgets = Budgets {
        daily: Cap {
            tokens: Some(1000),
            cost: Some(2.0),
        },
        task: Cap {
            tokens: Some(150),
            cost: None,
        },
        run: Cap {
            tokens: Some(100),
            cost: None,
        },
        turns: None,
    };
    assert!(l.set_budgets(&budgets, "test").unwrap());

    turn(&l, first, 1, tokens(50, 10), Some(0.5));
    assert_eq!(l.overrun(Some(first)).unwrap(), None);
    let left = l.remaining(Some(first)).unwrap();
    assert_eq!(left.tokens, Some(40));
    assert_eq!(left.cost, Some(1.5));
    // Outside a run only the day's budget binds.
    assert_eq!(l.remaining(None).unwrap().tokens, Some(940));

    turn(&l, first, 2, tokens(40, 10), None);
    assert_eq!(
        l.overrun(Some(first)).unwrap(),
        Some(Overrun {
            budget: Scope::Run,
            measure: Measure::Tokens {
                limit: 100,
                spent: 110
            }
        })
    );
    assert_eq!(l.remaining(Some(first)).unwrap().tokens, Some(0));

    // A new attempt at the Task has its own run budget but shares the Task's.
    let second = run(&l, t, Origin::Waking, "scout");
    assert_eq!(l.remaining(Some(second)).unwrap().tokens, Some(40));
    turn(&l, second, 1, tokens(40, 0), None);
    let over = l.overrun(Some(second)).unwrap().unwrap();
    assert_eq!(over.budget, Scope::Task);
    assert_eq!(
        over.to_string(),
        "the task token budget ran out: 150 of 150 tokens spent"
    );

    // Money: only priced requests count, and the day's cost cap binds every run.
    let other = run(&l, task(&l), Origin::Waking, "scout");
    turn(&l, other, 1, tokens(1, 1), Some(1.75));
    assert_eq!(
        l.overrun(Some(other)).unwrap(),
        Some(Overrun {
            budget: Scope::Daily,
            measure: Measure::Cost {
                limit: 2.0,
                spent: 2.25
            }
        })
    );
}

#[test]
fn an_overrun_is_plain_json() {
    let over = Overrun {
        budget: Scope::Daily,
        measure: Measure::Tokens {
            limit: 300,
            spent: 412,
        },
    };
    let value = serde_json::to_value(over).unwrap();
    assert_eq!(
        value,
        json!({ "budget": "daily", "measure": "tokens", "limit": 300, "spent": 412 })
    );
    assert_eq!(serde_json::from_value::<Overrun>(value).unwrap(), over);
}

#[test]
fn budgets_change_only_by_a_new_row() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    assert_eq!(l.budgets_set().unwrap(), None);
    // Setting what is already in force writes nothing.
    assert!(!l.set_budgets(&Budgets::default(), "a.toml").unwrap());
    let capped = Budgets {
        run: Cap {
            tokens: Some(5),
            cost: Some(0.1),
        },
        ..Budgets::default()
    };
    assert!(l.set_budgets(&capped, "a.toml").unwrap());
    assert!(!l.set_budgets(&capped, "b.toml").unwrap());
    let set = l.budgets_set().unwrap().unwrap();
    assert_eq!((set.budgets, set.source.as_str()), (capped, "a.toml"));
    assert!(l.set_budgets(&Budgets::default(), "b.toml").unwrap());
    assert_eq!(l.budgets().unwrap(), Budgets::default());

    let conn = raw(dir.path());
    let count: i64 = conn
        .query_row("SELECT count(*) FROM budgets", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 2);
    let msg = conn
        .execute("UPDATE budgets SET source = 'x'", [])
        .unwrap_err()
        .to_string();
    assert!(msg.contains("append-only"), "{msg}");
}

#[test]
fn a_day_is_a_utc_date_and_counts_only_its_own_spend() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let t = task(&l);
    let r = run(&l, t, Origin::Waking, "scout");
    turn(&l, r, 1, tokens(5, 5), None);
    raw(dir.path())
        .execute(
            "INSERT INTO spend (at, run_id, turn, origin, role, model, input, output, cache_read, cache_write)
             VALUES ('2020-01-01T23:59:59.999Z', 1, 2, 'waking', 'scout', 'm', 7, 0, 0, 0)",
            [],
        )
        .unwrap();
    let old = l.spend(SpendOf::Day(Some("2020-01-01"))).unwrap();
    assert_eq!(old.tokens.total(), 7);
    assert_eq!(l.spend(SpendOf::Day(None)).unwrap().tokens.total(), 10);
    assert_eq!(l.spend(SpendOf::Run(r)).unwrap().tokens.total(), 17);
    assert!(matches!(
        l.spend(SpendOf::Day(Some("2020-02-30"))),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(l.day(Some("yesterday")), Err(Error::Invalid(_))));
}
