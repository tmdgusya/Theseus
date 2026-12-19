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
        template: None,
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
        ("log/1".to_owned(), None),
    ] {
        let r: Ref = text.parse().unwrap();
        assert_eq!(r.to_string(), text);
        assert_eq!(l.origin_of(&r).unwrap(), origin, "{text}");
    }
    assert!("task/1".parse::<Ref>().is_err());
    assert!("exec/x".parse::<Ref>().is_err());
}

fn crew_entry(execution: ExecutionId, seq: Seq, cites: Vec<Ref>) -> NewLogEntry {
    NewLogEntry {
        execution,
        seq,
        watch: "day".into(),
        kind: "note".into(),
        text: "x".into(),
        template: None,
        cites,
        signer: "crew (fast)".into(),
        dream: false,
        corrects: None,
    }
}

#[test]
fn answering_a_petition_writes_one_captain_entry_citing_it() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let id = execution(&l, Origin::Waking);
    let petition = l
        .park(id, 1, "Proceed?", Some((&key("petition.ask"), Grade::Park)))
        .unwrap();
    assert_eq!(l.open_petitions().unwrap().len(), 1);
    assert!(l.logbook(None).unwrap().is_empty());

    l.answer(petition, "yes", &json!({"ok": "yes"})).unwrap();

    assert!(l.open_petitions().unwrap().is_empty());
    let book = l.logbook(None).unwrap();
    assert_eq!(book.len(), 1, "{book:?}");
    let entry = &book[0];
    assert_eq!(entry.signer, CAPTAIN);
    assert_eq!(entry.cites, vec![Ref::Petition(petition)]);
    assert_eq!(entry.call, None);
    assert!(entry.text.contains("yes"), "{}", entry.text);
    // A log entry is a citable record now, and it is not a dream.
    assert_eq!(
        l.origin_of(&Ref::Log(entry.id)).unwrap(),
        Some(Origin::Waking)
    );
}

#[test]
fn the_captain_signature_cannot_be_forged() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let id = execution(&l, Origin::Waking);
    let unanswered = l
        .park(id, 1, "Proceed?", Some((&key("petition.ask"), Grade::Park)))
        .unwrap();
    // Through the API: a crew entry signed `captain` breaks the schema's signer rule.
    assert!(
        l.append_log(&NewLogEntry {
            signer: CAPTAIN.into(),
            ..crew_entry(id, 2, vec![Ref::Exec(id)])
        })
        .is_err()
    );
    let conn = raw(dir.path());
    // A captain entry with a call behind it, or with no call but a crew signer. (Whichever guard
    // fires first, the row is refused.)
    for sql in [
        format!("INSERT INTO logbook (watch, kind, text, cites, signer, dream, execution_id, seq) VALUES ('day', 'note', 'x', '[\"exec/{}\"]', 'captain', 0, {}, 3)", id.0, id.0),
        "INSERT INTO logbook (watch, kind, text, cites, signer, dream) VALUES ('day', 'note', 'x', '[\"exec/1\"]', 'crew', 0)".to_owned(),
    ] {
        rejected(&conn, &sql);
    }
    // A captain entry citing something other than an answered petition.
    for cites in [
        format!("[\"exec/{}\"]", id.0),
        format!("[\"{unanswered}\"]"),
    ] {
        let sql = format!(
            "INSERT INTO logbook (watch, kind, text, cites, signer, dream) VALUES ('day', 'decision', 'x', '{cites}', 'captain', 0)"
        );
        assert!(
            rejected(&conn, &sql).contains("only answered petitions"),
            "{sql}"
        );
    }
    assert!(l.logbook(None).unwrap().is_empty());
}

