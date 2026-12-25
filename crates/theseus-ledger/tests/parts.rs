//! What a pick covers of work that its crew split into parts (`spec/Parts.tla`, and `Covered`,
//! `StartParts` and `PicksStand` in `spec/Dispatch.tla`).

use serde_json::json;
use theseus_ledger::*;

struct Ship {
    l: Ledger,
    talk: TaskId,
    path: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

const GOAL: &str = "goals/survey.md";

impl Ship {
    fn new() -> Ship {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ledger.db");
        let l = Ledger::open(&path).unwrap();
        let talk = l.open_conversation(CONVERSATION, "world.md").unwrap();
        Ship {
            l,
            talk,
            path,
            _dir: dir,
        }
    }

    fn task(&self, title: &str, parent: TaskId, serves: &str) -> TaskId {
        let new = NewTask {
            title: title.into(),
            serves: serves.into(),
            status: TaskStatus::Proposed,
            parent: Some(parent),
            created_by: None,
        };
        self.l.create_task(&new).unwrap()
    }

    /// A crew worked on `task` and came back with `status`.
    fn worked(&self, task: TaskId, status: &str) {
        let run = self.begin(task);
        self.end(run, status);
    }

    fn begin(&self, task: TaskId) -> RunId {
        let new = NewRun {
            task,
            origin: Origin::Waking,
            role: "navigator".into(),
            model: "mock:plan.json".into(),
            plank_set: PlankSet::default(),
            world: None,
        };
        self.l.create_run(&new).unwrap()
    }

    fn end(&self, run: RunId, status: &str) {
        let report = json!({ "report": { "status": status, "summary": "" } });
        let stop = json!({ "reason": "concluded", "call": "c1", "value": report });
        self.l
            .append_session(run, &[(EntryKind::End, stop)])
            .unwrap();
    }

    fn dispatch(
        &self,
        task: TaskId,
        autonomy: Autonomy,
        pick: Option<PickId>,
    ) -> Result<DispatchId> {
        self.decide(task, autonomy, DispatchDecision::Dispatched, pick)
    }

    fn decide(
        &self,
        task: TaskId,
        autonomy: Autonomy,
        decision: DispatchDecision,
        pick: Option<PickId>,
    ) -> Result<DispatchId> {
        self.l.record_dispatch(&NewDispatch {
            task,
            autonomy,
            role: "crew".into(),
            rule: "default".into(),
            decision,
            reason: "it was picked".into(),
            gate: None,
            standing: None,
            pick,
            word: None,
        })
    }

