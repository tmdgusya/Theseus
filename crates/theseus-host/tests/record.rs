//! What a script reads of the records of its own work, against `spec/Folding.tla`:
//! `OwnRecordsOnly`, `OpensTheSame`, and that a record still running is refused.

use std::path::Path;

use serde_json::{Value, json};
use theseus_host::ledger::{
    EntryKind, ExecutionId, Ledger, NewRun, NewTask, Origin, PlankSet, RunId, TaskId, TaskStatus,
};
use theseus_host::{Completion, Engine, Grant, Launch, RunOutcome, host_functions};

struct Ship {
    e: Engine,
    calls: usize,
}

impl Ship {
    fn new(dir: &Path) -> Ship {
        let mut e = Engine::new(Ledger::open(&dir.join("ledger.db")).unwrap());
        e.grant = Grant::only(host_functions());
        Ship { e, calls: 0 }
    }

    fn does(&mut self, run: RunId, code: &str) -> (ExecutionId, Value) {
        self.calls += 1;
        let launch = Launch {
            code: code.into(),
            origin: Origin::Waking,
            role: "crew".into(),
            model: Some("mock".into()),
            run_id: None,
        };
        let call = format!("c{}", self.calls);
        let id = self.e.start_call(launch, run, &call).unwrap();
        match self.e.run(id).unwrap() {
            RunOutcome::Done {
                completion: Completion::Return(v),
                ..
            } => (id, v),
            other => panic!("expected a return, got {other:?}"),
        }
    }
}

/// Reads `id`, or gives the name of what was thrown.
fn read(id: ExecutionId, o: &str) -> String {
    format!("try {{ return await exec.read('{id}', {o}); }} catch (e: any) {{ return e.name; }}")
}

fn task(ship: &Ship, parent: Option<TaskId>) -> TaskId {
    let new = NewTask {
        title: "Work".into(),
        serves: "world.md".into(),
        status: TaskStatus::Active,
        parent,
        created_by: None,
    };
    ship.e.ledger.create_task(&new).unwrap()
}

fn run_on(ship: &Ship, task: TaskId) -> RunId {
    let new = NewRun {
        task,
        origin: Origin::Waking,
        role: "crew".into(),
        model: "mock".into(),
        plank_set: PlankSet::default(),
        world: None,
    };
    ship.e.ledger.create_run(&new).unwrap()
}

#[test]
fn work_reads_what_its_own_scripts_gave_back_in_every_run_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut ship = Ship::new(dir.path());
    let work = task(&ship, None);
    let first = run_on(&ship, work);
    let said = json!({ "role": "assistant", "content": [{ "type": "tool_call", "id": "c1",
        "name": "run", "arguments": { "why": "To see the locks.", "code": "…" } }] });
    ship.e
        .ledger
        .append_session(first, &[(EntryKind::Message, said)])
        .unwrap();
    let code = "console.log('seen'); return { stdout: 'one\\nLOCKED\\nthree' };";
    let (old, _) = ship.does(first, code);

    // the same after the first run was given up and another took the work on
    for run in [first, run_on(&ship, work)] {
        let (_, all) = ship.does(run, &read(old, "{}"));
        let text = "1 return.stdout:\n2 one\n3 LOCKED\n4 three\n5 console: seen\n";
        assert_eq!(all["text"], text);
        assert_eq!(all["ref"], old.to_string());
        assert_eq!(all["why"], "To see the locks.");
        assert_eq!(all["status"], "done");
        assert_eq!((&all["total"], &all["next"]), (&json!(5), &Value::Null));
        let (_, some) = ship.does(run, &read(old, "{ from: 2, lines: 1 }"));
        assert_eq!(
            (&some["text"], &some["next"]),
            (&json!("2 one\n"), &json!(3))
        );
    }
}

#[test]
fn records_of_other_work_and_those_that_have_not_ended_stay_closed() {
    let dir = tempfile::tempdir().unwrap();
    let mut ship = Ship::new(dir.path());
    let whole = task(&ship, None);
    let part = task(&ship, Some(whole));
    let (of_whole, of_part) = (run_on(&ship, whole), run_on(&ship, part));
    let (theirs, _) = ship.does(of_whole, "return 'secret';");
    assert_eq!(ship.does(of_part, &read(theirs, "{}")).1, "NotFound");
    assert_eq!(
        ship.does(of_part, &read(ExecutionId(999), "{}")).1,
        "NotFound"
    );
    // the script that asks is itself the next one
    let next = ExecutionId(ship.does(of_part, "return 1;").0.0 + 1);
    let (id, itself) = ship.does(of_part, &read(next, "{}"));
    assert_eq!((id, itself), (next, json!("NotEnded")));
}
