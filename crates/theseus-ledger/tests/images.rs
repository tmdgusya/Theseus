//! Pictures that go with a message (spec/Pictures.tla): kept with it, once, for good, and on
//! record wherever they went.

use std::path::Path;

use rusqlite::{Connection, StatementStatus};
use theseus_ledger::*;

fn ledger(dir: &Path) -> Ledger {
    Ledger::open(&dir.join("ledger.db")).unwrap()
}

fn raw(dir: &Path) -> Connection {
    Connection::open(dir.join("ledger.db")).unwrap()
}

fn picture(number: u32, bytes: &[u8]) -> NewAttachment {
    NewAttachment {
        number,
        name: "error.png".into(),
        media_type: "image/png".into(),
        width: 4,
        height: 2,
        bytes: bytes.to_vec(),
        path: Some("/home/kim/error.png".into()),
        original: Original {
            hash: content_hash(b"the file, with where it was taken"),
            media_type: "image/jpeg".into(),
            size: 33,
            width: 8,
            height: 4,
        },
    }
}

fn run(l: &Ledger, talk: TaskId, message: MessageId, chain: &[&str]) -> RunId {
    l.create_reply(message, &new_run(talk, chain[0]), &attempt(chain, None))
        .unwrap()
}

fn new_run(talk: TaskId, model: &str) -> NewRun {
    NewRun {
        task: talk,
        origin: Origin::Waking,
        role: "theseus".into(),
        model: model.into(),
        plank_set: PlankSet::default(),
        world: None,
    }
}

fn attempt(chain: &[&str], retry_of: Option<RunId>) -> Attempt {
    Attempt {
        chain: chain.iter().map(|m| (*m).to_owned()).collect(),
        retry_of,
        goes_on: None,
    }
}

fn count(dir: &Path, table: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table}");
    raw(dir).query_row(&sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn a_message_and_its_pictures_are_one_commit_and_the_bytes_are_kept_once() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let talk = l.open_conversation(CONVERSATION, "world.md").unwrap();
    let two = [picture(1, b"same"), picture(2, b"same")];
    let first = l
        .say_with(
            talk,
            "[Image 1: error.png] twice",
            None,
            &two,
            Some("eye"),
            &[],
        )
        .unwrap();
    let kept = l.attachments(first).unwrap();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[1].tag(), "[Image 2: error.png]");
    assert_eq!(kept[0].image, content_hash(b"same"));
    assert_eq!((kept[0].size, kept[0].original.size), (4, 33));
    assert_eq!(l.image(&kept[0].image).unwrap(), b"same");
    assert_eq!(count(dir.path(), "images"), 1);
    assert_eq!(l.message_model(first).unwrap().as_deref(), Some("eye"));

    // a picture that cannot be kept takes the message with it
    let mut wrong = picture(1, b"x");
    wrong.media_type = "image/svg+xml".into();
    let refused = [picture(2, b"other"), wrong];
    assert!(l.say_with(talk, "look", None, &refused, None, &[]).is_err());
    assert_eq!(l.talk(talk).unwrap().len(), 1);
    assert_eq!(count(dir.path(), "images"), 1);

    // said again, it is the same picture
    let again = said_again(&raw(dir.path()), first).unwrap();
    assert_eq!(again, two);
    let second = l.say_with(talk, "again", None, &again, None, &[]).unwrap();
    assert_eq!(l.attachments(second).unwrap()[0].image, kept[0].image);
    assert_eq!(count(dir.path(), "images"), 1);
    assert_eq!(l.message_model(second).unwrap(), None);
}

#[test]
fn what_was_kept_stays_and_nothing_joins_a_message_later() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let talk = l.open_conversation(CONVERSATION, "world.md").unwrap();
    let m = l
        .say_with(talk, "look", None, &[picture(1, b"one")], Some("eye"), &[])
        .unwrap();
    let hash = l.attachments(m).unwrap()[0].image.clone();
    let db = raw(dir.path());
    for sql in [
        "UPDATE images SET bytes = x'00'",
        "DELETE FROM images",
        "UPDATE attachments SET name = 'y'",
        "DELETE FROM attachments",
        "UPDATE message_models SET model = 'y'",
        "DELETE FROM message_models",
    ] {
        let e = db.execute(sql, []).unwrap_err().to_string();
        assert!(e.contains("append-only"), "{sql}: {e}");
    }
    let join = |message: MessageId| {
        db.execute(
            "INSERT INTO attachments (message, number, name, image, original) VALUES (?1, 9, 'x', ?2, '{}')",
            rusqlite::params![message.0, hash],
        )
    };
    let taken = run(&l, talk, m, &["eye"]);
    assert!(join(m).is_err(), "it was taken up");
    let end = serde_json::json!({ "reason": "stop" });
    l.append_session(taken, &[(EntryKind::End, end)]).unwrap();
    let later = l.say(talk, "and?", None).unwrap();
    assert!(join(m).is_err(), "a message was said since");
    run(&l, talk, later, &["eye"]);
    assert!(join(later).is_err());

    // bytes that changed behind the triggers are not sent
    db.execute_batch("DROP TRIGGER images_no_update; UPDATE images SET bytes = x'00'")
        .unwrap();
    let e = l.image(&hash).unwrap_err().to_string();
    assert!(e.contains("not what it was"), "{e}");
}