    fn waiting(&self) -> Vec<(TaskId, bool)> {
        let parts = self.l.waiting_parts().unwrap();
        parts.iter().map(|p| (p.task, p.promised)).collect()
    }
}

#[test]
fn the_promise_covers_the_works_own_parts_for_the_same_goal() {
    let ship = Ship::new();
    let work = ship.task("Plan the survey", ship.talk, GOAL);
    ship.l.start_with_plans(work).unwrap();
    assert!(ship.l.starts_what_it_plans(work).unwrap());
    let run = ship.begin(work);
    let near = ship.task("Ask ten readers", work, GOAL);
    let far = ship.task("Send the letters", work, "world.md");
    assert!(ship.waiting().is_empty(), "its crew may plan more");
    assert_eq!(ship.l.pick_for(near, Autonomy::L1).unwrap(), None);
    ship.end(run, "done");
    assert_eq!(ship.waiting(), [(near, true), (far, false)]);

    let pick = ship.l.pick_for(near, Autonomy::L1).unwrap().unwrap();
    assert_eq!((pick.work, pick.named), (work, false));
    assert_eq!(ship.l.pick_for(far, Autonomy::L1).unwrap(), None);
    assert_eq!(
        ship.l.pick_for(near, Autonomy::L0).unwrap(),
        None,
        "ask asks"
    );
    assert!(ship.dispatch(near, Autonomy::L0, Some(pick.id)).is_err());
    assert!(ship.dispatch(far, Autonomy::L1, Some(pick.id)).is_err());
    ship.dispatch(near, Autonomy::L1, Some(pick.id)).unwrap();
    assert_eq!(ship.l.dispatches(near).unwrap()[0].pick, Some(pick.id));

    // a part of a part is not what the card spoke of
    ship.worked(near, "done");
    let deep = ship.task("Ask the tenth again", near, GOAL);
    assert_eq!(ship.l.pick_for(deep, Autonomy::L1).unwrap(), None);
    assert!(ship.dispatch(deep, Autonomy::L1, Some(pick.id)).is_err());
    let parts = ship.l.waiting_parts().unwrap();
    let deep = parts.iter().find(|p| p.task == deep).unwrap();
    assert_eq!((deep.work, deep.promised), (work, false));
}

#[test]
fn half_a_plan_is_asked_about() {
    let ship = Ship::new();
    let work = ship.task("Plan the survey", ship.talk, GOAL);
    ship.l.start_with_plans(work).unwrap();
    let part = ship.task("Ask ten readers", work, GOAL);
    ship.worked(work, "failed");
    assert_eq!(ship.waiting(), [(part, false)]);
    assert_eq!(ship.l.pick_for(part, Autonomy::L1).unwrap(), None);
}

#[test]
fn one_pick_starts_the_parts_its_card_named_and_no_others() {
    let ship = Ship::new();
    let work = ship.task("Plan the survey", ship.talk, GOAL);
    ship.l.decide_offer(work, true).unwrap();
    assert!(!ship.l.starts_what_it_plans(work).unwrap());
    let [a, b, c] = ["a", "b", "c"].map(|t| ship.task(t, work, GOAL));
    ship.worked(work, "done");
    assert_eq!(ship.waiting(), [(a, false), (b, false), (c, false)]);
    // `b` went its way after the card was drawn, and `c` came after
    ship.dispatch(b, Autonomy::L2, None).unwrap();
    assert_eq!(ship.l.start_parts(work, &[a, b, a]).unwrap(), [a]);
    assert_eq!(ship.waiting(), [(c, false)]);
    assert!(
        ship.l.start_parts(work, &[a]).is_err(),
        "a pick counts once"
    );

    let pick = ship.l.pick_for(a, Autonomy::L0).unwrap().unwrap();
    assert!(pick.named, "by name it holds in ask mode too");
    assert!(
        ship.decide(a, Autonomy::L0, DispatchDecision::Asked, None)
            .is_err()
    );
    assert!(ship.dispatch(c, Autonomy::L1, Some(pick.id)).is_err());
    ship.dispatch(a, Autonomy::L0, Some(pick.id)).unwrap();
}

#[test]
fn no_part_of_stopped_or_other_work_is_picked() {
    let ship = Ship::new();
    let work = ship.task("Plan the survey", ship.talk, GOAL);
    let other = ship.task("Plan the feast", ship.talk, GOAL);
    for w in [work, other] {
        ship.l.decide_offer(w, true).unwrap();
        ship.worked(w, "done");
    }
    let part = ship.task("Ask ten readers", work, GOAL);
    assert!(ship.l.start_parts(other, &[part]).is_err());
    assert!(ship.l.start_parts(work, &[other]).is_err());
    ship.l.stop_task(work).unwrap();
    assert!(ship.waiting().is_empty());
    assert!(ship.l.start_parts(work, &[part]).is_err());
}

#[test]
fn a_pick_is_the_sovereigns_and_stays_as_it_was() {
    let ship = Ship::new();
    let work = ship.task("Plan the survey", ship.talk, GOAL);
    let other = ship.task("Plan the feast", ship.talk, GOAL);
    let part = ship.task("Ask ten readers", work, GOAL);
    ship.l.start_with_plans(work).unwrap();
    ship.l.decide_offer(other, true).unwrap();
    ship.worked(other, "done");
    ship.worked(work, "done");
    ship.l.start_parts(work, &[part]).unwrap();
    let late = ship.task("Print the letters", work, GOAL);
    ship.l.stop_task(work).unwrap();
    let conn = rusqlite::Connection::open(&ship.path).unwrap();
    for sql in [
        "UPDATE part_picks SET part = NULL".to_owned(),
        "DELETE FROM part_picks".to_owned(),
        // the promise is made when it starts
        format!("INSERT INTO part_picks (work) VALUES ({})", other.0),
        // twice
        format!("INSERT INTO part_picks (work) VALUES ({})", work.0),
        // of stopped work, and of work it is no part of
        format!(
            "INSERT INTO part_picks (work, part) VALUES ({}, {})",
            work.0, late.0
        ),
        format!(
            "INSERT INTO part_picks (work, part) VALUES ({}, {})",
            other.0, late.0
        ),
    ] {
        assert!(conn.execute(&sql, []).is_err(), "{sql}");
    }
}

/// Parts.tla `StopAll`: a pick from before sends nothing, and the part can be picked again.
#[test]
fn a_pick_holds_until_everything_is_stopped() {
    let ship = Ship::new();
    let work = ship.task("Plan the survey", ship.talk, GOAL);
    ship.l.start_with_plans(work).unwrap();
    let near = ship.task("Ask ten readers", work, GOAL);
    let far = ship.task("Send the letters", work, "world.md");
    ship.worked(work, "done");
    ship.l.start_parts(work, &[near, far]).unwrap();
    let old = [near, far].map(|t| ship.l.pick_for(t, Autonomy::L1).unwrap().unwrap().id);

    assert_eq!(ship.l.last_all_stop().unwrap(), 0);
    assert_eq!(ship.l.stop_all(&[]).unwrap(), []);
    assert_eq!(ship.waiting(), [(near, false), (far, false)]);
    for (task, pick) in [near, far].into_iter().zip(old) {
        assert_eq!(ship.l.pick_for(task, Autonomy::L1).unwrap(), None);
        assert!(ship.dispatch(task, Autonomy::L1, Some(pick)).is_err());
    }
    assert_eq!(ship.l.start_parts(work, &[far]).unwrap(), [far]);
    let new = ship.l.pick_for(far, Autonomy::L0).unwrap().unwrap();
    ship.dispatch(far, Autonomy::L0, Some(new.id)).unwrap();
    // it may be asked about again: all that is missing here is the question
    let asked = ship.decide(near, Autonomy::L0, DispatchDecision::Asked, None);
    let why = asked.unwrap_err().to_string();
    assert!(why.contains("gate"), "{why}");
}

/// Dispatch.tla `heard`: only a decision made under a word is a reason to send the rest, and a
/// word from before everything was stopped decides nothing.
#[test]
fn a_word_holds_until_everything_is_stopped() {
    let ship = Ship::new();
    let [a, b, c] = ["a", "b", "c"].map(|t| {
        let new = NewTask {
            title: t.into(),
            serves: GOAL.into(),
            status: TaskStatus::Proposed,
            parent: None,
            created_by: None,
        };
        ship.l.create_task(&new).unwrap()
    });
    let sent = |task, word| {
        let d = NewDispatch {
            task,
            autonomy: Autonomy::L1,
            role: "crew".into(),
            rule: "default".into(),
            decision: DispatchDecision::Dispatched,
            reason: "it is ready".into(),
            gate: None,
            standing: None,
            pick: None,
            word,
        };
        ship.l.record_dispatch(&d)?;
        Ok::<_, Error>(ship.l.dispatches(task)?.pop().unwrap())
    };
    let by_word = sent(a, Some(0)).unwrap();
    let by_answer = sent(b, None).unwrap();
    assert!(ship.l.word_holds(&by_word).unwrap());
    assert!(!ship.l.word_holds(&by_answer).unwrap());
    ship.begin(a);
    assert_eq!(ship.l.stop_all(&[a, b]).unwrap(), [a, b]);
    assert!(ship.l.is_stopped(a).unwrap() && ship.l.is_stopped(b).unwrap());
    assert!(!ship.l.word_holds(&by_word).unwrap());
    assert!(sent(c, Some(0)).is_err(), "it was said before");
    sent(c, Some(1)).unwrap();
    let conn = rusqlite::Connection::open(&ship.path).unwrap();
    for sql in ["UPDATE all_stops SET at = ''", "DELETE FROM all_stops"] {
        assert!(conn.execute(sql, []).is_err(), "{sql}");
    }
}

/// Dispatch.tla `AgainWith`: what a pick starts again, however far up, and what was held because
/// of it; and what no pick can start.
#[test]
fn a_pick_starts_again_what_has_to_come_first() {
    let ship = Ship::new();
    let work = ship.task("Plan the survey", ship.talk, GOAL);
    ship.l.decide_offer(work, true).unwrap();
    let part = |title: &str, after: &[TaskId]| {
        let new = NewTask {
            title: title.into(),
            serves: GOAL.into(),
            status: TaskStatus::Proposed,
            parent: Some(work),
            created_by: None,
        };
        let orders = Orders {
            role: Some("scout".into()),
            after: after.to_vec(),
            brief: Brief {
                added: vec![format!("{title} in ink")],
                ..Brief::default()
            },
            ..Orders::default()
        };
        ship.l.create_task_with(&new, &orders).unwrap()
    };
    let ask = part("Ask", &[]);
    let sort = part("Sort", &[ask]);
    let print = part("Print", &[ask]);
    let count = part("Count", &[sort]);
    ship.worked(work, "done");
    ship.dispatch(ask, Autonomy::L2, None).unwrap();
    ship.l.set_task_status(ask, TaskStatus::Active).unwrap();
    let run = ship.begin(ask);
    ship.l.stop_task(ask).unwrap();
    // it is not known yet whether it is done
    let of = |task: TaskId| {
        let parts = ship.l.waiting_parts().unwrap();
        parts.into_iter().find(|p| p.task == task).unwrap()
    };
    assert_eq!((of(sort).again, of(sort).barred), (vec![], Some(ask)));
    assert_eq!(of(count).barred, None, "it comes after one that can wait");
    let why = ship.l.start_parts(work, &[ask, sort]).unwrap_err();
    assert!(why.to_string().contains("is being stopped"), "{why}");

    ship.end(run, "failed");
    ship.l.set_task_status(ask, TaskStatus::Failed).unwrap();
    // a dispatcher sent with a word held two of them
    for held in [sort, print] {
        let held_back = DispatchDecision::Held;
        ship.decide(held, Autonomy::L2, held_back, None).unwrap();
        ship.l.set_task_status(held, TaskStatus::Blocked).unwrap();
    }
    assert_eq!(ship.waiting(), [(count, false)]);
    assert_eq!(of(count).again, [ask, sort, print]);
    assert!(ship.l.start_parts(work, &[count]).is_err());
    assert!(ship.l.start_parts(work, &[ask, sort, count]).is_err());
    let all = [ask, sort, print, count];
    assert_eq!(picked_with(&ship.l.waiting_parts().unwrap()), all);
    let gone = ship.l.start_parts(work, &all).unwrap();
    let [ask2, sort2, print2] = gone[..3] else {
        panic!("{gone:?}")
    };
    assert_eq!(gone[3], count);
    for (new, old, after) in [
        (ask2, ask, vec![]),
        (sort2, sort, vec![ask2]),
        (print2, print, vec![ask2]),
    ] {
        let task = ship.l.task(new).unwrap();
        assert_eq!(ship.l.tries(new).unwrap(), Some(old));
        assert_eq!((task.role.as_deref(), task.after), (Some("scout"), after));
        let told = ship.l.agreed(new).unwrap();
        assert_eq!(
            told,
            ship.l.agreed(old).unwrap(),
            "its crew is told the same"
        );
        assert_eq!(told.planned.len(), 1);
    }
    assert_eq!(ship.l.task(count).unwrap().after, [sort2]);
    assert_eq!(ship.l.ready_tasks().unwrap(), [ask2]);
    assert!(ship.waiting().is_empty());

    // whoever writes past this library
    let conn = rusqlite::Connection::open(&ship.path).unwrap();
    let unpicked = part("Ask", &[]);
    let tries = |new: TaskId, of: TaskId| {
        let sql = "INSERT INTO tries (task_id, of) VALUES (?1, ?2)";
        conn.execute(sql, [new.0, of.0]).is_err()
    };
    assert!(tries(unpicked, ask2), "it has not ended");
    let failed = part("Bind", &[]);
    ship.l.set_task_status(failed, TaskStatus::Failed).unwrap();
    assert!(tries(unpicked, failed), "nobody picked it");
    ship.l.set_task_status(failed, TaskStatus::Done).unwrap();
    ship.l.start_parts(work, &[unpicked]).unwrap();
    assert!(tries(unpicked, failed), "what is done is not done again");
}

/// `spec/Words.tla` with a part tried again (`WordsAgain.tla`): the new try hears what was said to the
/// part before it and to the whole, in the order it was said.
#[test]
fn a_part_that_starts_again_hears_what_was_said_to_the_part_before_it() {
    let ship = Ship::new();
    let work = ship.task("Plan the survey", ship.talk, GOAL);
    ship.l.decide_offer(work, true).unwrap();
    let ask = ship.task("Ask", work, GOAL);
    let new = NewTask {
        title: "Sort".into(),
        serves: GOAL.into(),
        status: TaskStatus::Proposed,
        parent: Some(work),
        created_by: None,
    };
    let orders = Orders {
        role: Some("scout".into()),
        after: vec![ask],
        ..Orders::default()
    };
    let sort = ship.l.create_task_with(&new, &orders).unwrap();
    ship.worked(work, "done");
    ship.dispatch(ask, Autonomy::L2, None).unwrap();
    ship.l.set_task_status(ask, TaskStatus::Active).unwrap();
    let told = [
        ship.l.say_to(work, "be kind", &[]).unwrap(),
        ship.l.say_to(ask, "ask ten", &[]).unwrap(),
        ship.l.say_to(work, "be quick", &[]).unwrap(),
    ];
    ship.l.stop_task(ask).unwrap();
    ship.l.set_task_status(ask, TaskStatus::Failed).unwrap();
    let went = ship.l.start_parts(work, &[ask, sort]).unwrap();
    let anew = went.into_iter().find(|t| *t != sort).unwrap();
    let words = |task| -> Vec<WordId> {
        let words = ship.l.words_to(task).unwrap();
        words.into_iter().map(|w| w.id).collect()
    };
    assert_eq!(words(anew), told);
    assert_eq!(words(sort), [told[0], told[2]]);
    // nobody can say more to the one that ended, and the new try is told when its crew sets out
    assert!(ship.l.say_to(ask, "late", &[]).is_err());
    let pick = ship.l.pick_for(anew, Autonomy::L1).unwrap().unwrap();
    ship.dispatch(anew, Autonomy::L1, Some(pick.id)).unwrap();
    ship.l.set_task_status(anew, TaskStatus::Active).unwrap();
    let run = ship.begin(anew);
    let brief = serde_json::json!({ "role": "user", "content": [] });
    ship.l.append_briefing(run, &brief, &told).unwrap();
    let heard = ship.l.told_word(told[1]).unwrap().unwrap().heard;
    assert_eq!((heard[0].task, heard[0].briefed), (anew, true));
}

/// What a part waits for may be an offer that was tried again.
/// The part waits for the one that took its place, and is not offered while that is undone.
#[test]
fn a_part_after_an_offer_waits_for_what_took_its_place() {
    let ship = Ship::new();
    let work = ship.task("Plan the survey", ship.talk, GOAL);
    let letters = ship.task("Write the letters", ship.talk, GOAL);
    for w in [work, letters] {
        ship.l.decide_offer(w, true).unwrap();
    }
    let new = NewTask {
        title: "Send them".into(),
        serves: GOAL.into(),
        status: TaskStatus::Proposed,
        parent: Some(work),
        created_by: None,
    };
    let orders = Orders {
        after: vec![letters],
        ..Orders::default()
    };
    let send = ship.l.create_task_with(&new, &orders).unwrap();
    ship.worked(work, "done");
    let barred = || ship.l.waiting_parts().unwrap()[0].barred;
    assert_eq!(barred(), None, "it is under way");
    ship.l.set_task_status(letters, TaskStatus::Failed).unwrap();
    assert_eq!(barred(), Some(letters), "its own card starts it again");
    assert!(ship.l.start_parts(work, &[send]).is_err());
    let anew = ship.l.try_again(letters, false).unwrap();
    assert_eq!(barred(), None);
    assert_eq!(ship.l.task(send).unwrap().after, [anew]);
    assert_eq!(ship.l.start_parts(work, &[send]).unwrap(), [send]);
    assert!(!ship.l.ready_tasks().unwrap().contains(&send));
    ship.l.set_task_status(anew, TaskStatus::Done).unwrap();
    assert_eq!(ship.l.ready_tasks().unwrap(), [send]);
}
