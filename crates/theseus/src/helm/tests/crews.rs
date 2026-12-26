//! Stopping work, going on with it and trying it again, from the bridge.

use std::fs::File;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::Command;

use theseus_host::ledger::{
    Autonomy, DispatchDecision, EntryKind, Hold, NewDispatch, NewRun, NewTask, Orders, PlankSet,
    TalkKind, held,
};

use super::*;
use crate::budget;
use crate::config::{Config, Found};

/// A script that sleeps in a grandchild the first time and is done the second. The process it
/// waits for is in the file `pid`.
fn long(d: &Path) -> String {
    let at = |f: &str| d.join(f).display().to_string();
    format!(
        "await sh('test -e {once} && exit; touch {once}; sleep 60 & echo $! > {pid}.tmp; mv {pid}.tmp {pid}; wait');\nreport({{ status: 'done', summary: 'sorted' }});",
        once = at("once"),
        pid = at("pid")
    )
}

pub(super) fn until(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !ready() {
        assert!(Instant::now() < deadline, "not in 60s: {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn gone(pid: &Path) -> bool {
    let id = std::fs::read_to_string(pid).unwrap();
    let state = std::fs::read_to_string(format!("/proc/{}/stat", id.trim()));
    state.map_or(true, |s| s.contains(") Z"))
}

pub(super) fn status(d: &Path, task: i64) -> TaskStatus {
    ledger(d).task(TaskId(task)).unwrap().status
}

#[test]
fn work_is_stopped_with_everything_it_started_and_not_taken_up_again() {
    let dir = world(&[]);
    let d = dir.path();
    let model = turns(d, "crew.json", json!([{ "run": [long(d)] }]));
    let mut helm = helm(d, Some(model), Mode::Pilot);
    assert!(helm.submit("/stop task/2").is_err(), "nothing yet");
    helm.submit("/task Sort the notes").unwrap();
    until("the command runs", || d.join("pid").exists());
    assert_eq!(
        held(&d.join("ledger.db"), &TaskId(2)).as_deref(),
        Some("this theseus")
    );

    let said = helm.submit("/stop task/2").unwrap();
    assert_eq!(
        said.en(),
        "Stopping “Sort the notes”. What it did so far stays."
    );
    quiet(&helm);
    assert!(gone(&d.join("pid")), "the grandchild went too");
    let l = ledger(d);
    // the conversation tells it, so nothing more is said
    let end = l.talk(TaskId(1)).unwrap().pop().unwrap();
    assert_eq!(
        (end.kind, end.text.as_deref()),
        (TalkKind::Ended, Some("stopped"))
    );
    assert!(l.is_stopped(TaskId(2)).unwrap());
    assert_eq!(status(d, 2), TaskStatus::Failed);
    let runs = l.runs_of(TaskId(2)).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].stop.as_ref().unwrap()["reason"], "aborted");

    let again = helm.submit("/stop 2").unwrap_err();
    assert_eq!(again.en(), "“Sort the notes” is stopped already");
    assert!(
        helm.submit("/resume")
            .unwrap()
            .en()
            .starts_with("Nothing was cut off")
    );
    assert!(
        helm.submit("/resume task/2")
            .unwrap_err()
            .en()
            .contains("has ended")
    );
    helm.submit("/dispatch").unwrap();
    assert!(news(&mut helm).unwrap().en().contains("No work is ready"));
    assert_eq!(ledger(d).runs_of(TaskId(2)).unwrap().len(), 1);
}

#[test]
fn work_that_waits_for_an_answer_is_stopped_and_its_question_closed() {
    let dir = world(&[]);
    let d = dir.path();
    let model = turns(
        d,
        "crew.json",
        json!([{ "run": ["await petition.ask({ question: 'Sort them?' });\nawait fs.write('never', 'x');"] }]),
    );
    let mut helm = helm(d, Some(model), Mode::Pilot);
    helm.submit("/task Sort the notes").unwrap();
    quiet(&helm);
    assert_eq!(
        helm.submit("/stop task/2").unwrap().en(),
        "“Sort the notes” is stopped."
    );
    let l = ledger(d);
    assert!(l.open_petitions().unwrap().is_empty());
    let asked = l.petition(PetitionId(1)).unwrap();
    assert_eq!(asked.answer.as_deref(), Some("stopped"));
    assert_eq!(status(d, 2), TaskStatus::Failed);
    assert!(l.open_runs().unwrap().is_empty() && l.resumable().unwrap().is_empty());
}

#[test]
fn stopping_a_task_stops_the_parts_nobody_was_sent_to_yet() {
    let dir = world(&[]);
    let d = dir.path();
    let model = turns(
        d,
        "crew.json",
        json!([{ "run": ["await thread.propose({ title: 'Sort the east shelf', role: 'crew' });\nreport({ status: 'done', summary: 'split' });"] }]),
    );
    let mut helm = helm(d, Some(model), Mode::Pilot);
    helm.submit("/task Sort the notes").unwrap();
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Active, "it waits for its part");
    let said = helm.submit("/stop task/2").unwrap();
    assert_eq!(
        said.en(),
        "“Sort the notes” is stopped. With it: “Sort the east shelf”."
    );
    assert_eq!(status(d, 3), TaskStatus::Blocked, "it never started");
    assert_eq!(status(d, 2), TaskStatus::Blocked, "its own part was done");
    helm.submit("/dispatch").unwrap();
    assert!(news(&mut helm).unwrap().en().contains("No work is ready"));
    assert!(ledger(d).runs_of(TaskId(3)).unwrap().is_empty());
}

