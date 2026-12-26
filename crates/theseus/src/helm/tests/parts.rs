//! Work that its crew splits into parts, on the bridge (`spec/Parts.tla`): what one pick starts,
//! and what is asked about, in every mode.

use theseus_host::ledger::{DispatchDecision, held};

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
                String::new().into()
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

/// `parts`, each at work until the file `go` is there.
fn long_parts(parts: &str) -> tempfile::TempDir {
    let dir = planned(parts);
    let reports = "report({ status: 'done', summary: 'done' });";
    // the second turn: what a crew does that was cut off in the first
    let crew = json!([{ "run": [until_go(dir.path())] }, { "run": [reports] }]);
    turns(dir.path(), "crew.json", crew);
    dir
}

fn never_sent(d: &Path, task: i64) {
    assert_eq!(status(d, task), TaskStatus::Proposed, "task/{task}");
    let l = ledger(d);
    assert!(l.dispatches(TaskId(task)).unwrap().is_empty());
    assert!(l.runs_of(TaskId(task)).unwrap().is_empty());
}

const KILL: &str = "THESEUS_BRIDGE_TO_KILL";

/// A bridge in a process of its own: it plans, one of two parts is picked, and the crew of that
/// one works until the process is killed.
#[test]
#[ignore = "run by the test that kills it"]
fn a_bridge_to_kill() {
    let Ok(at) = std::env::var(KILL) else { return };
    let (mode, d) = at.split_once(' ').unwrap();
    let d = Path::new(d);
    let mut helm = offered(d, Mode::named(mode).unwrap());
    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    helm.submit("/start task/3").unwrap();
    thread::sleep(Duration::from_secs(120));
}

/// Dispatch.tla `NothingUnsaid`, `Crash`: that a crew was cut off is no word to send the others.
#[test]
fn a_killed_bridge_leaves_the_parts_nobody_picked() {
    for mode in [Mode::Ask, Mode::Pilot, Mode::Auto] {
        let dir = long_parts("{ title: 'Ask ten readers' }, { title: 'Send it to all customers' }");
        let d = dir.path();
        let mut bridge = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "helm::tests::parts::a_bridge_to_kill",
            ])
            .env(KILL, format!("{mode} {}", d.display()))
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        until("the picked part is under way", || d.join("out/3").exists());
        bridge.kill().unwrap();
        bridge.wait().unwrap();
        // what it had only just forked may have the lock until it runs a program of its own
        until("its hold is let go", || {
            held(&d.join("ledger.db"), &TaskId(3)).is_none()
        });

        let next = helm(d, None, mode).take_up();
        std::fs::write(d.join("go"), "").unwrap();
        until("the picked part is done", || {
            status(d, 3) == TaskStatus::Done
        });
        quiet(&next);
        never_sent(d, 4);
        assert_eq!(waiting(d), [4], "{mode}");
        assert!(ledger(d).open_petitions().unwrap().is_empty(), "{mode}");
    }
}

/// An answer about one Task is no word to send the others, unless they had given one.
#[test]
fn an_answer_sends_what_it_is_about() {
    for word in [false, true] {
        let dir = planned(TWO);
        let d = dir.path();
        let ask = "await petition.ask({ question: 'Which ten?' });\nreport({ status: 'done', summary: 'done' });";
        turns(d, "crew.json", json!([{ "run": [ask] }]));
        let mut helm = offered(d, Mode::Pilot);
        helm.decide(TaskId(2), true, false).unwrap();
        quiet(&helm);
        helm.submit("/start task/3").unwrap();
        quiet(&helm);
        if word {
            helm.set_mode(Mode::Ask, "Shift+Tab").unwrap();
            helm.submit("/dispatch").unwrap();
            quiet(&helm);
            assert_eq!(ledger(d).open_petitions().unwrap().len(), 2, "it asks");
            helm.submit("/answer petition/2 approve").unwrap();
            until("it asks which ten", || {
                ledger(d).petition(PetitionId(3)).is_ok()
            });
            quiet(&helm);
            continue;
        }
        helm.submit("/answer petition/1 the first ten").unwrap();
        until("the part is done", || status(d, 3) == TaskStatus::Done);
        quiet(&helm);
        never_sent(d, 4);
    }
}

