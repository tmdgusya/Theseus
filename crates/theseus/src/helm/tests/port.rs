//! Work picked while enough finished work waits for a dream: it waits, and starts by itself.

use chrono::Utc;
use theseus_dream::{DreamConfig, DreamKeeper, Stepped};
use theseus_host::ledger::{NewExecution, NewTask, Orders, PlankSet, Status};

use super::crews::{status, until};
use super::*;

/// A bridge whose keeper sleeps only when the test says so, with a dream already due.
struct Due {
    dir: tempfile::TempDir,
    helm: Helm,
    keeper: DreamKeeper,
    runtime: tokio::runtime::Runtime,
}

impl Due {
    fn new(mode: Mode) -> Due {
        let dir = world(&[
            ("theseus", &plays("voice.json")),
            ("scout", &plays("crew.json")),
            ("crew", &plays("crew.json")),
        ]);
        let d = dir.path();
        turns(
            d,
            "voice.json",
            json!([
                { "text": "On it.", "run": ["return await thread.propose({ title: 'Sort the notes', role: 'scout' });"] },
                { "text": "There it is." },
            ]),
        );
        turns(
            d,
            "crew.json",
            json!([{ "run": ["report({ status: 'done', summary: 'sorted' });"] }]),
        );
        let l = ledger(d);
        for _ in 0..2 {
            let e = l.create_execution(&NewExecution {
                run_id: None,
                code: "return 1;".into(),
                plank_set: PlankSet::default(),
                origin: Origin::Waking,
                role: "crew".into(),
                model: Some("mock".into()),
            });
            let done = json!({ "outcome": "done", "completion": { "return": 1 }, "console": [] });
            l.finish(e.unwrap(), Status::Done, &done).unwrap();
        }
        let mut helm = helm(d, None, mode);
        let config = DreamConfig::from_toml("[dreaming]\nexecutions = 2\n").unwrap();
        let keeper =
            DreamKeeper::open(&d.join("ledger.db"), &d.join("world"), config, Utc::now()).unwrap();
        helm.ctx.setup.harbor = Some(Arc::new(keep::Port::patient(keeper.handle())));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        Due {
            dir,
            helm,
            keeper,
            runtime,
        }
    }

    fn d(&self) -> &Path {
        self.dir.path()
    }

    fn waits(&self, task: i64) {
        let there = || self.helm.ashore().get(&TaskId(task)) == Some(&Ashore::Dream);
        until("it waits for the dream", there);
    }

    fn dreams(&mut self) {
        let stepped = self.runtime.block_on(self.keeper.step(Utc::now())).unwrap();
        assert!(matches!(stepped, Stepped::Woke(_)), "{stepped:?}");
    }
}

/// A Task for the scout that nobody started.
fn task(l: &Ledger) -> TaskId {
    let new = NewTask {
        title: "Sort the notes".into(),
        serves: "world.md".into(),
        status: TaskStatus::Proposed,
        parent: None,
        created_by: None,
    };
    let orders = Orders {
        role: Some("scout".into()),
        after: Vec::new(),
    };
    l.create_task_with(&new, &orders).unwrap()
}

#[test]
fn picked_work_calls_the_dream_waits_for_it_and_starts_by_itself() {
    let mut due = Due::new(Mode::Pilot);
    due.helm.submit("/task Sort the notes").unwrap();
    due.waits(2);
    assert!(ledger(due.d()).runs_of(TaskId(2)).unwrap().is_empty());
    // what is said meanwhile does not call the dream off
    due.keeper.handle().user_arrived();
    assert!(!due.keeper.handle().clock().vars.user);
    assert!(due.helm.news().is_empty(), "nothing went wrong");

    due.dreams();
    quiet(&due.helm);
    assert_eq!(status(due.d(), 2), TaskStatus::Done);
    assert!(due.helm.ashore().is_empty());
    assert!(due.keeper.handle().helm_back(), "the helm was lent");
}

#[test]
fn waiting_work_can_be_stopped_alone_or_with_everything() {
    for line in ["/stop task/2", "/stop all"] {
        let mut due = Due::new(Mode::Pilot);
        due.helm.submit("/task Sort the notes").unwrap();
        due.waits(2);
        due.helm.submit(line).unwrap();
        quiet(&due.helm);
        assert_eq!(status(due.d(), 2), TaskStatus::Blocked, "{line}");
        let l = ledger(due.d());
        assert!(l.stopped(TaskId(2)).unwrap().is_some());
        assert!(l.runs_of(TaskId(2)).unwrap().is_empty());
        assert!(due.helm.ashore().is_empty());
        assert!(!due.keeper.handle().clock().vars.waits, "taken back");
    }
}

#[test]
fn work_does_not_wait_for_a_dream_that_cannot_come() {
    let due = Due::new(Mode::Pilot);
    let mut helm = due.helm;
    helm.submit("/task Sort the notes").unwrap();
    until("it waits", || !helm.ashore().is_empty());
    // the keeper is gone, however it went
    drop(due.keeper);
    quiet(&helm);
    assert_eq!(status(due.dir.path(), 2), TaskStatus::Done);
}

#[test]
fn yolo_starts_nothing_before_the_dream_and_leaving_it_leaves_an_offer() {
    let mut due = Due::new(Mode::Pilot);
    due.helm.submit("/autonomy yolo").unwrap();
    due.helm.submit("what needs work?").unwrap();
    due.waits(2);
    assert_eq!(status(due.d(), 2), TaskStatus::Proposed);
    due.helm.submit("/autonomy ask").unwrap();
    until("it waits no more", || due.helm.ashore().is_empty());
    due.dreams();
    quiet(&due.helm);
    assert_eq!(status(due.d(), 2), TaskStatus::Proposed);

    let mut due = Due::new(Mode::Pilot);
    due.helm.submit("/autonomy yolo").unwrap();
    due.helm.submit("what needs work?").unwrap();
    due.waits(2);
    due.dreams();
    until("it starts", || status(due.d(), 2) == TaskStatus::Done);
}

#[test]
fn what_yolo_started_and_still_waits_is_called_back_when_it_is_left() {
    let mut due = Due::new(Mode::Pilot);
    due.helm.submit("/autonomy yolo").unwrap();
    let order = due.helm.ctx.orders.autonomy.order().unwrap();
    due.helm.submit("what needs work?").unwrap();
    due.waits(2);
    // the port shut between the start and the crew
    let (l, offer) = (ledger(due.d()), TaskId(2));
    l.start_by_order(offer, order).unwrap();
    due.helm.ctx.go(Voyage::Offer(offer));
    let fleet = due.helm.ctx.setup.fleet.clone();
    until("a crew has it", || fleet.aboard().contains(&offer));
    let said = due.helm.submit("/autonomy pilot").unwrap();
    assert!(
        said.ends_with(" · “Sort the notes” does not start"),
        "{said}"
    );
    quiet(&due.helm);
    assert!(l.stopped(offer).unwrap().is_some());
}

#[test]
fn a_dispatch_waits_for_the_dream_and_then_sends_the_ready_work() {
    let mut due = Due::new(Mode::Auto);
    let l = ledger(due.d());
    let ready = task(&l);
    due.helm.submit("/dispatch").unwrap();
    due.waits(ready.0);
    let said = news(&mut due.helm).unwrap();
    assert_eq!(
        said,
        "“Sort the notes” starts after I look back over the finished work."
    );
    due.dreams();
    quiet(&due.helm);
    assert_eq!(status(due.d(), ready.0), TaskStatus::Done);
}