#[test]
fn stop_all_stops_the_crews_of_a_dispatch_and_sends_nobody_after_them() {
    let sleeper = |d: &Path| {
        format!(
            "await sh('sleep 60 & echo $! > {}/pid-$$; wait');",
            d.display()
        )
    };
    let dir = world(&[("crew", &plays("sleeper.json"))]);
    let d = dir.path();
    turns(d, "sleeper.json", json!([{ "run": [sleeper(d)] }]));
    let parent = turns(
        d,
        "parent.json",
        json!([{ "run": ["for (const t of ['one', 'two', 'three']) await thread.propose({ title: `Shelf ${t}`, role: 'crew' });\nreport({ status: 'done', summary: 'split' });"] }]),
    );
    let mut helm = helm(d, Some(parent), Mode::Auto);
    assert_eq!(
        helm.submit("/stop all").unwrap_err().en(),
        "nothing has been started here yet; tell me what you want done"
    );
    helm.submit("/task Sort the notes").unwrap();
    quiet(&helm);
    assert_eq!(
        helm.submit("/stop all").unwrap().en(),
        "No work is under way."
    );
    helm.submit("/dispatch").unwrap();
    let pids = || -> Vec<PathBuf> {
        std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("pid-"))
            .filter(|p| std::fs::read_to_string(p).is_ok_and(|s| s.ends_with('\n')))
            .collect()
    };
    until("two crews work, as many as may", || pids().len() == 2);
    let said = helm.submit("/stop all").unwrap();
    assert_eq!(
        said.en(),
        "Stopping “Shelf one” and “Shelf two”. What was done so far stays. “Shelf three” had not started: it waits until you start it."
    );
    news(&mut helm).unwrap();
    quiet(&helm);
    assert_eq!(pids().len(), 2, "the third never set out");
    assert!(pids().iter().all(|p| gone(p)));
    for task in 3..=4 {
        assert_eq!(status(d, task), TaskStatus::Failed);
    }
    assert_eq!(status(d, 5), TaskStatus::Proposed, "it waits for a word");
    assert_eq!(ledger(d).dispatches(TaskId(5)).unwrap(), []);
    assert!(ledger(d).open_runs().unwrap().is_empty());
}