/// Dispatch.tla `StopAll`, Parts.tla `StopAll`: nothing goes on until the sovereign says so, in
/// this process, in every mode, and in the next one.
#[test]
fn stop_all_leaves_what_had_not_started_to_the_sovereign() {
    let parts = "{ title: 'Ask ten readers' }, { title: 'Ask ten more' }, { title: 'Count the answers' }, { title: 'Send it' }";
    for (promised, mode) in [(true, Mode::Pilot), (false, Mode::Ask), (false, Mode::Auto)] {
        let dir = long_parts(parts);
        let d = dir.path();
        let mut helm = offered(d, mode);
        helm.decide(TaskId(2), true, promised).unwrap();
        if !promised {
            quiet(&helm);
            helm.submit("/start task/3 task/4 task/5").unwrap();
        }
        until("two are out", || {
            [3, 4].iter().all(|t| d.join(format!("out/{t}")).exists())
        });
        assert_eq!(helm.moot("/stop all"), None);
        let said = helm.submit("/stop all").unwrap();
        let next = match promised {
            true => {
                "“Count the answers” and “Send it” had not started: they wait until you start them."
            }
            false => "“Count the answers” had not started: it waits until you start it.",
        };
        assert_eq!(
            said.en(),
            format!(
                "Stopping “Ask ten readers” and “Ask ten more”. What was done so far stays. {next}"
            )
        );
        quiet(&helm);
        assert_eq!([3, 4].map(|t| status(d, t)), [TaskStatus::Failed; 2]);
        assert_eq!(waiting(d), [5, 6], "on their card again");
        assert_eq!(helm.moot("/stop all").unwrap().en(), "no work is under way");

        helm.set_mode(Mode::Ask, "Shift+Tab").unwrap();
        helm.set_mode(Mode::Pilot, "Shift+Tab").unwrap();
        thread::sleep(super::super::yolo::PASSING + Duration::from_millis(500));
        quiet(&helm);
        drop(helm);
        let mut next = helm_as(d, None, Standing::new(Mode::Auto, None)).take_up();
        quiet(&next);
        for task in [5, 6] {
            never_sent(d, task);
        }

        next.submit("/start task/5").unwrap();
        std::fs::write(d.join("go"), "").unwrap();
        until("it goes when they say so", || {
            status(d, 5) == TaskStatus::Done
        });
        quiet(&next);
        never_sent(d, 6);
        assert_eq!(picked(d, 5), Some(true));
    }
}

/// Developer finding D2: work that waits for an answer is under way too.
#[test]
fn stop_all_stops_the_work_that_waits_for_an_answer() {
    let dir = planned(TWO);
    let d = dir.path();
    let ask = "await petition.ask({ question: 'Which ten?' });\nreport({ status: 'done', summary: 'done' });";
    turns(d, "crew.json", json!([{ "run": [ask] }]));
    let mut helm = offered(d, Mode::Pilot);
    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    helm.submit("/start task/3").unwrap();
    quiet(&helm);
    assert_eq!(helm.moot("/stop all"), None);
    let said = helm.submit("/stop all").unwrap();
    assert_eq!(
        said.en(),
        "Stopping “Ask ten readers”. What was done so far stays."
    );
    assert_eq!(status(d, 3), TaskStatus::Failed);
    assert!(ledger(d).open_petitions().unwrap().is_empty());
    let late = helm.submit("/answer petition/1 the first ten");
    assert!(late.is_err(), "{late:?}");
    quiet(&helm);
    assert_eq!(ledger(d).runs_of(TaskId(3)).unwrap().len(), 1);
    never_sent(d, 4);
}

