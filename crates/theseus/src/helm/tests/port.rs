//! Work while enough finished steps wait for a dream: what the sovereign starts goes at once, and
//! what would go out while they are away goes when Theseus has slept, or when they are back.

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
        helm.ctx.setup.harbor = Some(Arc::new(keep::Port::new(keeper.handle())));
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

    /// Nobody is at the helm any more.
    fn leaves(&mut self) {
        self.helm.presence.away = true;
        self.keeper.handle().user_left();
    }

    /// They say `line`. The keeper here is the test's own, so it hears from the test.
    fn hears(&mut self, line: &str) {
        self.keeper.handle().user_arrived();
        self.helm.submit(line).unwrap();
    }

    /// The bridge looks again until `task` is done.
    fn ends(&mut self, task: i64) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while status(self.d(), task) != TaskStatus::Done {
            assert!(Instant::now() < deadline, "task/{task} is stuck");
            self.helm.news();
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn dreams(&mut self) {
        self.keeper.handle().obey(DreamOrder::Now).unwrap();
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
        ..Orders::default()
    };
    l.create_task_with(&new, &orders).unwrap()
}

#[test]
fn work_the_sovereign_starts_never_waits_for_a_due_dream() {
    for mode in [Mode::Pilot, Mode::Yolo] {
        let mut due = Due::new(mode);
        // they were away until they said this
        due.leaves();
        assert!(due.helm.ctx.shut());
        due.hears("/task Sort the notes");
        quiet(&due.helm);
        assert_eq!(status(due.d(), 2), TaskStatus::Done, "{mode:?}");
        assert!(due.helm.refused().is_empty());
    }
}

#[test]
fn yolo_starts_what_is_offered_while_the_sovereign_is_there() {
    let mut due = Due::new(Mode::Pilot);
    due.helm.submit("/autonomy yolo").unwrap();
    due.helm.submit("what needs work?").unwrap();
    let started = || status(due.dir.path(), 2) == TaskStatus::Done;
    until("it starts", || {
        ledger(due.dir.path()).task(TaskId(2)).is_ok() && started()
    });
}

/// Yolo with an offer it covers and has not started, while nobody is at the helm.
fn unattended() -> Due {
    let mut due = Due::new(Mode::Pilot);
    due.helm.submit("/autonomy yolo").unwrap();
    due.leaves();
    // it waited to be answered since before they went
    due.helm.say("what needs work?", None).unwrap();
    quiet(&due.helm);
    until("yolo looked", || !lock(&due.helm.ctx.held).is_empty());
    assert_eq!(status(due.d(), 2), TaskStatus::Proposed, "nothing is begun");
    due.helm.news();
    assert_eq!(status(due.d(), 2), TaskStatus::Proposed);
    due
}

#[test]
fn yolo_with_nobody_there_goes_on_after_the_dream() {
    let mut due = unattended();
    due.dreams();
    due.ends(2);
}

#[test]
fn yolo_goes_on_when_the_sovereign_is_back_though_no_dream_came() {
    let mut due = unattended();
    due.hears("/crew");
    due.ends(2);
}

#[test]
fn leaving_yolo_leaves_what_it_held_a_plain_offer() {
    let mut due = unattended();
    due.hears("/autonomy pilot");
    due.helm.news();
    quiet(&due.helm);
    assert_eq!(status(due.d(), 2), TaskStatus::Proposed);
    assert!(lock(&due.helm.ctx.held).is_empty());
}

#[test]
fn a_dispatch_that_outlasts_the_sovereign_goes_on_after_the_dream() {
    let mut due = Due::new(Mode::Auto);
    let ready = task(&ledger(due.d()));
    due.leaves();
    due.helm.ctx.go(Voyage::Dispatch(Sender::Word));
    quiet(&due.helm);
    assert_eq!(status(due.d(), ready.0), TaskStatus::Proposed);
    due.dreams();
    due.ends(ready.0);
}

#[test]
fn a_crew_the_port_kept_from_started_work_goes_out_after_the_dream_unless_stopped() {
    for stop in [None, Some("/stop task/2"), Some("/stop all")] {
        let mut due = unattended();
        let order = due.helm.ctx.orders.autonomy.order().unwrap();
        // the port shut between the start and the crew
        let l = ledger(due.d());
        l.start_by_order(TaskId(2), order).unwrap();
        lock(&due.helm.ctx.held).clear();
        due.helm.ctx.go(Voyage::Offer(TaskId(2)));
        quiet(&due.helm);
        assert!(lock(&due.helm.ctx.held).contains(&Voyage::Offer(TaskId(2))));
        let Some(stop) = stop else {
            due.dreams();
            due.ends(2);
            continue;
        };
        due.hears(stop);
        due.helm.news();
        quiet(&due.helm);
        if stop != "/stop all" {
            assert_eq!(status(due.d(), 2), TaskStatus::Failed, "{stop}");
        }
        assert!(l.runs_of(TaskId(2)).unwrap().is_empty(), "{stop}");
    }
}