#[test]
fn a_run_transcript_is_an_append_only_chain_that_its_end_closes() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let task = l
        .create_task(&NewTask {
            title: "tidy".into(),
            serves: "goals/voyage.md".into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    let run = l
        .create_run(&NewRun {
            task,
            origin: Origin::Waking,
            role: "crew".into(),
            model: "mock".into(),
            plank_set: PlankSet::default(),
            world: None,
        })
        .unwrap();
    l.append_session(run, &[(EntryKind::Message, json!({"n": 1}))])
        .unwrap();
    l.append_session(
        run,
        &[
            (EntryKind::Message, json!({"n": 2})),
            (EntryKind::End, json!({"reason": "stop"})),
        ],
    )
    .unwrap();
    let entries = l.session(run).unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].parent, None);
    assert_eq!(entries[1].parent, Some(entries[0].id));
    assert_eq!(entries[2].parent, Some(entries[1].id));
    let ended = l.run(run).unwrap();
    assert_eq!(ended.status, RunStatus::Ended);
    assert_eq!(ended.stop, Some(json!({"reason": "stop"})));
    assert!(l.open_runs().unwrap().is_empty());
    assert!(
        l.append_session(run, &[(EntryKind::Message, json!({}))])
            .is_err()
    );

    let conn = raw(dir.path());
    assert!(rejected(&conn, "UPDATE session_entries SET body = '{}'").contains("append-only"));
    assert!(rejected(&conn, "DELETE FROM session_entries").contains("append-only"));
    assert!(rejected(&conn, "UPDATE runs SET status = 'running'").contains("final"));
}

#[test]
fn a_tool_call_has_one_execution_and_a_proposed_task_one_row() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let task = l
        .create_task(&NewTask {
            title: "t".into(),
            serves: "world.md".into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    let run = l
        .create_run(&NewRun {
            task,
            origin: Origin::Waking,
            role: "crew".into(),
            model: "mock".into(),
            plank_set: PlankSet::default(),
            world: None,
        })
        .unwrap();
    let new = NewExecution {
        run_id: None,
        code: "return 1".into(),
        origin: Origin::Waking,
        plank_set: PlankSet::default(),
        role: "crew".into(),
        model: None,
    };
    let first = l.create_call_execution(run, "c1", &new).unwrap();
    assert_eq!(l.create_call_execution(run, "c1", &new).unwrap(), first);
    assert_ne!(l.create_call_execution(run, "c2", &new).unwrap(), first);
    assert_eq!(l.run_of(first).unwrap(), Some(run));
    assert_eq!(l.execution(first).unwrap().run_id, Some(run.to_string()));

    let proposed = NewTask {
        title: "sub".into(),
        serves: "world.md".into(),
        status: TaskStatus::Proposed,
        parent: Some(task),
        created_by: Some((first, 1)),
    };
    let sub = l.create_task(&proposed).unwrap();
    assert_eq!(
        l.create_task(&NewTask {
            title: "again".into(),
            ..proposed
        })
        .unwrap(),
        sub
    );
    assert_eq!(l.task(sub).unwrap().title, "sub");
    let conn = raw(dir.path());
    assert!(rejected(&conn, "UPDATE tasks SET serves = 'x.md'").contains("only status"));
}

#[test]
fn placeholders_read_fields_of_the_record_a_ref_names() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let id = execution(&l, Origin::Waking);
    l.commit_intent(id, 1, &key("fs.read"), Grade::Pure)
        .unwrap();
    l.commit_done(id, 1, &json!({"ok": "text"})).unwrap();
    l.finish(
        id,
        Status::Done,
        &json!({"status": "done", "completion": {"report": {"status": "partial"}}}),
    )
    .unwrap();
    let exec = l.record(&Ref::Exec(id)).unwrap().unwrap();
    assert_eq!(exec["status"], "done");
    assert_eq!(exec["calls"], 1);
    assert_eq!(exec["report"]["status"], "partial");
    let call = l.record(&Ref::Call(id, 1)).unwrap().unwrap();
    assert_eq!(call["fn"], "fs.read");
    assert_eq!(l.record(&Ref::Call(id, 2)).unwrap(), None);
}

/// A ledger written by the version-1 schema opens at version 2 with its logbook intact.
#[test]
fn a_version_one_ledger_migrates_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(include_str!("../src/schema.sql"))
            .unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute_batch(
            "INSERT INTO executions (code, code_hash, status, origin, plank_set, role) VALUES ('1', 'h', 'running', 'waking', '{}', 'crew');
             INSERT INTO logbook (watch, kind, text, cites, signer, dream, execution_id, seq) VALUES ('day', 'note', 'old', '[\"exec/1\"]', 'crew', 0, 1, 1);",
        )
        .unwrap();
    }
    let l = Ledger::open(&path).unwrap();
    let book = l.logbook(None).unwrap();
    assert_eq!(book.len(), 1);
    assert_eq!(book[0].text, "old");
    assert_eq!(book[0].call, Some((ExecutionId(1), 1)));
    let conn = raw(dir.path());
    assert!(rejected(&conn, "DELETE FROM logbook").contains("never deleted"));
}
