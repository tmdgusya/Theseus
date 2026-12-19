//! The schema holds its rules against any writer, not only this crate's code: history is
//! append-only, motives are waking executions, exams are sat by gate executions, auditors are
//! independent, plank versions count up. The migration runs beside the ledger's, any number of
//! times.

use rusqlite::Connection;
use serde_json::json;
use theseus_fantasy::Waking;
use theseus_host::ledger::{ExecutionId, Ledger, NewExecution, Origin, PlankSet, Status};
use theseus_improve::{Change, Proposal, Store};

fn execution(ledger: &Ledger, origin: Origin) -> ExecutionId {
    let e = ledger
        .create_execution(&NewExecution {
            run_id: None,
            code: "return 1;".into(),
            origin,
            plank_set: PlankSet::default(),
            role: "crew".into(),
            model: None,
        })
        .unwrap();
    ledger.finish(e, Status::Done, &json!(null)).unwrap();
    e
}

fn refused(conn: &Connection, sql: &str) -> String {
    match conn.execute_batch(sql) {
        Ok(()) => panic!("the schema let through: {sql}"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn the_schema_keeps_history_and_provenance_whatever_writes_it() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.db");
    let store = Store::open(&db).unwrap();
    // Opening again, by this crate or the ledger, migrates nothing twice.
    drop(Store::open(&db).unwrap());
    Ledger::open(&db).unwrap();

    let waking = execution(store.ledger(), Origin::Waking);
    let dream = execution(store.ledger(), Origin::Dream);
    let gate = execution(store.ledger(), Origin::Gate);
    let plank = "procedure/slug".parse().unwrap();
    store.seed(&plank, "function slug() {}").unwrap();
    let id = store
        .propose(&Proposal {
            title: "t".into(),
            change: Change::Rigging {
                plank,
                text: "function slug() { return 1; }".into(),
            },
            expected: "e".into(),
            author: "anthropic/claude".parse().unwrap(),
            motivated_by: vec![Waking::check(store.ledger(), waking).unwrap()],
            practice: Vec::new(),
        })
        .unwrap();
    store.reject_failed(id).unwrap_err();

    let conn = Connection::open(&db).unwrap();
    let i = id.0;
    // Whatever writes it, practice evidence is a dream execution.
    conn.execute(
        &format!("INSERT INTO improvement_practice VALUES ({i}, {})", dream.0),
        [],
    )
    .unwrap();
    for table in [
        "improvements",
        "improvement_motives",
        "improvement_practice",
        "planks",
    ] {
        assert!(refused(&conn, &format!("DELETE FROM {table}")).contains("append-only"));
    }
    assert!(
        refused(
            &conn,
            &format!("UPDATE improvements SET layer = 'keel' WHERE id = {i}")
        )
        .contains("append-only")
    );
    assert!(refused(&conn, "UPDATE planks SET content = 'x'").contains("append-only"));
    // Fantasy.tla MotivatedByReality, and practice is dreamt.
    assert!(
        refused(
            &conn,
            &format!(
                "INSERT INTO improvement_motives VALUES ({i}, {}, 0)",
                dream.0
            )
        )
        .contains("waking")
    );
    assert!(
        refused(
            &conn,
            &format!(
                "INSERT INTO improvement_practice VALUES ({i}, {})",
                waking.0
            )
        )
        .contains("dream")
    );
    // Fantasy.tla FantasyNeverGates: only gate executions sit the exam.
    conn.execute_batch(
        "INSERT INTO exam_runs (exam_set, planks, passed, total) VALUES ('h', '{}', 1, 1)",
    )
    .unwrap();
    for e in [waking, dream] {
        assert!(
            refused(
                &conn,
                &format!("INSERT INTO exam_sittings VALUES (1, 'q', {}, 1)", e.0)
            )
            .contains("gate executions")
        );
    }
    conn.execute_batch(&format!(
        "INSERT INTO exam_sittings VALUES (1, 'q', {}, 1)",
        gate.0
    ))
    .unwrap();
    // The exam gate cites exam runs; the auditor is of another provider.
    assert!(refused(&conn, &format!("INSERT INTO gate_runs (improvement_id, gate, pass, detail) VALUES ({i}, 'exam', 1, '{{}}')")).contains("CHECK"));
    assert!(refused(&conn, &format!(
        "INSERT INTO gate_runs (improvement_id, gate, pass, auditor, detail) VALUES ({i}, 'auditor', 1, 'anthropic/other', '{{}}')"
    )).contains("another provider"));
    // Plank versions count up; a rollback is a new one.
    assert!(refused(&conn, "INSERT INTO planks (name, version, layer, content, content_hash) VALUES ('procedure/slug', 5, 'rigging', 'x', 'h')").contains("count up"));
    // Events are append-only and say what they are.
    assert!(refused(&conn, &format!("INSERT INTO improvement_events (improvement_id, kind, body) VALUES ({i}, 'applied', '{{\"kind\":\"gated\"}}')")).contains("CHECK"));
    conn.execute_batch(&format!(
        "INSERT INTO improvement_events (improvement_id, kind, body) VALUES ({i}, 'gated', '{{\"kind\":\"gated\",\"pass\":false,\"runs\":[],\"candidate\":null}}')"
    ))
    .unwrap();
    assert!(refused(&conn, "DELETE FROM improvement_events").contains("append-only"));
    assert!(
        refused(&conn, "UPDATE improvement_events SET kind = 'applied'").contains("append-only")
    );
    // The mode: only console acts or a petition, each petition once.
    assert!(
        refused(
            &conn,
            "INSERT INTO hull_modes (mode, act, note) VALUES ('auto', 'theseus', 'x')"
        )
        .contains("CHECK")
    );
}