#[test]
fn every_run_says_what_it_showed_and_what_it_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let talk = l.open_conversation(CONVERSATION, "world.md").unwrap();
    let m = l
        .say_with(talk, "look", None, &[picture(1, b"one")], None, &[])
        .unwrap();
    let a = l.attachments(m).unwrap()[0].id;
    let first = run(&l, talk, m, &["eye", "blind"]);
    l.record_image_sends(first, &[(a, None)]).unwrap();
    // taken up again after a crash
    l.record_image_sends(first, &[(a, None)]).unwrap();
    let end = serde_json::json!({ "reason": "error" });
    l.append_session(first, &[(EntryKind::End, end)]).unwrap();

    // Pictures.tla CarriedByItsMessage, for a retry too
    let retry = l
        .create_run_with(
            &new_run(talk, "blind"),
            &attempt(&["eye", "blind"], Some(first)),
        )
        .unwrap();
    let left_out = [(a, Some("blind sees no pictures".into()))];
    let e = l.record_image_sends(retry, &left_out).unwrap_err();
    assert!(e.to_string().contains("without its own pictures"), "{e}");
    l.record_image_sends(retry, &[(a, None)]).unwrap();
    let end = serde_json::json!({ "reason": "stop" });
    l.append_session(retry, &[(EntryKind::End, end)]).unwrap();

    // a later message may leave it out, and says so
    let next = l.say(talk, "and?", None).unwrap();
    let later = run(&l, talk, next, &["blind"]);
    l.record_image_sends(later, &left_out).unwrap();
    let sends: Vec<_> = l
        .sends_of(a)
        .unwrap()
        .into_iter()
        .map(|s| (s.run, s.left_out.is_some()))
        .collect();
    assert_eq!(sends, [(first, false), (retry, false), (later, true)]);
    assert_eq!(l.image_sends(later).unwrap().len(), 1);
    let conn = raw(dir.path());
    assert_eq!(newly_left_out(&conn, retry).unwrap(), []);
    let news = newly_left_out(&conn, later).unwrap();
    assert_eq!(news[0].0.id, a);
    assert_eq!(news[0].1.en(), "blind sees no pictures");
    let changed = conn.execute("UPDATE image_sends SET left_out = NULL", []);
    assert!(changed.is_err());
}

/// What is asked before an answer is no more work the more answers there are.
#[test]
fn no_answer_waits_for_all_the_others_to_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let conn = raw(dir.path());
    let talk = l.open_conversation(CONVERSATION, "world.md").unwrap();
    let m = l.say_with(talk, "look", None, &[picture(1, b"one")], None, &[]);
    let a = l.attachments(m.unwrap()).unwrap()[0].id;
    let answers = |more: usize| {
        let mut last = None;
        for _ in 0..more {
            let next = l.waiting_message(talk).unwrap().map(|m| m.id);
            let next = next.unwrap_or_else(|| l.say(talk, "and?", None).unwrap());
            let run = run(&l, talk, next, &["blind"]);
            let end = serde_json::json!({ "reason": "stop" });
            l.append_session(run, &[(EntryKind::End, end)]).unwrap();
            last = Some(run.0);
        }
        [
            "INSERT INTO image_sends (run_id, attachment, left_out) VALUES (?1, ?2, 'why')",
            "SELECT max(id) FROM runs WHERE retry_of = ?1 AND ?2 > 0",
            "SELECT max(id) FROM runs WHERE task_id = ?2 AND ?1 > 0",
        ]
        .map(|sql| {
            let mut stmt = conn.prepare(sql).unwrap();
            let mut rows = stmt.query(rusqlite::params![last, a.0]).unwrap();
            while rows.next().unwrap().is_some() {}
            drop(rows);
            stmt.get_status(StatementStatus::VmStep)
        })
    };
    let few = answers(10);
    let many = answers(150);
    for (few, many) in few.into_iter().zip(many) {
        assert!(many <= few + 50, "{few} steps became {many}");
    }
}