/// A Task whose crew is gone with its run open, as a killed process leaves it.
pub(super) fn wreck(d: &Path, model: &str) {
    let l = ledger(d);
    let task = l
        .create_task(&NewTask {
            title: "Sort the notes".into(),
            serves: "world.md".into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    l.create_run(&NewRun {
        task,
        origin: Origin::Waking,
        role: "crew".into(),
        model: model.into(),
        plank_set: PlankSet::default(),
        world: Some(d.join("world").display().to_string()),
    })
    .unwrap();
}

/// Dispatch.tla `Crash`: the process is gone, the word that started the work stands.
#[test]
fn cut_off_work_goes_on_when_the_bridge_opens_whatever_the_mode() {
    for mode in [Mode::Ask, Mode::Pilot, Mode::Yolo] {
        let dir = world(&[]);
        let d = dir.path();
        let model = turns(
            d,
            "crew.json",
            json!([{ "run": ["report({ status: 'done', summary: 'sorted' });"] }]),
        );
        wreck(d, &model);
        let db = d.join("ledger.db");

        // another live process has it: hands off, and nothing to say
        let theirs = Hold::take(&db, &TaskId(1)).unwrap().unwrap();
        let mut second = helm(d, None, mode).take_up();
        thread::sleep(Duration::from_millis(100));
        assert_eq!((second.at_sea(), second.news()), (0, vec![]), "{mode}");
        let nothing = second.submit("/resume").unwrap();
        assert!(
            nothing.en().starts_with("Nothing was cut off"),
            "{nothing:?}"
        );
        let why = second.submit("/resume task/1").unwrap_err();
        assert!(why.en().contains("is under way already"), "{why:?}");
        drop((theirs, second));

        let mut helm = helm(d, None, mode).take_up();
        assert_eq!(
            news(&mut helm).unwrap().en(),
            "“Sort the notes” was cut off when Theseus last closed. It goes on from where it stopped."
        );
        let home = news(&mut helm).unwrap();
        assert!(home.en().contains("is done: sorted"), "{home:?}");
        quiet(&helm);
        assert_eq!(helm.news(), [], "said once");
        assert_eq!(status(d, 1), TaskStatus::Done);
        let runs = ledger(d).runs_of(TaskId(1)).unwrap();
        assert_eq!(runs.len(), 1, "the same run");
    }
}

/// The process died after the crew's report and before the Task said so.
#[test]
fn work_that_had_ended_when_the_process_died_is_not_stopped_and_says_so_on_opening() {
    let dir = world(&[]);
    let d = dir.path();
    wreck(d, "deep");
    let l = ledger(d);
    let run = l.open_runs().unwrap()[0];
    let report = json!({ "report": { "status": "done", "summary": "sorted" } });
    let end = json!({ "reason": "concluded", "call": "c", "value": report });
    l.append_session(run, &[(EntryKind::End, end)]).unwrap();
    let mut first = helm(d, None, Mode::Pilot);
    assert_eq!(status(d, 1), TaskStatus::Active);
    let why = first.submit("/stop task/1").unwrap_err();
    assert_eq!(why.en(), "“Sort the notes” has ended already");
    assert!(!l.is_stopped(TaskId(1)).unwrap());
    let _opened = helm(d, None, Mode::Pilot).take_up();
    assert_eq!(status(d, 1), TaskStatus::Done);
}

/// `/stop` reaches a crew in another process by the ledger alone, and what that process leaves
/// open is seen to its end by the next one.
#[test]
fn a_stop_reaches_another_process_and_is_seen_to_its_end() {
    let dir = world(&[]);
    let d = dir.path();
    let model = turns(d, "crew.json", json!([{ "run": [long(d)] }]));
    wreck(d, &model);
    let mut theirs = helm(d, Some(model), Mode::Pilot).take_up();
    until("the command runs", || d.join("pid").exists());
    let mut ours = helm(d, None, Mode::Pilot);
    let listed = ours.submit("/stop").unwrap_err();
    assert_eq!(
        listed.en(),
        "I am not answering anything now. /stop task/1 stops “Sort the notes”."
    );
    let said = ours.submit("/stop task/1").unwrap();
    assert_eq!(
        said.en(),
        "Stopping “Sort the notes”. What it did so far stays."
    );
    until("their crew heard it", || status(d, 1) == TaskStatus::Failed);
    quiet(&theirs);
    assert!(gone(&d.join("pid")));
    assert!(theirs.news().iter().all(Result::is_ok));

    wreck(d, "deep");
    let hold = Hold::take(&d.join("ledger.db"), &TaskId(2))
        .unwrap()
        .unwrap();
    ours.submit("/stop task/2").unwrap();
    assert_eq!(status(d, 2), TaskStatus::Active, "their crew is not back");
    drop(hold); // it died instead
    let mut next = helm(d, None, Mode::Pilot).take_up();
    assert_eq!(status(d, 2), TaskStatus::Failed);
    assert_eq!((next.at_sea(), next.news()), (0, vec![]));
}

#[test]
fn stopped_work_is_told_in_the_conversation_and_can_be_tried_again_once() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    turns(
        d,
        "voice.json",
        json!([
            { "run": ["await thread.propose({ title: 'Sort the notes', role: 'crew' });"] },
            { "text": "I offer to sort them." }
        ]),
    );
    turns(d, "crew.json", json!([{ "run": [long(d)] }]));
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("Sort my notes").unwrap();
    quiet(&helm);
    let offered = TaskId(2);
    helm.decide(offered, true, false).unwrap();
    until("the command runs", || d.join("pid").exists());
    helm.submit("/stop task/2").unwrap();
    quiet(&helm);
    assert!(gone(&d.join("pid")));
    let talk = |d: &Path| {
        let l = ledger(d);
        let id = l.conversation().unwrap().unwrap();
        l.talk(id).unwrap()
    };
    let end = talk(d).pop().unwrap();
    assert_eq!(
        (end.kind, end.text.as_deref(), end.offer),
        (TalkKind::Ended, Some("stopped"), Some(offered))
    );

    assert_eq!(helm.submit("/again task/2").unwrap().en(), "");
    quiet(&helm);
    let l = ledger(d);
    assert_eq!(l.tries(TaskId(3)).unwrap(), Some(offered));
    assert_eq!(status(d, 3), TaskStatus::Done);
    assert_eq!(status(d, 2), TaskStatus::Failed, "what ended stays so");
    let end = talk(d).pop().unwrap();
    assert_eq!(
        (end.text.as_deref(), end.offer),
        (Some("done"), Some(TaskId(3)))
    );
    assert!(helm.submit("/again task/2").is_err(), "once");
}

#[test]
fn budget_and_crew_answer_before_anything_is_started_and_write_nothing() {
    let dir = world(&[("crew", &plays("crew.json"))]);
    let d = dir.path();
    let mut helm = helm(d, None, Mode::Pilot).limits(Ok(Limits {
        budgets: Default::default(),
        source: Found::In(vec!["config.toml".into()]),
        dream: Default::default(),
    }));
    let said = helm.submit("/budget").unwrap();
    assert!(
        said.en().starts_with("Spent today: nothing\n")
            && said.en().contains("  a day: no limit\n"),
        "{said:?}"
    );
    assert!(
        said.en().lines().all(|l| l.chars().count() <= 60),
        "{said:?}"
    );
    let all = helm.submit("/crew").unwrap();
    assert!(
        all.en().contains("scout · ") && all.en().contains("mock:crew.json"),
        "{all:?}"
    );
    assert!(
        all.en()
            .contains("  may read files, change files, run commands, ask you")
            || all
                .en()
                .contains("may read files, change files, run commands"),
        "{all:?}"
    );
    let one = helm.submit("/crew scout").unwrap();
    assert!(
        one.en().starts_with("scout · ") && !one.en().contains("shipwright"),
        "{one:?}"
    );
    assert!(helm.submit("/crew nobody").is_err());
    assert!(!d.join("ledger.db").exists(), "looking creates no ledger");
}

/// Whichever was changed last holds: what was picked here, or the configuration.
#[test]
fn the_limit_of_a_day_is_picked_here_and_outlives_the_bridge() {
    let dir = world(&[("theseus", &plays("voice.json"))]);
    let d = dir.path();
    let offer = "return await bridge.offer({ do: 'budget.day', with: 2 });";
    turns(
        d,
        "voice.json",
        json!([{ "run": [offer] }, { "text": "Pick it." }]),
    );
    let config = Config::alone(d.join("config.toml"));
    let write = |tokens: u64| {
        let text = format!("[budget]\ndaily = {{ tokens = {tokens} }}\n");
        std::fs::write(&config.path, text).unwrap();
    };
    write(9_000);
    let mut helm = helm(d, None, Mode::Yolo).limits(Limits::read(&config).map_err(Wrong::from));
    helm.submit("dont spend more than 2 dollars a day").unwrap();
    quiet(&helm);
    let l = ledger(d);
    budget::apply(&l, &config).unwrap();
    let day = || l.budgets().unwrap().daily;
    assert_eq!(
        (day().cost, day().tokens),
        (None, Some(9_000)),
        "yolo picks nothing"
    );
    let card = card(&l);
    assert_eq!(card.options[0].says.en(), "Spend at most $2.00 a day");
    // the same clock as the line on top of the screen
    let until = format!("until {}, when", theseus_host::bridge::day_begins());
    let note = &card.options[0].note;
    assert!(
        note.en().contains(&until) && !note.en().contains("UTC"),
        "{note:?}"
    );
    helm.choose(card.id, Some(0)).unwrap();
    assert_eq!((day().cost, day().tokens), (Some(2.0), Some(9_000)));
    assert_eq!(helm.moot("/budget day 2").unwrap().en(), "it is so already");
    let said = helm.submit("/budget").unwrap();
    assert!(
        said.en().contains("a day: 9,000 tokens or $2.00\n")
            && said.en().contains("You set the limit"),
        "{said:?}"
    );
    // the next start reads the same configuration again
    budget::apply(&l, &config).unwrap();
    assert_eq!(day().cost, Some(2.0));
    write(5_000);
    budget::apply(&l, &config).unwrap();
    assert_eq!((day().cost, day().tokens), (None, Some(5_000)));
    helm.submit("/budget day $3.5").unwrap();
    assert_eq!(day().cost, Some(3.5));
    helm.submit("/budget day none").unwrap();
    assert_eq!((day().cost, day().tokens), (None, Some(5_000)));
    for line in ["/budget day lots", "/budget day -1", "/budget day 0"] {
        assert!(helm.submit(line).is_err(), "{line}");
    }
}

/// In a talk a word of the title sends nobody: without a role the work goes to the one who builds.
#[test]
fn offered_work_goes_to_the_builder_unless_it_names_a_role() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("shipwright", &plays("crew.json")),
    ]);
    let d = dir.path();
    let offer = "await thread.propose({ title: 'A report of each kind', brief: { said: ['the report'] } });";
    turns(
        d,
        "voice.json",
        json!([{ "run": [offer] }, { "text": "Here." }]),
    );
    turns(
        d,
        "crew.json",
        json!([{ "run": ["report({ status: 'done', summary: 'x' });"] }]),
    );
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("the report. and dont ask so much jeez")
        .unwrap();
    quiet(&helm);
    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    let l = ledger(d);
    assert_eq!(l.runs_of(TaskId(2)).unwrap()[0].role, "shipwright");
}

