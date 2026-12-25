//! What the ledger says work changed (`spec/Changes.tla`): the lines its own calls wrote, crash or
//! no crash, and for its commands only which files changed meanwhile.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::json;
use theseus_host::ledger::{
    CallKey, Changes, ExecutionId, Grade, Ledger, LeftOut, NewRun, NewTask, Origin, PlankSet,
    RunId, TaskId, TaskStatus,
};
use theseus_host::{Engine, Launch};

static ONE: Mutex<()> = Mutex::new(());

/// A folder that crews share, being this process's own while the test lasts.
struct Shared {
    dir: tempfile::TempDir,
    _one: MutexGuard<'static, ()>,
}

impl Shared {
    fn new() -> Shared {
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        std::env::set_current_dir(dir.path()).unwrap();
        std::fs::create_dir(dir.path().join(".theseus")).unwrap();
        Shared { dir, _one: one }
    }
    fn db(&self) -> PathBuf {
        self.dir.path().join(".theseus/ledger.db")
    }
    fn ledger(&self) -> Ledger {
        Ledger::open(&self.db()).unwrap()
    }
    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.dir.path().join(name), text).unwrap();
    }
    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(name)).unwrap()
    }
    /// A piece of work, and the run at it.
    fn work(&self, parent: Option<TaskId>) -> (TaskId, RunId) {
        let l = self.ledger();
        let task = l
            .create_task(&NewTask {
                title: "Tidy".into(),
                serves: "world.md".into(),
                status: TaskStatus::Active,
                parent,
                created_by: None,
            })
            .unwrap();
        let run = l
            .create_run(&NewRun {
                task,
                role: "shipwright".into(),
                model: "fast".into(),
                origin: Origin::Waking,
                plank_set: PlankSet::default(),
                world: None,
            })
            .unwrap();
        (task, run)
    }
    fn launch(&self, run: RunId, code: &str) -> (Engine, ExecutionId) {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        let engine = Engine::new(self.ledger());
        let launch = Launch {
            code: code.into(),
            origin: Origin::Waking,
            role: "shipwright".into(),
            model: Some("fast".into()),
            run_id: None,
        };
        let call = format!("c{}", CALLS.fetch_add(1, Relaxed));
        let id = engine.start_call(launch, run, &call).unwrap();
        (engine, id)
    }
    fn script(&self, run: RunId, code: &str) {
        let (mut engine, id) = self.launch(run, code);
        engine.run(id).unwrap();
    }
    fn changes(&self, task: TaskId) -> Changes {
        self.ledger().changes_of(task).unwrap()
    }
}

/// What stood in a file, and what the work made of it.
type Rewritten<'a> = (Option<&'a str>, &'a str);

fn told(c: &Changes) -> Vec<(String, Vec<Rewritten<'_>>)> {
    c.files
        .iter()
        .map(|f| {
            let all = f.rewrites.iter();
            let all = all.map(|r| (r.was.as_deref(), r.became.as_str())).collect();
            (f.path.clone(), all)
        })
        .collect()
}

#[test]
fn two_crews_in_one_folder_are_each_told_only_what_they_wrote() {
    let w = Shared::new();
    w.put("a.md", "one\ntwo\n");
    let ((t1, r1), (t2, r2)) = (w.work(None), w.work(None));
    w.script(r1, "await fs.edit('a.md', [{ old: 'one', new: 'ONE' }]);");
    w.script(
        r2,
        "await fs.write('./b.md', 'b\\n'); await fs.edit('a.md', [{ old: 'two', new: 'TWO' }]);",
    );
    // the person has a hand in it as well
    w.put("a.md", "ONE\nTWO\nmine\n");
    w.script(r1, "await fs.edit('a.md', [{ old: 'ONE', new: '1' }]);");

    let (c1, c2) = (w.changes(t1), w.changes(t2));
    assert_eq!(
        told(&c1),
        [(
            "a.md".into(),
            vec![
                (Some("one\ntwo\n"), "ONE\ntwo\n"),
                (Some("ONE\nTWO\nmine\n"), "1\nTWO\nmine\n")
            ]
        )]
    );
    assert_eq!(
        told(&c2),
        [
            ("a.md".into(), vec![(Some("ONE\ntwo\n"), "ONE\nTWO\n")]),
            ("b.md".into(), vec![(None, "b\n")])
        ]
    );
    assert!(c2.files[1].new && !c2.files[0].new);
    assert!(c1.meanwhile.files.is_empty() && c1.unlooked + c1.unkept == 0);
}

