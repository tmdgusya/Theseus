//! Work that its crew splits into parts, on the bridge (`spec/Parts.tla`): what one pick starts,
//! and what is asked about, in every mode.

use theseus_host::ledger::DispatchDecision;

use super::crews::{status, until, until_go};
use super::*;

const OTHER: &str = "goals/epoch.md";

/// A World whose planner splits work into `parts` (TypeScript objects), each done by the crew.
/// Theseus offers the plan as task/2.
fn planned(parts: &str) -> tempfile::TempDir {
    planned_by("navigator", parts)
}

fn planned_by(role: &str, parts: &str) -> tempfile::TempDir {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("navigator", &plays("plan.json")),
        ("shipwright", &plays("plan.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    let offer = format!("await thread.propose({{ title: 'Plan the survey', role: '{role}' }});");
    let voice = json!([{ "run": [offer] }, { "text": "I would plan it first." }]);
    turns(d, "voice.json", voice);
    let split = format!(
        "for (const p of [{parts}]) await thread.propose({{ role: 'crew', ...p }});\nreport({{ status: 'done', summary: 'planned' }});"
    );
    turns(d, "plan.json", json!([{ "run": [split] }]));
    let done = json!([{ "run": ["report({ status: 'done', summary: 'done' });"] }]);
    turns(d, "crew.json", done);
    dir
}

const TWO: &str = "{ title: 'Ask ten readers' }, { title: 'Count the answers' }";

/// The bridge with the plan offered and not started.
fn offered(d: &Path, mode: Mode) -> Helm {
    // as `--autonomy` sets it: a standing order is somebody's word
    let mut helm = helm_as(d, None, Standing::new(mode, Some("--autonomy".into())));
    helm.submit("Survey the readers").unwrap();
    until("the plan is offered", || {
        ledger(d).task(TaskId(2)).is_ok() && helm.speaking().is_none()
    });
    helm
}

fn waiting(d: &Path) -> Vec<i64> {
    let parts = ledger(d).waiting_parts().unwrap();
    parts.iter().map(|p| p.task.0).collect()
}

/// How a part was sent: under a pick, and whether that named it.
fn picked(d: &Path, task: i64) -> Option<bool> {
    let l = ledger(d);
    let sent = l.dispatches(TaskId(task)).unwrap().pop()?;
    assert_eq!(sent.decision, DispatchDecision::Dispatched);
    sent.pick.map(|p| l.part_pick(p).unwrap().named)
}

#[test]
fn a_plan_whose_card_said_so_starts_its_parts_and_asks_about_another_goal() {
    let parts =
        format!("{{ title: 'Ask ten readers' }}, {{ title: 'Send it', serves: '{OTHER}' }}");
    for mode in [Mode::Pilot, Mode::Auto] {
        let dir = planned(&parts);
        let d = dir.path();
        let mut helm = offered(d, mode);
        assert!(helm.plans(TaskId(2)));
        helm.decide(TaskId(2), true, true).unwrap();
        until("the part went by itself", || {
            ledger(d).task(TaskId(3)).is_ok() && status(d, 3) == TaskStatus::Done
        });
        quiet(&helm);
        assert_eq!(picked(d, 3), Some(false), "{mode}");
        assert_eq!(status(d, 4), TaskStatus::Proposed, "{mode}: another goal");
        assert_eq!(waiting(d), [4]);
        assert!(ledger(d).open_petitions().unwrap().is_empty(), "one card");

        helm.submit("/start task/4").unwrap();
        until("all of it is done", || status(d, 2) == TaskStatus::Done);
        assert_eq!(picked(d, 4), Some(true));
        quiet(&helm);
        let again = helm.submit("/start task/4").unwrap_err();
        assert!(!again.is_empty(), "a pick counts once");
    }
}

#[test]
fn in_ask_mode_one_pick_starts_the_parts_the_card_names() {
    let dir = planned(TWO);
    let d = dir.path();
    let mut helm = offered(d, Mode::Ask);
    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    assert_eq!(waiting(d), [3, 4]);
    assert_eq!(helm.moot("/start task/3 task/4"), None);
    helm.submit("/start task/3 task/4").unwrap();
    until("all of it is done", || status(d, 2) == TaskStatus::Done);
    quiet(&helm);
    assert_eq!([picked(d, 3), picked(d, 4)], [Some(true); 2]);
    let asked = ledger(d).petition(PetitionId(1));
    assert!(asked.is_err(), "nobody asked again");
    assert!(helm.moot("/start task/3 task/4").is_some());
    let end = ledger(d).talk(TaskId(1)).unwrap().pop().unwrap();
    assert_eq!((end.kind, end.offer), (TalkKind::Ended, Some(TaskId(2))));
}

#[test]
fn a_promise_rests_while_the_sovereign_wants_to_be_asked() {
    let dir = planned(TWO);
    let d = dir.path();
    let mut helm = offered(d, Mode::Pilot);
    helm.set_mode(Mode::Ask, "Shift+Tab").unwrap();
    // the card was drawn before
    helm.decide(TaskId(2), true, true).unwrap();
    quiet(&helm);
    assert_eq!(waiting(d), [3, 4]);
    helm.set_mode(Mode::Pilot, "Shift+Tab").unwrap();
    until("it holds again", || status(d, 2) == TaskStatus::Done);
    assert_eq!([picked(d, 3), picked(d, 4)], [Some(false); 2]);
}

#[test]
fn the_parts_of_a_crew_that_works_itself_wait_on_a_card() {
    let dir = planned_by("shipwright", TWO);
    let d = dir.path();
    // the built-in shipwright offers no work; this World lets it
    let doc = "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/plan.json\n    fallback: []\n    grant: all\n---\n";
    write(d, "world/crew/shipwright.md", doc);
    let mut helm = offered(d, Mode::Pilot);
    assert!(!helm.plans(TaskId(2)));
    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    assert_eq!(waiting(d), [3, 4]);
    let why = helm.submit("/start task/3 task/2").map(|_| waiting(d));
    assert_eq!(why, Ok(vec![4]), "what is no part of it is left alone");
}

#[test]
fn yolo_starts_the_parts_under_its_order() {
    let dir = planned(TWO);
    let d = dir.path();
    let helm = offered(d, Mode::Yolo);
    until("all of it is done", || status(d, 2) == TaskStatus::Done);
    quiet(&helm);
    let l = ledger(d);
    for part in [3, 4] {
        let sent = l.dispatches(TaskId(part)).unwrap().pop().unwrap();
        assert!(sent.standing.is_some() && sent.pick.is_none());
    }
    assert!(!l.starts_what_it_plans(TaskId(2)).unwrap());
}

/// Dispatch.tla `Crash`: the pick stands, and the next bridge sends the crews.
#[test]
fn a_pick_survives_the_process() {
    for named in [true, false] {
        let dir = planned(TWO);
        let d = dir.path();
        let mut first = offered(d, Mode::Pilot);
        let l = ledger(d);
        // the work's own crew comes home while the ship sleeps, so nobody follows it
        match named {
            true => first.decide(TaskId(2), true, false).unwrap(),
            false => {
                l.start_with_plans(TaskId(2)).unwrap();
                first.ctx.tell(Voyage::Offer(TaskId(2)).sail(&first.ctx));
                String::new()
            }
        };
        quiet(&first);
        assert_eq!(waiting(d), [3, 4]);
        if named {
            l.start_parts(TaskId(2), &[TaskId(3), TaskId(4)]).unwrap();
        }
        drop(first);
        let next = helm(d, None, Mode::Pilot).take_up();
        until("all of it is done", || status(d, 2) == TaskStatus::Done);
        quiet(&next);
        assert_eq!(picked(d, 3), Some(named));
    }
}

/// Dispatch.tla `NoStartAfterStop`.
#[test]
fn stopping_the_work_ends_the_parts_that_wait() {
    let dir = planned(TWO);
    let d = dir.path();
    let mut helm = offered(d, Mode::Ask);
    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    helm.submit("/stop task/2").unwrap();
    assert_eq!(waiting(d), [0; 0]);
    assert!(helm.submit("/start task/3 task/4").is_err());
    assert_eq!([3, 4].map(|t| status(d, t)), [TaskStatus::Blocked; 2]);
}

/// Dispatch.tla `Word`, `StartParts`: whoever asks while a dispatcher is out does not wait for its
/// crews.
#[test]
fn picked_parts_go_out_beside_the_crews_that_are_out() {
    let dir = planned("{ title: 'Ask ten readers' }, { title: 'Wait long', role: 'scout' }");
    let d = dir.path();
    turns(d, "scout.json", json!([{ "run": [until_go(d)] }]));
    let doc = "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/scout.json\n    fallback: []\n    grant: all\n---\n";
    write(d, "world/crew/scout.md", doc);
    let mut helm = offered(d, Mode::Ask);
    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    helm.submit("/start task/4").unwrap();
    until("the long one is out", || status(d, 4) == TaskStatus::Active);
    helm.submit("/start task/3").unwrap();
    until("the other is done", || status(d, 3) == TaskStatus::Done);
    assert_eq!(status(d, 4), TaskStatus::Active);
    std::fs::write(d.join("go"), "").unwrap();
    until("all of it is done", || status(d, 2) == TaskStatus::Done);
    quiet(&helm);
}

/// The parts can be asked for in words too: a card that names them, and one pick.
#[test]
fn theseus_offers_the_parts_when_asked() {
    let parts =
        format!("{{ title: 'Ask ten readers' }}, {{ title: 'Send it', serves: '{OTHER}' }}");
    let dir = planned(&parts);
    let d = dir.path();
    let mut helm = offered(d, Mode::Ask);
    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    turns(
        d,
        "voice.json",
        json!([
            {}, {},
            { "run": ["await bridge.offer({ do: 'start.parts', with: 'task/2' });"] },
            { "text": "Here they are." }
        ]),
    );
    helm.submit("Then go on with it").unwrap();
    quiet(&helm);
    let l = ledger(d);
    let card = l.act_offer(OfferId(1)).unwrap();
    assert_eq!(card.options[0].line, "/start task/3 task/4");
    assert_eq!(
        card.options[0].says,
        "Start the parts of “Plan the survey”: “Ask ten readers”, “Send it” (for another goal: Trustworthy notes)"
    );
    assert_eq!(waiting(d), [3, 4], "an offer starts nothing");
    helm.choose(OfferId(1), Some(0)).unwrap();
    until("all of it is done", || status(d, 2) == TaskStatus::Done);
    quiet(&helm);
}

/// What does not exist is said to be missing, and looking for it writes nothing.
#[test]
fn starting_what_is_not_there_says_so_and_creates_no_ledger() {
    let dir = planned(TWO);
    let d = dir.path();
    let mut empty = helm(d, None, Mode::Pilot);
    for line in ["/start task/9", "/start task/8 task/9"] {
        assert!(empty.submit(line).is_err());
    }
    assert!(!d.join("ledger.db").exists());
    drop(empty);
    let mut helm = offered(d, Mode::Pilot);
    let none = helm.submit("/start task/9").unwrap_err();
    assert!(none.contains("task/9"), "{none}");
}