/// The word given with `/dispatch` ends with it, also for what it had asked about.
#[test]
fn stop_all_ends_the_word_to_send_what_is_ready() {
    for stop in [false, true] {
        let dir = planned("{ title: 'Ask ten readers' }, { title: 'Count the answers' }");
        let d = dir.path();
        let split = "const a = await thread.propose({ title: 'Ask ten readers', role: 'crew' });\nawait thread.propose({ title: 'Count the answers', role: 'crew', after: [a] });\nreport({ status: 'done', summary: 'planned' });";
        turns(d, "plan.json", json!([{ "run": [split] }]));
        let mut helm = offered(d, Mode::Ask);
        helm.decide(TaskId(2), true, false).unwrap();
        quiet(&helm);
        helm.submit("/dispatch").unwrap();
        quiet(&helm);
        assert_eq!(ledger(d).open_petitions().unwrap().len(), 1);
        if stop {
            helm.submit("/stop all").unwrap();
        }
        // a yes is their word for the one it is about
        helm.submit("/answer petition/1 approve").unwrap();
        until("the first is done", || status(d, 3) == TaskStatus::Done);
        quiet(&helm);
        let asked = ledger(d).petition(PetitionId(2)).is_ok();
        assert_eq!(asked, !stop, "the second is asked about only by the word");
        if stop {
            never_sent(d, 4);
        }
    }
}

/// A plan of two parts, the second after the first.
fn one_after_the_other() -> tempfile::TempDir {
    let dir = long_parts(TWO);
    let split = "const a = await thread.propose({ title: 'Ask ten readers', role: 'crew' });\nawait thread.propose({ title: 'Count the answers', role: 'crew', after: [a] });\nreport({ status: 'done', summary: 'planned' });";
    let turn = json!([{ "run": [split] }]);
    turns(dir.path(), "plan.json", turn);
    dir
}

fn crews_report(d: &Path, status: &str) {
    let report = format!("report({{ status: '{status}', summary: 'so it went' }});");
    turns(d, "crew.json", json!([{ "run": [report] }]));
}

/// Dispatch.tla `PickedCanStart`, `AgainWith`: after a stop of everything the part that waits is
/// offered with the one before it, which starts again. To start it alone is refused, and that
/// changes nothing.
#[test]
fn what_waits_for_a_stopped_part_starts_again_from_it() {
    let dir = one_after_the_other();
    let d = dir.path();
    let mut helm = offered(d, Mode::Pilot);
    helm.decide(TaskId(2), true, true).unwrap();
    until("the first is out", || d.join("out/3").exists());
    helm.submit("/stop all").unwrap();
    quiet(&helm);
    assert_eq!(status(d, 3), TaskStatus::Failed);
    let l = ledger(d);
    let part = l.waiting_parts().unwrap().pop().unwrap();
    assert_eq!((part.task, part.again), (TaskId(4), vec![TaskId(3)]));

    let why = "“Count the answers” comes after “Ask ten readers”, which was stopped; /start task/3 task/4 starts that again first";
    assert_eq!(helm.moot("/start task/4").unwrap().en(), why);
    assert_eq!(helm.submit("/start task/4").unwrap_err().en(), why);
    quiet(&helm);
    never_sent(d, 4);
    assert_eq!(status(d, 2), TaskStatus::Active, "the work is not over");

    crews_report(d, "done");
    assert_eq!(helm.moot("/start task/3 task/4"), None);
    helm.submit("/start task/3 task/4").unwrap();
    until("all of it is done", || status(d, 2) == TaskStatus::Done);
    quiet(&helm);
    assert_eq!(l.tries(TaskId(5)).unwrap(), Some(TaskId(3)));
    assert_eq!([4, 5].map(|t| picked(d, t)), [Some(true); 2]);
    let began = |t| l.runs_of(TaskId(t)).unwrap()[0].id;
    assert!(began(5) < began(4), "in their order");
    assert_eq!(
        status(d, 3),
        TaskStatus::Failed,
        "what was stopped stays so"
    );
    assert!(helm.submit("/start task/3 task/4").is_err(), "once");
}