/// Conversation.tla NoStartAfterStop, Dispatch.tla NoSailAfterStop with a standing order in force:
/// the sovereign picks "Stop it" on a card, and neither yolo nor a dispatch starts it again.
#[test]
fn what_is_stopped_from_a_card_stays_stopped_in_yolo() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    let offer = |act: &str| json!({ "run": [format!("return await bridge.offer({act});")] });
    let said = json!({ "text": "Pick it if you want it." });
    turns(
        d,
        "voice.json",
        json!([
            { "run": ["await thread.propose({ title: 'Sort the notes', role: 'crew' });"] },
            { "text": "On it." },
            offer("{ do: 'stop', with: 'task/2' }"),
            said,
            offer("{ do: 'again', with: 'task/2' }"),
            said,
            offer("{ do: 'stop.all' }"),
            said
        ]),
    );
    turns(d, "crew.json", json!([{ "run": [long(d)] }]));
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("/autonomy yolo").unwrap();
    helm.submit("Sort my notes").unwrap();
    until("yolo started it", || d.join("pid").exists());
    let answered = |helm: &Helm| until("answered", || !lock(&helm.ctx.voice).answering);
    answered(&helm);
    helm.submit("Stop that work").unwrap();
    answered(&helm);
    let l = ledger(d);
    let stop = card(&l);
    assert_eq!(stop.options[0].says.en(), "Stop “Sort the notes”");
    assert_eq!(status(d, 2), TaskStatus::Active, "yolo picks nothing");
    assert!(!gone(&d.join("pid")));
    assert_eq!(helm.moot("/stop task/2"), None);

    helm.choose(stop.id, Some(0)).unwrap();
    quiet(&helm);
    assert!(gone(&d.join("pid")));
    assert_eq!(status(d, 2), TaskStatus::Failed);
    assert_eq!(
        helm.moot("/stop task/2").unwrap().en(),
        "it is stopped already"
    );
    assert_eq!(
        helm.moot("/stop all"),
        None,
        "yolo would start what is offered next"
    );
    assert_eq!(helm.moot("/resume").unwrap().en(), "nothing was cut off");

    // whatever wakes yolo or a dispatcher now finds nothing to start
    helm.ctx.yolo(true);
    helm.submit("/dispatch").unwrap();
    quiet(&helm);
    helm.set_mode(Mode::Ask, "Shift+Tab").unwrap();
    helm.set_mode(Mode::Yolo, "Shift+Tab").unwrap();
    thread::sleep(Duration::from_millis(2500));
    quiet(&helm);
    assert_eq!(l.runs_of(TaskId(2)).unwrap().len(), 1);

    helm.submit("Try it again after all").unwrap();
    quiet(&helm);
    helm.choose(card(&l).id, Some(0)).unwrap();
    quiet(&helm);
    assert_eq!(status(d, 3), TaskStatus::Done);
    assert_eq!(
        helm.moot("/again task/2").unwrap().en(),
        "it was tried again already"
    );
}

