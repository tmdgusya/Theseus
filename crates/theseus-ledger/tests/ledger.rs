use std::path::Path;

use rusqlite::Connection;
use serde_json::json;
use theseus_lang::{Lang, Phrase};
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
        .park(id, 1, "go?", Some((&key("petition.ask"), Grade::Park)), &[])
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
        .park(
            id,
            1,
            "Proceed?",
            Some((&key("petition.ask"), Grade::Park)),
            &[],
        )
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
fn a_dreams_question_is_a_dream_and_the_answer_to_it_is_the_captains() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let dream = execution(&l, Origin::Dream);
    let petition = l
        .park(
            dream,
            1,
            "Change course?",
            Some((&key("petition.ask"), Grade::Park)),
            &[],
        )
        .unwrap();
    let cited = Ref::Petition(petition);
    assert_eq!(l.origin_of(&cited).unwrap(), Some(Origin::Dream));

    l.answer(petition, "yes", &json!({"ok": "yes"})).unwrap();

    assert_eq!(l.origin_of(&cited).unwrap(), Some(Origin::Waking));
    let book = l.logbook(None).unwrap();
    assert_eq!(book.len(), 1, "{book:?}");
    assert_eq!((book[0].signer.as_str(), book[0].dream), (CAPTAIN, false));
}

#[test]
fn the_captain_signature_cannot_be_forged() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let id = execution(&l, Origin::Waking);
    let unanswered = l
        .park(
            id,
            1,
            "Proceed?",
            Some((&key("petition.ask"), Grade::Park)),
            &[],
        )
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
            rejected(&conn, &sql).contains("only what the sovereign decided"),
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

#[test]
fn a_petition_keeps_the_answers_it_offers_and_takes_another() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let id = execution(&l, Origin::Waking);
    let offered = ["8".to_owned(), "9".to_owned()];
    let asked = l
        .park(
            id,
            1,
            "8 or 9?",
            Some((&key("petition.ask"), Grade::Park)),
            &offered,
        )
        .unwrap();
    assert_eq!(l.open_petitions().unwrap()[0].options, offered);
    let conn = raw(dir.path());
    let change = "UPDATE petitions SET options = '[\"1\",\"2\"]'";
    assert!(rejected(&conn, change).contains("answered, once"));
    let lone = "INSERT INTO petitions (execution_id, seq, question, options) VALUES (1, 9, '?', '[\"1\"]')";
    rejected(&conn, lone);
    let answered = l.answer(asked, "10", &json!({"ok": "10"})).unwrap();
    assert_eq!(answered.answer.as_deref(), Some("10"));
    assert_eq!(answered.options, offered);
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

/// The schemas before `version`, and what `rows` adds to them.
fn old_ledger(path: &Path, version: i64, rows: &str) {
    let schemas = [
        include_str!("../src/schema.sql"),
        include_str!("../src/schema_v2.sql"),
        include_str!("../src/schema_v3.sql"),
        include_str!("../src/schema_v4.sql"),
        include_str!("../src/schema_v5.sql"),
        include_str!("../src/schema_v6.sql"),
        include_str!("../src/schema_v7.sql"),
        include_str!("../src/schema_v8.sql"),
        include_str!("../src/schema_v9.sql"),
        include_str!("../src/schema_v10.sql"),
        include_str!("../src/schema_v11.sql"),
        include_str!("../src/schema_v12.sql"),
        include_str!("../src/schema_v13.sql"),
        include_str!("../src/schema_v14.sql"),
        include_str!("../src/schema_v15.sql"),
        include_str!("../src/schema_v16.sql"),
        include_str!("../src/schema_v17.sql"),
        include_str!("../src/schema_v18.sql"),
    ];
    let conn = Connection::open(path).unwrap();
    for sql in &schemas[..version as usize] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", version).unwrap();
    conn.execute_batch(rows).unwrap();
}