/// The same for a part that failed while the one after it was not picked yet.
#[test]
fn what_waits_for_a_failed_part_starts_again_from_it() {
    let dir = one_after_the_other();
    let d = dir.path();
    crews_report(d, "failed");
    let mut helm = offered(d, Mode::Ask);
    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    helm.submit("/start task/3").unwrap();
    until("it failed", || status(d, 3) == TaskStatus::Failed);
    quiet(&helm);
    assert!(
        helm.moot("/start task/4")
            .unwrap()
            .en()
            .contains("ended failed")
    );
    never_sent(d, 4);
    crews_report(d, "done");
    helm.submit("/start task/3 task/4").unwrap();
    until("all of it is done", || status(d, 2) == TaskStatus::Done);
    quiet(&helm);
}

/// Parts.tla `TriedAsSaid`: a plan tried again starts its parts if its card said so. A line that
/// said nothing of them does not, and says that.
#[test]
fn a_plan_tried_again_starts_its_parts_as_its_card_said() {
    for said in [true, false] {
        let dir = planned(TWO);
        let d = dir.path();
        crews_report(d, "failed");
        let mut helm = offered(d, Mode::Pilot);
        helm.decide(TaskId(2), true, true).unwrap();
        until("it ended undone", || status(d, 2) == TaskStatus::Partial);
        quiet(&helm);
        crews_report(d, "done");
        let reply = match said {
            true => Bridge::again(&mut helm, TaskId(2), true),
            false => helm.submit("/again task/2"),
        };
        let told = "It plans the work first. The parts it plans wait for you to start them.";
        assert_eq!(reply.unwrap().en(), if said { "" } else { told });
        quiet(&helm);
        if said {
            until("all of it is done", || status(d, 5) == TaskStatus::Done);
            assert_eq!(picked(d, 6), Some(false));
        } else {
            assert_eq!(waiting(d), [6, 7]);
        }
        quiet(&helm);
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
        card.options[0].says.en(),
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
    assert!(none.en().contains("task/9"), "{none:?}");
}

/// Asked in the talk what a part waits for, an answer has what the screen says.
#[test]
fn an_answer_is_told_what_each_part_waits_for() {
    let dir = planned(TWO);
    let d = dir.path();
    turns(
        d,
        "voice.json",
        json!([
            { "run": ["await thread.propose({ title: 'Plan the survey', role: 'navigator' });"] },
            { "text": "I would plan it first." },
            { "text": "One is under way." }
        ]),
    );
    let split = "const part = (p: any) => thread.propose({ role: 'crew', ...p });
const read = await part({ title: 'Read the messages' });
await part({ title: 'Sort them', after: [read] });
await part({ title: 'Send it', serves: 'goals/epoch.md' });
report({ status: 'done', summary: 'planned' });";
    turns(d, "plan.json", json!([{ "run": [split] }]));
    turns(d, "crew.json", json!([{ "run": [until_go(d)] }]));
    let mut helm = offered(d, Mode::Pilot);
    helm.decide(TaskId(2), true, true).unwrap();
    until("the first is under way", || {
        held(&d.join("ledger.db"), &TaskId(3)).is_some()
    });
    helm.submit("what are they waiting for?").unwrap();
    let l = ledger(d);
    until("the answer began", || {
        l.runs_of(TaskId(1)).unwrap().len() == 2
    });
    until("it is given", || helm.speaking().is_none());
    let run = l.runs_of(TaskId(1)).unwrap().pop().unwrap().id;
    let told = l.session(run).unwrap()[0].body.to_string();
    for line in [
        r#"task/3 \"Read the messages\" is being worked on"#,
        r#"task/4 \"Sort them\" is a part of task/2, which starts what it plans, unless the mode is ask, after \"Read the messages\""#,
        r#"task/5 \"Send it\" is a part of task/2 and waits for the sovereign"#,
    ] {
        assert!(told.contains(line), "{line}\n{told}");
    }
    std::fs::write(d.join("go"), "").unwrap();
    until("both are done", || status(d, 4) == TaskStatus::Done);
    quiet(&helm);
}