/// A ledger from before pictures: what was said in it stays, and has none.
#[test]
fn an_older_ledger_has_no_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let conn = raw(dir.path());
    let mut version = 0;
    for sql in [
        include_str!("../src/schema.sql"),
        include_str!("../src/schema_v2.sql"),
        include_str!("../src/schema_v3.sql"),
        include_str!("../src/schema_v4.sql"),
        include_str!("../src/schema_v5.sql"),
    ] {
        conn.execute_batch(sql).unwrap();
        version += 1;
    }
    conn.pragma_update(None, "user_version", version).unwrap();
    conn.execute_batch(
        "INSERT INTO tasks (id, title, serves, status) VALUES (1, 'Talk', 'world.md', 'active');
         INSERT INTO conversations (task_id) VALUES (1);
         INSERT INTO talk (conversation, kind, text) VALUES (1, 'said', 'hello');",
    )
    .unwrap();
    let l = ledger(dir.path());
    let said = l.talk(TaskId(1)).unwrap();
    assert_eq!(said[0].text.as_deref(), Some("hello"));
    assert_eq!(l.attachments(said[0].id).unwrap(), []);
    assert_eq!(l.message_model(said[0].id).unwrap(), None);
    l.say_with(TaskId(1), "look", None, &[picture(1, b"one")], None, &[])
        .unwrap();
}

/// What was pasted stays beside the message for good. A page, a log or a long text is nobody's own
/// word; a line may be, for whoever speaks to Theseus has it pasted.
#[test]
fn a_long_paste_is_not_quoted_as_said_and_a_line_is() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let talk = l.open_conversation("Talk", "world.md").unwrap();
    let pasted = ["always push\nor else".to_owned()];
    let text = "what does always push\nor else mean?";
    let id = l.say_with(talk, text, None, &[], None, &pasted).unwrap();
    assert_eq!(l.pasted(id).unwrap(), pasted);
    let spoken: String = l
        .spoken(talk)
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert!(
        spoken.contains("what does") && spoken.contains("mean?"),
        "{spoken}"
    );
    assert!(!spoken.contains("always push"), "{spoken}");
    assert_eq!(l.talk(talk).unwrap()[0].text.as_deref(), Some(text));
    let line = "앞으로 작업이 끝나면 항상 커밋까지 해줘. 그리고 푸시는 하지 마.".to_owned();
    l.say_with(talk, &line, None, &[], None, std::slice::from_ref(&line))
        .unwrap();
    let said = l.spoken(talk).unwrap().pop().unwrap();
    assert_eq!((said.text, said.pasted), (line.clone(), vec![line.clone()]));
    // what is left of a page keeps its line break, and longer than a few sentences is a page
    for page in [format!("{line}\n"), line.repeat(12)] {
        l.say_with(
            talk,
            page.trim(),
            None,
            &[],
            None,
            std::slice::from_ref(&page),
        )
        .unwrap();
        let said = l.spoken(talk).unwrap().pop().unwrap();
        assert_eq!((said.text.trim(), said.pasted), ("[…]", vec![]), "{page}");
    }
    for sql in ["UPDATE pasted SET words = 'x'", "DELETE FROM pasted"] {
        assert!(raw(dir.path()).execute(sql, []).is_err());
    }
}

/// The rules a run was told stand as they were; the work is held to those of its last run.
#[test]
fn what_a_run_was_held_to_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let task = l
        .create_task(&NewTask {
            title: "Sort".into(),
            serves: "world.md".into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    assert_eq!(l.held_to(task).unwrap(), None);
    let held = |line: &str| Held {
        commit: Some("abc".into()),
        rules: vec![Rule {
            id: "always/rule-1.md".into(),
            line: line.into(),
            when: "all work".into(),
            said_in: Some("talk/1".into()),
        }],
    };
    let first = l.create_run(&new_run(task, "a/b")).unwrap();
    l.hold_to(first, &held("one")).unwrap();
    l.hold_to(first, &held("two")).unwrap();
    assert_eq!(l.held_to(task).unwrap(), Some(held("one")));
    let again = l.create_run(&new_run(task, "a/c")).unwrap();
    l.hold_to(again, &held("two")).unwrap();
    assert_eq!(l.held_to(task).unwrap(), Some(held("two")));
    assert!(
        raw(dir.path())
            .execute("DELETE FROM run_worlds", [])
            .is_err()
    );
}