/// A conversation with an answered message, an offer started and worked on, and one that ended.
const TALKED: &str = r#"
    INSERT INTO tasks (id, title, serves, status) VALUES (1, 'Conversation', 'world.md', 'active');
    INSERT INTO conversations (task_id) VALUES (1);
    INSERT INTO talk (conversation, kind, text) VALUES (1, 'said', 'sort the hold');
    INSERT INTO tasks (id, title, serves, status, parent) VALUES
      (2, 'Sort', 'world.md', 'proposed', 1), (3, 'Count', 'world.md', 'proposed', 1);
    INSERT INTO talk (conversation, kind, offer) VALUES (1, 'started', 2), (1, 'started', 3);
    UPDATE tasks SET status = 'active' WHERE id IN (2, 3);
    INSERT INTO runs (id, task_id, origin, role, model, plank_set, status) VALUES
      (1, 2, 'waking', 'crew', 'deep', '{}', 'running'), (2, 3, 'waking', 'crew', 'deep', '{}', 'running');
"#;

/// How the released version left a run it stopped: a question nobody answered, in a script that is
/// over.
const STOPPED: &str = r#"
    INSERT INTO stops (task_id, at) VALUES (2, 'then');
    INSERT INTO executions (id, code, code_hash, status, origin, plank_set, role)
      VALUES (1, '1', 'h', 'running', 'waking', '{}', 'crew');
    INSERT INTO petitions (execution_id, seq, question) VALUES (1, 1, 'Which way?');
    UPDATE executions SET status = 'failed', outcome = '{}' WHERE id = 1;
"#;

/// The released version 6 has the stops; everything after it fits on top of them, and on top of a
/// ledger that has none.
#[test]
fn released_ledgers_migrate_with_their_work_and_their_stops() {
    let stopped = format!("{TALKED}{STOPPED}");
    for (version, rows) in [(5, TALKED), (6, stopped.as_str())] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ledger.db");
        old_ledger(&path, version, rows);
        let talk = |conn: &Connection| -> Vec<(String, String)> {
            let mut all = conn
                .prepare("SELECT kind, coalesce(text, '') FROM talk ORDER BY id")
                .unwrap();
            all.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .map(|row| row.unwrap())
                .collect()
        };
        let before = talk(&raw(dir.path()));
        assert_eq!(before.len(), 3, "{before:?}");

        let l = Ledger::open(&path).unwrap();
        assert_eq!(talk(&raw(dir.path())), before);
        assert_eq!(l.runs_of(TaskId(2)).unwrap().len(), 1);
        let (sort, count) = (TaskId(2), TaskId(3));
        let had = (version == 6).then(|| "then".to_owned());
        assert_eq!(l.stopped_at(sort).unwrap(), had);
        assert!(l.open_petitions().unwrap().is_empty());
        assert_eq!(l.stop_task(sort).unwrap(), version == 5);
        assert!(!l.is_stopped(count).unwrap());
        assert!(l.create_run(&new_run(sort, "deep")).is_err());
        assert!(rejected(&raw(dir.path()), "DELETE FROM stops").contains("final"));

        // The conversation hears that it was stopped, and what was stopped can be tried anew.
        l.set_task_status(sort, TaskStatus::Failed).unwrap();
        l.set_task_status(count, TaskStatus::Done).unwrap();
        let after = talk(&raw(dir.path()));
        assert_eq!(
            after[before.len()..],
            [
                ("ended".to_owned(), "stopped".to_owned()),
                ("ended".into(), "done".into())
            ]
        );
        let again = l.try_again(sort, false).unwrap();
        l.create_run(&new_run(again, "deep")).unwrap();

        let dreams = l
            .create_task(&new_task("Dream", TaskStatus::Active, None))
            .unwrap();
        l.create_run(&NewRun {
            origin: Origin::Dream,
            ..new_run(dreams, "deep")
        })
        .unwrap();
        assert!(l.stop_task(dreams).is_err(), "dreams are not stopped so");
    }
}