/// "Stop everything" in yolo: the next ready work must not go out as soon as this has stopped.
#[test]
fn stopping_all_work_in_yolo_leaves_yolo() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    turns(
        d,
        "voice.json",
        json!([
            { "run": ["await thread.propose({ title: 'Sort the notes', role: 'crew' });"] },
            { "text": "On it." }
        ]),
    );
    turns(d, "crew.json", json!([{ "run": [long(d)] }]));
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("/autonomy yolo").unwrap();
    helm.submit("Sort my notes").unwrap();
    until("yolo started it", || d.join("pid").exists());
    let l = ledger(d);
    let order = helm.ctx.orders.autonomy.order().unwrap();
    let said = helm.submit("/stop all").unwrap();
    assert_eq!(
        said.en(),
        "Stopping “Sort the notes”. What was done so far stays. This is pilot mode now, so that nothing I offer starts by itself."
    );
    quiet(&helm);
    assert!(gone(&d.join("pid")));
    assert_eq!(helm.mode(), Some(Mode::Pilot));
    assert!(!l.in_force(order).unwrap());
    let set = l.mode_changes().unwrap().pop().unwrap();
    assert_eq!((set.mode, set.how.as_str()), (Mode::Pilot, "/stop all"));
}

/// Work ordered with `/task` stands in the talk like offered work, so it can be tried again there.
#[test]
fn work_ordered_outright_can_be_tried_again() {
    let dir = world(&[]);
    let d = dir.path();
    let model = turns(
        d,
        "crew.json",
        json!([{ "run": ["report({ status: 'failed', summary: 'no notes here' });"] }]),
    );
    let mut helm = helm(d, Some(model), Mode::Pilot);
    helm.submit("/task Sort the notes").unwrap();
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Failed);
    assert_eq!(helm.moot("/again task/2"), None);

    turns(
        d,
        "crew.json",
        json!([{ "run": ["report({ status: 'done', summary: 'sorted' });"] }]),
    );
    helm.submit("/again task/2").unwrap();
    quiet(&helm);
    let l = ledger(d);
    assert_eq!(status(d, 3), TaskStatus::Done);
    assert_eq!(l.tries(TaskId(3)).unwrap(), Some(TaskId(2)));
    assert_eq!(l.task(TaskId(3)).unwrap().title, "Sort the notes");
    assert!(helm.submit("/again task/2").is_err(), "once");
}

/// Esc in yolo: what the stopped answer had offered already waits for the sovereign.
#[test]
fn yolo_does_not_start_what_a_stopped_answer_offered() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    let offer = "await thread.propose({ title: 'Sort the notes', role: 'crew' });";
    turns(
        d,
        "voice.json",
        json!([{ "run": [offer, "for (;;) {}"] }, { "text": "On it." }]),
    );
    turns(
        d,
        "crew.json",
        json!([{ "run": ["report({ status: 'done', summary: 'sorted' });"] }]),
    );
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("/autonomy yolo").unwrap();
    helm.submit("Sort my notes").unwrap();
    until("it offered", || ledger(d).task(TaskId(2)).is_ok());
    // whatever wakes yolo while the answer goes on: it can still be stopped
    helm.ctx.yolo(true);
    assert_eq!(status(d, 2), TaskStatus::Proposed);
    assert!(helm.hush());
    quiet(&helm);
    helm.ctx.yolo(true);
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Proposed);

    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Done, "their own start counts");
}

