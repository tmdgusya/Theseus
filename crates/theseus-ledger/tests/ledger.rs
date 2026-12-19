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

fn execution(l: &Ledger, origin: Origin) -> ExecutionId {
    l.create_execution(&NewExecution {
        run_id: None,
        code: "return 1".into(),
        origin,
        plank_set: PlankSet::default(),
        role: "crew".into(),
        model: None,
    })
    .unwrap()
}

fn key(name: &str) -> CallKey {
    CallKey {
        name: name.into(),
        args_hash: "h".into(),
    }
}

fn rejected(conn: &Connection, sql: &str) -> String {
    conn.execute(sql, []).expect_err(sql).to_string()
}

#[test]
fn a_done_journal_entry_cannot_be_updated_or_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let id = execution(&l, Origin::Waking);
    l.commit_intent(id, 1, &key("fs.read"), Grade::Pure)
        .unwrap();
    l.commit_done(id, 1, &json!({ "ok": "first" })).unwrap();

    let conn = raw(dir.path());
    let msg = rejected(
        &conn,
        "UPDATE journal SET result = '{\"ok\":\"second\"}' WHERE seq = 1",
    );
    assert!(msg.contains("a done entry is immutable"), "{msg}");
    assert!(rejected(&conn, "DELETE FROM journal").contains("append-only"));
    assert!(l.commit_done(id, 1, &json!({ "ok": "again" })).is_err());
    assert_eq!(
        l.journal_entry(id, 1).unwrap().unwrap().result,
        Some(json!({ "ok": "first" }))
    );
}

#[test]
fn an_intent_may_only_become_done() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let id = execution(&l, Origin::Waking);
    l.commit_intent(id, 1, &key("sh"), Grade::Once).unwrap();
    let conn = raw(dir.path());
    let msg = rejected(
        &conn,
        "UPDATE journal SET fn = 'fs.read', state = 'done', result = '{}' WHERE seq = 1",
    );
    assert!(msg.contains("an intent may only become done"), "{msg}");
    assert!(rejected(&conn, "UPDATE journal SET state = 'done' WHERE seq = 1").contains("CHECK"));
}

#[test]
fn the_logbook_is_append_only_and_every_entry_is_cited() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let id = execution(&l, Origin::Waking);
    let entry = NewLogEntry {
        execution: id,
        seq: 1,
        watch: "day".into(),
        kind: "note".into(),
        text: "hello".into(),
        cites: vec![Ref::Exec(id)],
        signer: "crew".into(),
        dream: false,
        corrects: None,
    };
    let first = l.append_log(&entry).unwrap();
    // The same call written again is the same entry.
    assert_eq!(
        l.append_log(&NewLogEntry {
            text: "other".into(),
            ..entry.clone()
        })
        .unwrap(),
        first
    );
    assert_eq!(l.log_entry(first).unwrap().unwrap().text, "hello");
    assert!(
        l.append_log(&NewLogEntry {
            seq: 2,
            cites: vec![],
            ..entry.clone()
        })
        .is_err()
    );

    let conn = raw(dir.path());
    assert!(rejected(&conn, "UPDATE logbook SET text = 'rewritten'").contains("never changed"));
    assert!(rejected(&conn, "DELETE FROM logbook").contains("never deleted"));
}

#[test]
fn an_executions_origin_and_code_are_fixed_and_its_end_is_final() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let id = execution(&l, Origin::Dream);
    let conn = raw(dir.path());
    assert!(rejected(&conn, "UPDATE executions SET origin = 'waking'").contains("only status"));
    assert!(rejected(&conn, "UPDATE executions SET code = 'x'").contains("only status"));
    l.finish(id, Status::Done, &json!({})).unwrap();
    assert!(rejected(&conn, "UPDATE executions SET status = 'running'").contains("final"));
    assert_eq!(l.execution(id).unwrap().origin, Origin::Dream);
}

#[test]
fn answering_a_parked_call_completes_it_and_makes_the_execution_resumable() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let id = execution(&l, Origin::Waking);
    let p = l
        .park(id, 1, "go?", Some((&key("petition.ask"), Grade::Park)))
        .unwrap();
    assert_eq!(l.execution(id).unwrap().status, Status::Parked);
    assert!(l.resumable().unwrap().is_empty());

    let answered = l.answer(p, "yes", &json!({ "ok": "yes" })).unwrap();
    assert_eq!(answered.answer.as_deref(), Some("yes"));
    let entry = l.journal_entry(id, 1).unwrap().unwrap();
    assert_eq!(
        (entry.state, entry.result),
        (JournalState::Done, Some(json!({ "ok": "yes" })))
    );
    assert_eq!(l.resumable().unwrap(), vec![id]);
    assert!(l.answer(p, "no", &json!({ "ok": "no" })).is_err());
}

#[test]
fn memo_reads_the_newest_write_and_a_repeated_call_keeps_its_first_write() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let a = execution(&l, Origin::Waking);
    let b = execution(&l, Origin::Waking);
    assert_eq!(l.memo_get("k").unwrap(), None);
    l.memo_set("k", &json!(1), a, 1).unwrap();
    l.memo_set("k", &json!(2), b, 1).unwrap();
    l.memo_set("k", &json!(3), a, 1).unwrap(); // a's call 1 again: ignored
    assert_eq!(l.memo_get("k").unwrap(), Some(json!(2)));
}

#[test]
fn refs_resolve_to_the_origin_of_what_they_point_into() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let dream = execution(&l, Origin::Dream);
    l.commit_intent(dream, 1, &key("fs.read"), Grade::Pure)
        .unwrap();
    for (text, origin) in [
        (format!("exec/{}", dream.0), Some(Origin::Dream)),
        (format!("exec/{}#1", dream.0), Some(Origin::Dream)),
        (format!("exec/{}#2", dream.0), None),
        ("exec/999".to_owned(), None),
        ("petition/1".to_owned(), None),
    ] {
        let r: Ref = text.parse().unwrap();
        assert_eq!(r.to_string(), text);
        assert_eq!(l.origin_of(&r).unwrap(), origin, "{text}");
    }
    assert!("log/1".parse::<Ref>().is_err());
    assert!("exec/x".parse::<Ref>().is_err());
}