/// The table of picks is made anew for a later version, while the dispatches that name them stay.
#[test]
fn picks_and_what_was_sent_under_them_survive_the_migration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    let picked = r#"
        INSERT INTO tasks (id, title, serves, status, parent) VALUES
          (4, 'Ask ten', 'world.md', 'proposed', 2), (5, 'Ask more', 'world.md', 'proposed', 2);
        INSERT INTO part_picks (work, part) VALUES (2, 4), (2, 5);
        INSERT INTO dispatches (task_id, autonomy, role, rule, decision, reason, pick)
          VALUES (4, 'L1', 'crew', 'default', 'dispatched', 'picked', 1);
    "#;
    old_ledger(&path, 18, &format!("{TALKED}{picked}"));
    let l = Ledger::open(&path).unwrap();
    let sent = l.dispatches(TaskId(4)).unwrap().pop().unwrap();
    assert_eq!((sent.pick, sent.word), (Some(PickId(1)), None));
    assert!(
        !l.word_holds(&sent).unwrap(),
        "nobody can say that a word sent it"
    );
    assert_eq!(l.part_pick(PickId(1)).unwrap().work, TaskId(2));
    let holds = l.pick_for(TaskId(5), Autonomy::L0).unwrap().unwrap();
    assert_eq!(holds.id, PickId(2));
    let conn = raw(dir.path());
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    let broken = conn.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
        r.get::<_, i64>(0)
    });
    assert_eq!(broken.unwrap(), 0);
    assert!(
        rejected(
            &conn,
            "INSERT INTO part_picks (work, part, after_stop) VALUES (2, 99, 0)"
        )
        .contains("part_picks")
    );
}

fn new_task(title: &str, status: TaskStatus, parent: Option<TaskId>) -> NewTask {
    NewTask {
        title: title.into(),
        serves: "goals/voyage.md".into(),
        status,
        parent,
        created_by: None,
    }
}

fn new_run(task: TaskId, model: &str) -> NewRun {
    NewRun {
        task,
        origin: Origin::Waking,
        role: "scout".into(),
        model: model.into(),
        plank_set: PlankSet::default(),
        world: None,
    }
}

#[test]
fn a_task_keeps_its_orders_and_waits_only_for_older_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let parent = l
        .create_task(&new_task("plan", TaskStatus::Active, None))
        .unwrap();
    let first = l
        .create_task(&new_task("sort", TaskStatus::Proposed, Some(parent)))
        .unwrap();
    let second = l
        .create_task_with(
            &new_task("check", TaskStatus::Proposed, Some(parent)),
            &Orders {
                role: Some("auditor".into()),
                after: vec![first],
                ..Orders::default()
            },
        )
        .unwrap();
    let t = l.task(second).unwrap();
    assert_eq!(
        (t.role.as_deref(), t.after.as_slice()),
        (Some("auditor"), &[first][..])
    );
    assert_eq!(l.task(first).unwrap().role, None);
    let children: Vec<TaskId> = l.children(parent).unwrap().iter().map(|t| t.id).collect();
    assert_eq!(children, [first, second]);
    let proposed: Vec<TaskId> = l
        .tasks(TaskStatus::Proposed)
        .unwrap()
        .iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(proposed, [first, second]);

    let missing = l.create_task_with(
        &new_task("x", TaskStatus::Proposed, None),
        &Orders {
            role: None,
            after: vec![TaskId(99)],
            ..Orders::default()
        },
    );
    assert!(
        missing.is_err(),
        "a Task cannot wait for one that does not exist"
    );
    assert!(
        l.tasks(TaskStatus::Proposed)
            .unwrap()
            .iter()
            .all(|t| t.title != "x"),
        "the refused Task left no row"
    );
    let conn = raw(dir.path());
    let cycle = format!(
        "INSERT INTO task_deps (task_id, after) VALUES ({}, {})",
        first.0, second.0
    );
    assert!(rejected(&conn, &cycle).contains("CHECK"));
    assert!(rejected(&conn, "DELETE FROM task_deps").contains("append-only"));
    assert!(rejected(&conn, "UPDATE tasks SET role = 'scout'").contains("only status"));
}