/// A script that leaves its Task's name in `out/` and works until there is a file `go`.
pub(super) fn until_go(d: &Path) -> String {
    let d = d.display();
    format!(
        "const t = await thread.task();\nawait sh(`mkdir -p {d}/out; touch {d}/out/${{t.id.split('/')[1]}}; while ! test -e {d}/go; do sleep 0.05; done`);\nreport({{ status: 'done', summary: 'sorted' }});"
    )
}

/// The Tasks whose crews have set out.
fn out(d: &Path) -> Vec<i64> {
    let Ok(dir) = std::fs::read_dir(d.join("out")) else {
        return Vec::new();
    };
    let name = |e: std::io::Result<std::fs::DirEntry>| e.unwrap().file_name();
    let mut all: Vec<i64> = dir
        .map(|e| name(e).to_str().unwrap().parse().unwrap())
        .collect();
    all.sort();
    all
}

/// task/1 is done with its own part and was split into `n` parts that are ready.
fn split(d: &Path, n: usize) {
    turns(d, "crew.json", json!([{ "run": [until_go(d)] }]));
    let l = ledger(d);
    let task = |title: String, status, parent| {
        let task = NewTask {
            title,
            serves: "world.md".into(),
            status,
            parent,
            created_by: None,
        };
        let orders = Orders {
            role: Some("crew".into()),
            ..Orders::default()
        };
        l.create_task_with(&task, &orders).unwrap()
    };
    let whole = task("Sort the notes".into(), TaskStatus::Active, None);
    let run = l.create_run(&run(d, whole)).unwrap();
    let report = json!({ "report": { "status": "done", "summary": "split" } });
    let end = json!({ "reason": "concluded", "call": "c", "value": report });
    l.append_session(run, &[(EntryKind::End, end)]).unwrap();
    for i in 0..n {
        task(format!("Shelf {i}"), TaskStatus::Proposed, Some(whole));
    }
}

/// A run of `task` as the crew would begin it.
fn run(d: &Path, task: TaskId) -> NewRun {
    NewRun {
        task,
        origin: Origin::Waking,
        role: "crew".into(),
        model: format!("mock:{}", d.join("mocks/crew.json").display()),
        plank_set: PlankSet::default(),
        world: Some(d.join("world").display().to_string()),
    }
}

/// Dispatch.tla TaskDecided: a Task is sent out only when a crew can take it at once, so whoever
/// leaves yolo finds nothing queued behind the crews that are out.
#[test]
fn leaving_yolo_sends_nobody_after_the_crews_that_are_out() {
    let dir = world(&[("crew", &plays("crew.json"))]);
    let d = dir.path();
    split(d, 6);
    let mut helm = helm(d, None, Mode::Pilot);
    helm.set_mode(Mode::Yolo, "Shift+Tab").unwrap();
    until("two crews are out, as many as may", || out(d).len() == 2);
    thread::sleep(Duration::from_millis(300));
    let l = ledger(d);
    assert_eq!(l.tasks(TaskStatus::Active).unwrap().len(), 3, "nobody else");
    helm.set_mode(Mode::Ask, "Shift+Tab").unwrap();
    std::fs::write(d.join("go"), "").unwrap();
    quiet(&helm);
    thread::sleep(Duration::from_millis(500));
    quiet(&helm);
    assert_eq!(out(d).len(), 2);
    let waiting = l.tasks(TaskStatus::Proposed).unwrap();
    assert_eq!(waiting.len(), 4);
    for t in waiting {
        assert_eq!(l.dispatches(t.id).unwrap(), [], "{} is not decided", t.id);
    }

    // and in yolo again the others follow, two at a time
    helm.set_mode(Mode::Yolo, "Shift+Tab").unwrap();
    until("all are done", || status(d, 1) == TaskStatus::Done);
    quiet(&helm);
}

/// Three crews of a dispatch were at sea when the process was killed, and one part was not decided
/// yet. `by`: the standing order that had sent them.
fn cut_off_dispatch(d: &Path, by: Option<theseus_host::ledger::ModeChangeId>) {
    let l = ledger(d);
    // 2 and 3 were being worked on, and 4 had just been decided
    for task in [2, 3, 4].map(TaskId) {
        l.record_dispatch(&NewDispatch {
            task,
            autonomy: Autonomy::L2,
            role: "crew".into(),
            rule: "task".into(),
            decision: DispatchDecision::Dispatched,
            reason: "because".into(),
            gate: None,
            standing: by,
            pick: None,
            word: by.is_none().then_some(0),
        })
        .unwrap();
        if task.0 < 4 {
            l.create_run(&run(d, task)).unwrap();
        }
    }
}

const THREE_CUT: &str = "“Shelf 0”, “Shelf 1” and “Shelf 2” were cut off when Theseus last closed. They go on from where they stopped.";