#[test]
fn several_writes_are_one_change_and_none_when_all_is_as_it_was() {
    let w = Shared::new();
    w.put("a.md", "a\n");
    w.put("b.md", "b\n");
    let (task, run) = w.work(None);
    w.script(
        run,
        "await fs.write('a.md', 'x\\n'); await fs.write('a.md', 'y\\n');
         await fs.write('b.md', 'x\\n'); await fs.write('b.md', 'b\\n');
         try { await fs.edit('a.md', [{ old: 'nowhere', new: '' }]); } catch {}
         try { await fs.write('no/such/folder.md', ''); } catch {}",
    );
    let c = w.changes(task);
    assert_eq!(told(&c), [("a.md".into(), vec![(Some("a\n"), "y\n")])]);
}

#[test]
fn the_files_that_changed_while_a_command_ran_are_named_and_not_claimed() {
    let w = Shared::new();
    w.put("old.md", "old\n");
    w.put(".gitignore", "*.log\n");
    std::thread::sleep(std::time::Duration::from_millis(60));
    let ((t1, r1), (t2, r2)) = (w.work(None), w.work(None));
    // another crew writes while the command runs; what it wrote is known to be its own
    w.script(r2, "await fs.write('theirs.md', 'theirs\\n');");
    w.script(
        r1,
        "await fs.write('mine.md', 'mine\\n');
         await sh('mkdir -p s target && echo x > s/made.md && echo x > noise.log && echo x > target/o && cat old.md');",
    );
    let c = w.changes(t1);
    assert_eq!(told(&c), [("mine.md".into(), vec![(None, "mine\n")])]);
    assert_eq!(c.meanwhile.files, ["s/made.md"]);
    assert!(!c.meanwhile.cut && c.unlooked == 0);
    assert!(w.changes(t2).meanwhile.files.is_empty());

    // a command that changes what a call wrote: the file is named, for its text is nobody's
    w.script(r1, "await sh('echo more >> mine.md');");
    assert_eq!(w.changes(t1).meanwhile.files, ["mine.md", "s/made.md"]);
}

#[test]
fn a_file_that_a_command_deleted_is_named_as_gone() {
    let w = Shared::new();
    w.put("old.md", "old\n");
    w.put("stay.md", "stay\n");
    w.put(".gitignore", "*.log\n");
    w.put("noise.log", "x\n");
    std::thread::sleep(std::time::Duration::from_millis(60));
    let (task, run) = w.work(None);
    w.script(
        run,
        "await sh('rm old.md noise.log; echo x > brief.txt; rm brief.txt; echo stay.md >> .gitignore');",
    );
    let c = w.changes(task);
    assert_eq!(c.meanwhile.gone, ["old.md"]);
    // left out by git from now on is not gone
    assert_eq!(c.meanwhile.files, [".gitignore"]);
    assert!(!c.is_empty() && c.unmissed == 0);

    // how the last command left it counts
    w.script(run, "await sh('echo again > old.md');");
    let c = w.changes(task);
    assert!(c.meanwhile.gone.is_empty(), "{c:?}");
    assert_eq!(c.meanwhile.files, [".gitignore", "old.md"]);
    // another crew's work knows nothing of it
    assert!(w.changes(w.work(None).0).is_empty());
}

#[test]
fn a_look_from_before_deletions_were_noticed_does_not_say_there_were_none() {
    let w = Shared::new();
    let (task, run) = w.work(None);
    w.script(run, "await sh('true');");
    assert_eq!(w.changes(task).unmissed, 0);
    let conn = rusqlite::Connection::open(w.db()).unwrap();
    conn.execute_batch("DROP TRIGGER command_looks_stay; UPDATE command_looks SET gone = NULL;")
        .unwrap();
    assert_eq!(w.changes(task).unmissed, 1);
    // a reader of a ledger that has no such column yet
    conn.execute_batch("ALTER TABLE command_looks DROP COLUMN gone")
        .unwrap();
    let c = theseus_host::ledger::changes_of(&conn, task).unwrap();
    assert_eq!(c.unmissed, 1);
}

#[test]
fn a_part_of_the_work_counts_as_the_work() {
    let w = Shared::new();
    let (whole, _) = w.work(None);
    let (part, run) = w.work(Some(whole));
    w.script(run, "await fs.write('a.md', 'a\\n');");
    assert_eq!(w.changes(whole), w.changes(part));
    assert_eq!(w.changes(whole).files.len(), 1);
}