#[test]
fn a_retry_continues_the_retried_transcript_on_a_new_branch() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let task = l
        .create_task(&new_task("survey", TaskStatus::Active, None))
        .unwrap();
    let chain = vec!["deep".to_owned(), "fast".to_owned()];
    let first = l
        .create_run_with(
            &new_run(task, "deep"),
            &Attempt {
                chain: chain.clone(),
                retry_of: None,
                goes_on: None,
            },
        )
        .unwrap();
    let retry = |of| {
        l.create_run_with(
            &new_run(task, "fast"),
            &Attempt {
                chain: chain.clone(),
                retry_of: Some(of),
                goes_on: None,
            },
        )
    };
    assert!(retry(first).is_err(), "a running run is not retried");
    l.append_session(
        first,
        &[
            (EntryKind::Message, json!({"n": "user"})),
            (EntryKind::Message, json!({"n": "result"})),
            (EntryKind::End, json!({"reason": "error"})),
        ],
    )
    .unwrap();
    let trunk = l.session(first).unwrap();
    let second = retry(first).unwrap();
    let r = l.run(second).unwrap();
    assert_eq!(
        (r.retry_of, r.branch_from, r.chain.clone()),
        (Some(first), Some(trunk[1].id), chain)
    );
    assert_eq!(
        l.session(second).unwrap(),
        trunk[..2],
        "before its first entry, the retry's transcript is the trunk without its end"
    );
    l.append_session(second, &[(EntryKind::Message, json!({"n": "answer"}))])
        .unwrap();
    let branch = l.session(second).unwrap();
    assert_eq!(branch.len(), 3);
    assert_eq!(branch[2].parent, Some(trunk[1].id));
    assert_eq!(branch[2].run, second);
    assert_eq!(branch[0].run, first);
    assert_eq!(l.session(first).unwrap(), trunk, "the trunk is unchanged");
    let attempts: Vec<RunId> = l.runs_of(task).unwrap().iter().map(|r| r.id).collect();
    assert_eq!(l.last_run_of(task).unwrap(), l.runs_of(task).unwrap().pop());
    assert_eq!(l.last_run_of(TaskId(99)).unwrap(), None);
    assert_eq!(attempts, [first, second]);

    let conn = raw(dir.path());
    let unlink = format!("UPDATE runs SET retry_of = NULL WHERE id = {}", second.0);
    assert!(rejected(&conn, &unlink).contains("only status"));
    let stray = format!(
        "INSERT INTO session_entries (run_id, parent, kind, body) VALUES ({}, NULL, 'message', '{{}}')",
        second.0
    );
    assert!(rejected(&conn, &stray).contains("follows the last entry"));
}

#[test]
fn a_dispatch_decision_moves_its_task_and_stays_written() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let sent = l
        .create_task(&new_task("sent", TaskStatus::Proposed, None))
        .unwrap();
    let held = l
        .create_task(&new_task("held", TaskStatus::Proposed, None))
        .unwrap();
    let gate = execution(&l, Origin::Waking);
    let decide = |task, decision, gate| NewDispatch {
        task,
        autonomy: Autonomy::L0,
        role: "scout".into(),
        rule: "task".into(),
        decision,
        reason: "because".into(),
        gate,
        standing: None,
        pick: None,
        word: None,
    };
    l.record_dispatch(&decide(sent, DispatchDecision::Asked, Some(gate)))
        .unwrap();
    assert_eq!(l.task(sent).unwrap().status, TaskStatus::Proposed);
    l.record_dispatch(&decide(sent, DispatchDecision::Dispatched, Some(gate)))
        .unwrap();
    assert_eq!(l.task(sent).unwrap().status, TaskStatus::Active);
    l.record_dispatch(&decide(held, DispatchDecision::Held, None))
        .unwrap();
    assert_eq!(l.task(held).unwrap().status, TaskStatus::Blocked);
    assert!(
        l.record_dispatch(&decide(held, DispatchDecision::Asked, None))
            .is_err(),
        "asking needs a gate"
    );
    let decisions: Vec<DispatchDecision> = l
        .dispatches(sent)
        .unwrap()
        .iter()
        .map(|d| d.decision)
        .collect();
    assert_eq!(
        decisions,
        [DispatchDecision::Asked, DispatchDecision::Dispatched]
    );
    assert_eq!(l.dispatch_by_gate(gate).unwrap().unwrap().task, sent);
    let conn = raw(dir.path());
    assert!(rejected(&conn, "UPDATE dispatches SET reason = 'x'").contains("append-only"));
    assert!(rejected(&conn, "DELETE FROM dispatches").contains("append-only"));
}