/// A dispatch the sovereign asked for goes on as one, under the mode in force now: the part it had
/// not decided is asked about in ask mode, and sent out in yolo.
#[test]
fn a_cut_off_dispatch_goes_on_with_what_waited_for_it() {
    for mode in [Mode::Ask, Mode::Yolo] {
        let dir = world(&[("crew", &plays("crew.json"))]);
        let d = dir.path();
        split(d, 4);
        cut_off_dispatch(d, None);
        let mut helm = helm(d, None, mode).take_up();
        until("two crews are out, as many as may", || out(d).len() == 2);
        thread::sleep(Duration::from_millis(300));
        assert_eq!(out(d).len(), 2, "{mode}");
        std::fs::write(d.join("go"), "").unwrap();
        until("they are back", || {
            (2..=4).all(|t| status(d, t) == TaskStatus::Done)
        });
        let heard: Vec<Phrase> = helm.news().into_iter().map(Result::unwrap).collect();
        assert!(heard.iter().any(|n| n.en() == THREE_CUT), "{heard:?}");
        if mode == Mode::Ask {
            quiet(&helm);
            assert_eq!(out(d), [2, 3, 4]);
            let l = ledger(d);
            assert_eq!(l.open_petitions().unwrap().len(), 1);
            helm.answer_petition(PetitionId(1), "approve").unwrap();
        }
        until("all are done", || status(d, 1) == TaskStatus::Done);
        quiet(&helm);
        assert_eq!(out(d), [2, 3, 4, 5]);
    }
}

/// What yolo had sent goes on after it is left, and nobody follows them.
#[test]
fn what_a_standing_order_sent_goes_on_without_it_and_no_more() {
    let dir = world(&[("crew", &plays("crew.json"))]);
    let d = dir.path();
    split(d, 4);
    let yolo = Standing::new(Mode::Yolo, Some("--autonomy yolo".into()));
    yolo.record(&d.join("ledger.db")).unwrap();
    cut_off_dispatch(d, yolo.order());
    let mut helm = helm(d, None, Mode::Pilot).take_up();
    assert_eq!(news(&mut helm).unwrap().en(), THREE_CUT);
    until("two crews are out, as many as may", || out(d).len() == 2);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(out(d).len(), 2);
    let waits = helm.refused();
    let why = "it goes on when another crew is back";
    let waits: Vec<Phrase> = waits.into_values().collect();
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0].en(), why);
    let third = TaskId([2, 3, 4].into_iter().find(|t| !out(d).contains(t)).unwrap());
    let twice = helm.submit(&format!("/resume {third}")).unwrap_err();
    assert!(
        twice.en().ends_with("goes on when another crew is back"),
        "{twice:?}"
    );
    std::fs::write(d.join("go"), "").unwrap();
    quiet(&helm);
    assert_eq!(out(d), [2, 3, 4]);
    assert_eq!(status(d, 5), TaskStatus::Proposed);
    assert_eq!(ledger(d).dispatches(TaskId(5)).unwrap(), []);
}

/// What yolo starts of the talk counts against/// What yolo starts of the talk counts against the same `--max` as what it dispatches.
#[test]
fn yolo_starts_no_more_offers_than_may_be_out() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    turns(d, "crew.json", json!([{ "run": [until_go(d)] }]));
    let offers = "for (const n of [1, 2, 3, 4, 5, 6]) await thread.propose({ title: `Shelf ${n}`, role: 'crew' });";
    turns(
        d,
        "voice.json",
        json!([{ "run": [offers] }, { "text": "On it." }, { "text": "Well." }]),
    );
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("/autonomy yolo").unwrap();
    helm.submit("Sort my notes").unwrap();
    until("two crews are out, as many as may", || out(d).len() == 2);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(out(d).len(), 2);
    let l = ledger(d);
    assert_eq!(l.tasks(TaskStatus::Proposed).unwrap().len(), 4);

    // left while they are out: the others wait for a pick again
    helm.set_mode(Mode::Ask, "Shift+Tab").unwrap();
    std::fs::write(d.join("go"), "").unwrap();
    quiet(&helm);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(out(d).len(), 2);
    // a pick starts one, whatever yolo may
    let next = l.tasks(TaskStatus::Proposed).unwrap()[0].id;
    helm.decide(next, true, false).unwrap();
    quiet(&helm);
    assert_eq!(out(d).len(), 3);
}

/// The same, and they all get their turn while it stays yolo.
#[test]
fn offers_that_wait_for_a_crew_to_come_back_go_out_then() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    turns(d, "crew.json", json!([{ "run": [until_go(d)] }]));
    let offers = "for (const n of [1, 2, 3, 4, 5]) await thread.propose({ title: `Shelf ${n}`, role: 'crew' });";
    turns(
        d,
        "voice.json",
        json!([{ "run": [offers] }, { "text": "On it." }]),
    );
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("/autonomy yolo").unwrap();
    helm.submit("Sort my notes").unwrap();
    until("two crews are out", || out(d).len() == 2);
    std::fs::write(d.join("go"), "").unwrap();
    let l = ledger(d);
    until("all are done", || {
        l.tasks(TaskStatus::Done).unwrap().len() == 5
    });
    quiet(&helm);
    let mut spans: Vec<(String, i32)> = Vec::new();
    for t in 2..=6 {
        let run = l.runs_of(TaskId(t)).unwrap().remove(0);
        spans.push((run.started_at, 1));
        spans.push((run.ended_at.unwrap(), -1));
    }
    spans.sort();
    let mut now = 0;
    for (_, step) in spans {
        now += step;
        assert!(now <= 2, "never more than --max");
    }
}