#[test]
fn of_a_file_that_may_hold_secrets_nothing_is_kept_but_its_name() {
    let w = Shared::new();
    w.put(".env", "KEY=hunter1\n");
    let (task, run) = w.work(None);
    let long = "x".repeat(300 * 1024);
    w.script(
        run,
        &format!(
            "await fs.edit('.env', [{{ old: 'hunter1', new: 'hunter2' }}]);
             await fs.write('long.txt', {});
             await fs.write('.env', 'KEY=hunter2\\n');
             await sh('true');",
            json!(long)
        ),
    );
    let c = w.changes(task);
    let files: Vec<_> = c.files.iter().map(|f| (&*f.path, f.left_out)).collect();
    assert_eq!(
        files,
        [
            (".env", Some(LeftOut::Secret)),
            ("long.txt", Some(LeftOut::Big))
        ]
    );
    assert!(c.files.iter().all(|f| f.rewrites.is_empty()));
    // it was the call before that wrote them, not the command
    assert!(c.meanwhile.files.is_empty(), "{:?}", c.meanwhile);
    let texts: i64 = rusqlite::Connection::open(w.db())
        .unwrap()
        .query_row("SELECT count(*) FROM texts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(texts, 0);
    assert_eq!(w.read(".env"), "KEY=hunter2\n");
}

/// The process dies after the call wrote and before the journal has it: the state a crash leaves.
fn die_after(
    w: &Shared,
    run: RunId,
    code: &str,
    call: &str,
    grade: Grade,
    wrote: &str,
) -> ExecutionId {
    let (_, id) = w.launch(run, code);
    let l = w.ledger();
    let key = CallKey {
        name: call.into(),
        args_hash: String::new(),
    };
    l.commit_intent(id, 1, &key, grade).unwrap();
    let was = w.read("a.md");
    l.record_change(
        id,
        1,
        &theseus_host::ledger::NewChange {
            path: "a.md",
            new: false,
            was: Some(was.as_bytes()),
            becomes: wrote,
            left_out: None,
        },
    )
    .unwrap();
    id
}

#[test]
fn a_change_outlives_a_crash_between_the_write_and_its_record() {
    let w = Shared::new();
    w.put("a.md", "before\n");
    let (task, run) = w.work(None);
    let id = die_after(&w, run, "", "fs.write", Grade::Safe, "after\n");
    // not said to be so while nobody knows
    let c = w.changes(task);
    assert!(c.files[0].rewrites[0].unsure && c.files[0].last.is_none());

    // it had been written; the call runs again, and finds its own text there
    w.put("a.md", "after\n");
    let l = w.ledger();
    let again = theseus_host::ledger::NewChange {
        path: "a.md",
        new: false,
        was: Some(b"after\n"),
        becomes: "after\n",
        left_out: None,
    };
    l.record_change(id, 1, &again).unwrap();
    l.commit_done(id, 1, &json!({ "ok": null })).unwrap();
    let c = w.changes(task);
    assert_eq!(
        told(&c),
        [("a.md".into(), vec![(Some("before\n"), "after\n")])]
    );
    assert!(!c.files[0].rewrites[0].unsure);
    // and a finished call is not told anew
    let other = theseus_host::ledger::NewChange {
        was: Some(b"other\n"),
        ..again
    };
    assert!(l.record_change(id, 1, &other).is_err());
}

#[test]
fn what_the_next_call_found_tells_whether_a_cut_off_one_had_written() {
    for (wrote, expected) in [
        (true, vec![(Some("a\n"), "c\n")]),
        (false, vec![(Some("a\n"), "c\n")]),
    ] {
        let w = Shared::new();
        w.put("a.md", "a\n");
        let (task, run) = w.work(None);
        let id = die_after(&w, run, "", "fs.edit", Grade::Once, "b\n");
        let interrupted = json!({ "err": { "name": "Interrupted", "message": "" } });
        w.ledger().commit_done(id, 1, &interrupted).unwrap();
        assert!(w.changes(task).files[0].rewrites[0].unsure);
        if wrote {
            w.put("a.md", "b\n");
        }
        w.script(run, "await fs.write('a.md', 'c\\n');");
        let c = w.changes(task);
        assert_eq!(told(&c), [("a.md".into(), expected)]);
        assert!(c.files[0].rewrites.iter().all(|r| !r.unsure));
    }
}