/// Crew runs write one ledger from several threads, each with its own connection.
#[test]
fn concurrent_writers_each_get_their_turn() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let task = l
        .create_task(&new_task("swarm", TaskStatus::Active, None))
        .unwrap();
    let runs: Vec<RunId> = (0..4)
        .map(|_| l.create_run(&new_run(task, "mock")).unwrap())
        .collect();
    std::thread::scope(|s| {
        for &run in &runs {
            let path = dir.path().join("ledger.db");
            s.spawn(move || {
                let l = Ledger::open(&path).unwrap();
                for n in 0..40 {
                    l.append_session(run, &[(EntryKind::Message, json!({ "n": n }))])
                        .unwrap();
                    let new = NewExecution {
                        run_id: None,
                        code: format!("return {n}"),
                        origin: Origin::Waking,
                        plank_set: PlankSet::default(),
                        role: "scout".into(),
                        model: None,
                    };
                    l.create_call_execution(run, &format!("c{n}"), &new)
                        .unwrap();
                }
            });
        }
    });
    for run in runs {
        assert_eq!(l.session(run).unwrap().len(), 40);
    }
}

#[test]
fn only_work_under_way_is_stopped_and_no_run_follows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    assert!(Ledger::open_existing(&path).unwrap().is_none());
    assert!(!path.exists(), "reading creates nothing");
    let l = Ledger::open(&path).unwrap();
    let task = |status| {
        l.create_task(&NewTask {
            title: "sort".into(),
            serves: "world.md".into(),
            status,
            parent: None,
            created_by: None,
        })
        .unwrap()
    };
    let run = |task| NewRun {
        task,
        origin: Origin::Waking,
        role: "crew".into(),
        model: "deep".into(),
        plank_set: PlankSet::default(),
        world: None,
    };
    let active = task(TaskStatus::Active);
    l.create_run(&run(active)).unwrap();
    assert!(!l.is_stopped(active).unwrap());
    assert!(l.stop_task(active).unwrap());
    assert!(!l.stop_task(active).unwrap(), "once is enough");
    let refused = l.create_run(&run(active)).unwrap_err().to_string();
    assert!(
        refused.contains("the sovereign stopped this Task"),
        "{refused}"
    );
    let talk = l.open_conversation("Talk", "world.md").unwrap();
    let dreams = task(TaskStatus::Active);
    l.create_run(&NewRun {
        origin: Origin::Dream,
        ..run(dreams)
    })
    .unwrap();
    for t in [
        task(TaskStatus::Proposed),
        task(TaskStatus::Done),
        talk,
        dreams,
        TaskId(99),
    ] {
        assert!(l.stop_task(t).is_err(), "{t}");
    }

    let reading = Ledger::open_existing(&path).unwrap().unwrap();
    assert!(reading.is_stopped(active).unwrap());
    assert!(reading.create_run(&run(talk)).is_err(), "it only reads");
    let conn = rusqlite::Connection::open(&path).unwrap();
    assert!(conn.execute_batch("DELETE FROM stops").is_err());
    assert!(conn.execute_batch("UPDATE stops SET at = 'x'").is_err());
}

/// Dispatch.tla NoSailAfterStop, where the dispatcher looked before the stop was written.
#[test]
fn no_part_of_stopped_work_is_sent_out() {
    let dir = tempfile::tempdir().unwrap();
    let l = Ledger::open(&dir.path().join("ledger.db")).unwrap();
    let task = |parent, status| {
        l.create_task(&NewTask {
            title: "sort".into(),
            serves: "world.md".into(),
            status,
            parent,
            created_by: None,
        })
        .unwrap()
    };
    let whole = task(None, TaskStatus::Active);
    let part = task(Some(whole), TaskStatus::Done);
    let deep = task(Some(part), TaskStatus::Proposed);
    let other = task(None, TaskStatus::Proposed);
    l.stop_task(whole).unwrap();
    let decide = |task, decision| NewDispatch {
        task,
        autonomy: Autonomy::L2,
        role: "crew".into(),
        rule: "task".into(),
        decision,
        reason: "because".into(),
        gate: None,
        standing: None,
        pick: None,
        word: None,
    };
    let refused = l
        .record_dispatch(&decide(deep, DispatchDecision::Dispatched))
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("stopped what this Task is part of"),
        "{refused}"
    );
    assert_eq!(l.task(deep).unwrap().status, TaskStatus::Proposed);
    l.record_dispatch(&decide(deep, DispatchDecision::Declined))
        .unwrap();
    l.record_dispatch(&decide(other, DispatchDecision::Dispatched))
        .unwrap();
}