/// Two bridges on one ledger: yolo in one is no order to the other, whose sovereign is asked.
#[test]
fn yolo_starts_only_what_this_bridges_own_answers_offered() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    let offer = |title: &str| {
        let run = format!("await thread.propose({{ title: '{title}', role: 'crew' }});");
        json!({ "run": [run] })
    };
    let done = json!({ "text": "There it is." });
    turns(
        d,
        "voice.json",
        json!([
            offer("Sort the notes"),
            done,
            offer("Count the notes"),
            done
        ]),
    );
    let sorted = json!([{ "run": ["report({ status: 'done', summary: 'sorted' });"] }]);
    turns(d, "crew.json", sorted);
    let mut asks = helm(d, None, Mode::Ask);
    let mut yolo = helm(d, None, Mode::Pilot);
    let l = ledger(d);
    yolo.submit("/autonomy yolo").unwrap();
    let order = yolo.ctx.orders.autonomy.order();
    assert!(order.is_some(), "given before anything is offered");
    asks.submit("Sort my notes").unwrap();
    quiet(&asks);
    yolo.ctx.yolo(true);
    quiet(&yolo);
    assert_eq!(status(d, 2), TaskStatus::Proposed);

    yolo.submit("Count them too").unwrap();
    quiet(&yolo);
    assert_eq!(status(d, 3), TaskStatus::Done);
    assert_eq!(l.started(TaskId(3)).unwrap().unwrap().standing, order);
    assert_eq!(status(d, 2), TaskStatus::Proposed, "still the other's");
    // whichever window it is started from, by hand it starts
    yolo.decide(TaskId(2), true, false).unwrap();
    quiet(&yolo);
    assert_eq!(status(d, 2), TaskStatus::Done);
}

/// Yolo also looks for offers on threads that nobody waits for. Work it starts there counts as
/// under way from the moment that it has started, so nobody closes Theseus unwarned.
#[test]
fn work_that_yolo_starts_is_under_way_as_soon_as_it_has_started() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    let offer = "await thread.propose({ title: 'Sort the notes', role: 'crew' });";
    turns(
        d,
        "voice.json",
        json!([{ "run": [offer] }, { "text": "Here." }]),
    );
    turns(d, "crew.json", json!([{ "run": [until_go(d)] }]));
    let mut helm = helm_as(
        d,
        None,
        Standing::new(Mode::Yolo, Some("--autonomy".into())),
    );
    // the answer itself finds no seat, and leaves the offer to a later look
    let seats = [TaskId(90), TaskId(91)].map(|t| helm.ctx.setup.fleet.seat(t, 2).unwrap());
    helm.submit("Sort my notes").unwrap();
    until("it is offered and the answer is over", || {
        ledger(d).task(TaskId(2)).is_ok() && helm.at_sea() == 0
    });
    drop(seats);
    until("it has started", || status(d, 2) == TaskStatus::Active);
    assert!(helm.at_sea() > 0);
    std::fs::write(d.join("go"), "").unwrap();
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Done);
}

/// What yolo starts by itself counts as at sea from before it is on record: whoever quits then is
/// told that work pauses.
#[test]
fn work_yolo_starts_is_at_sea_before_it_is_under_way() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    let offer = "await thread.propose({ title: 'Sort the notes', role: 'crew' });";
    let answer = json!([{ "run": [offer] }, { "text": "There it is." }]);
    turns(d, "voice.json", answer);
    let sorted = json!([{ "run": ["report({ status: 'done', summary: 'sorted' });"] }]);
    turns(d, "crew.json", sorted);
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("/autonomy yolo").unwrap();
    // the answer leaves the offer to whoever has its seat
    let seat = helm.ctx.setup.fleet.seat(TaskId(2), 4).ok().unwrap();
    helm.submit("Sort my notes").unwrap();
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Proposed);

    // a crew's model is read before the start is recorded: from a pipe, that lasts until we write
    let (script, pipe) = (d.join("mocks/crew.json"), d.join("mocks/pipe"));
    let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    let turns = std::fs::read(&script).unwrap();
    std::fs::rename(&script, d.join("mocks/whole.json")).unwrap();
    std::fs::rename(&pipe, &script).unwrap();
    drop(seat);
    let ctx = helm.ctx.clone();
    let starts = thread::spawn(move || ctx.yolo(true));
    let (opened, reads) = std::sync::mpsc::channel();
    let path = script.clone();
    thread::spawn(move || opened.send(File::options().write(true).open(path)));
    let mut pipe = reads
        .recv_timeout(Duration::from_secs(60))
        .unwrap()
        .unwrap();
    let (at_sea, stands) = (helm.at_sea(), status(d, 2));
    std::fs::rename(d.join("mocks/whole.json"), &script).unwrap();
    pipe.write_all(&turns).unwrap();
    drop(pipe);
    starts.join().unwrap();
    assert_eq!((at_sea, stands), (1, TaskStatus::Proposed));
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Done);
}