/// Two processes that start at the same moment in a new folder both create its ledger.
#[test]
fn a_new_ledger_can_be_opened_by_many_at_once() {
    for _ in 0..40 {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.db");
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    start.wait();
                    Ledger::open(&db).unwrap();
                });
            }
        });
    }
}

#[test]
fn what_a_call_changed_is_told_before_it_and_never_after() {
    let dir = tempfile::tempdir().unwrap();
    let l = Ledger::open(&dir.path().join("ledger.db")).unwrap();
    let id = execution(&l, Origin::Waking);
    let key = key("fs.write");
    let put = |becomes: &'static str| NewChange {
        path: "a.md",
        new: false,
        was: Some(b"before"),
        becomes,
        left_out: None,
    };
    assert!(l.record_change(id, 1, &put("x")).is_err(), "no such call");
    l.commit_intent(id, 1, &key, Grade::Safe).unwrap();
    l.record_change(id, 1, &put("x")).unwrap();
    // nothing was written yet, so a second look at the file counts
    l.record_change(id, 1, &put("y")).unwrap();
    l.commit_done(id, 1, &json!({ "ok": null })).unwrap();
    assert!(l.record_change(id, 1, &put("z")).is_err());
    let conn = raw(dir.path());
    for sql in [
        "UPDATE file_changes SET path = 'b.md'",
        "DELETE FROM file_changes",
        "UPDATE texts SET text = ''",
        "DELETE FROM texts",
    ] {
        rejected(&conn, sql);
    }
    assert_eq!(
        l.last_put("a.md").unwrap(),
        Some(theseus_ledger::content_hash(b"y"))
    );
}

#[test]
fn how_a_command_stood_to_the_shield_is_told_by_its_last_time_and_stays_on_record() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let id = execution(&l, Origin::Waking);
    let told_in = |lang| l.shields_of(SpendOf::Execution(id)).unwrap().told(lang);
    let told = || told_in(Lang::En);
    for seq in 1..=3 {
        l.commit_intent(id, seq, &key("sh"), Grade::Once).unwrap();
    }
    assert_eq!(told(), None, "it was off all the time");

    l.record_shield(id, 1, None).unwrap();
    assert_eq!(told().unwrap(), "up for 1 of 3 commands, off for 2");
    // the second began without it, and once more after a crash
    let why = Phrase::of(|l| l.shield.inside);
    l.record_shield(id, 2, Some(&why)).unwrap();
    l.record_shield(id, 3, None).unwrap();
    for lang in Lang::ALL {
        let t = &lang.shield;
        let told = t.told_without(&t.told_some(2, 3), 1, &t.inside);
        assert_eq!(told_in(lang).unwrap(), told);
    }
    l.record_shield(id, 2, None).unwrap();
    assert_eq!(told().unwrap(), "up for all 3 commands");

    assert_eq!(l.last_shield_turn().unwrap(), None);
    l.record_shield_turn(true, "/shield on").unwrap();
    l.record_shield_turn(false, "/shield off").unwrap();
    let last = l.last_shield_turn().unwrap().unwrap();
    assert_eq!((last.on, &*last.how), (false, "/shield off"));

    let conn = raw(dir.path());
    for table in ["command_shields", "shield_turns"] {
        let change = rejected(&conn, &format!("UPDATE {table} SET up = 1 - up"));
        assert!(change.contains("append-only"), "{change}");
        let gone = rejected(&conn, &format!("DELETE FROM {table}"));
        assert!(gone.contains("append-only"), "{gone}");
    }
}
