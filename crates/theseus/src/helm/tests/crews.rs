//! Stopping work, going on with it and trying it again, from the bridge.

use std::path::PathBuf;

use theseus_host::ledger::{
    Autonomy, DispatchDecision, EntryKind, Hold, NewDispatch, NewRun, NewTask, Orders, PlankSet,
    RunStatus, TalkKind, held,
};

use super::*;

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
    assert_eq!(said, "Stopping “Sort the notes”. What it did so far stays.");
    quiet(&helm);
    assert!(gone(&d.join("pid")), "the grandchild went too");
    let l = ledger(d);
    // the conversation tells it, so nothing more is said
    let end = l.talk(TaskId(1)).unwrap().pop().unwrap();
    assert_eq!(
        (end.kind, end.text.as_deref()),
        (TalkKind::Ended, Some("stopped"))
    );
    assert!(l.stopped(TaskId(2)).unwrap().is_some());
    assert_eq!(status(d, 2), TaskStatus::Blocked);
    let runs = l.runs_of(TaskId(2)).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].stop.as_ref().unwrap()["reason"], "aborted");

    let again = helm.submit("/stop 2").unwrap_err();
    assert_eq!(again, "“Sort the notes” is stopped already");
    assert!(
        helm.submit("/resume")
            .unwrap()
            .starts_with("Nothing was cut off")
    );
    assert!(
        helm.submit("/resume task/2")
            .unwrap_err()
            .contains("has ended")
    );
    helm.submit("/dispatch").unwrap();
    assert!(news(&mut helm).unwrap().contains("No work is ready"));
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
        helm.submit("/stop task/2").unwrap(),
        "“Sort the notes” is stopped."
    );
    let l = ledger(d);
    assert!(l.open_petitions().unwrap().is_empty());
    let asked = l.petition(PetitionId(1)).unwrap();
    assert_eq!(asked.answer.as_deref(), Some("stopped"));
    assert_eq!(status(d, 2), TaskStatus::Blocked);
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
        said,
        "“Sort the notes” is stopped. With it: “Sort the east shelf”."
    );
    assert_eq!(status(d, 3), TaskStatus::Blocked);
    assert_eq!(status(d, 2), TaskStatus::Blocked);
    helm.submit("/dispatch").unwrap();
    assert!(news(&mut helm).unwrap().contains("No work is ready"));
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
        helm.submit("/stop all").unwrap_err(),
        "nothing has been started here yet; tell me what you want done"
    );
    helm.submit("/task Sort the notes").unwrap();
    quiet(&helm);
    assert_eq!(
        helm.submit("/stop all").unwrap(),
        "No work is under way here."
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
        said,
        "Stopping “Shelf one” and “Shelf two”. What was done so far stays."
    );
    news(&mut helm).unwrap();
    quiet(&helm);
    assert_eq!(pids().len(), 2, "the third never set out");
    assert!(pids().iter().all(|p| gone(p)));
    for task in 3..=4 {
        assert_eq!(status(d, task), TaskStatus::Blocked);
    }
    assert_eq!(status(d, 5), TaskStatus::Proposed, "it waits for a word");
    assert_eq!(ledger(d).dispatches(TaskId(5)).unwrap(), []);
    assert!(ledger(d).open_runs().unwrap().is_empty());
}

/// A Task whose crew is gone with its run open, as a killed process leaves it.
fn wreck(d: &Path, model: &str) {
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

#[test]
fn what_was_cut_off_is_said_once_and_goes_on_when_told_to() {
    let dir = world(&[]);
    let d = dir.path();
    let model = turns(
        d,
        "crew.json",
        json!([{ "run": ["report({ status: 'done', summary: 'sorted' });"] }]),
    );
    wreck(d, &model);
    let mut helm = helm(d, None, Mode::Pilot).take_up();
    assert_eq!(
        news(&mut helm).unwrap(),
        "“Sort the notes” was cut off when Theseus last closed. /resume goes on with it."
    );
    thread::sleep(Duration::from_millis(300));
    assert!(helm.news().is_empty(), "said once");
    assert_eq!(helm.at_sea(), 0, "nothing is started by opening");
    assert_eq!(
        ledger(d).runs_of(TaskId(1)).unwrap()[0].status,
        RunStatus::Running
    );

    // another live process has it: hands off
    let theirs = Hold::take(&d.join("ledger.db"), &TaskId(1))
        .unwrap()
        .unwrap();
    assert!(
        helm.submit("/resume")
            .unwrap()
            .starts_with("Nothing was cut off")
    );
    let why = helm.submit("/resume task/1").unwrap_err();
    assert!(why.contains("is under way already"), "{why}");
    let why = helm.submit("/stop task/1").unwrap_err();
    assert!(
        why.contains("is being worked on by") && why.ends_with("Stop it there"),
        "{why}"
    );
    assert!(ledger(d).stopped(TaskId(1)).unwrap().is_none());
    drop(theirs);

    assert_eq!(
        helm.submit("/resume").unwrap(),
        "Going on with “Sort the notes”."
    );
    let home = news(&mut helm).unwrap();
    assert!(home.contains("is done: sorted"), "{home}");
    assert_eq!(status(d, 1), TaskStatus::Done);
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
    helm.decide(offered, true).unwrap();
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

    assert_eq!(helm.submit("/again task/2").unwrap(), "");
    quiet(&helm);
    let l = ledger(d);
    assert_eq!(l.tries(TaskId(3)).unwrap(), Some(offered));
    assert_eq!(status(d, 3), TaskStatus::Done);
    assert_eq!(status(d, 2), TaskStatus::Blocked, "what ended stays so");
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
        source: "config.toml".into(),
        dream: Default::default(),
    }));
    let said = helm.submit("/budget").unwrap();
    assert!(
        said.starts_with("Spent today: nothing\n") && said.contains("  a day: none\n"),
        "{said}"
    );
    assert!(said.lines().all(|l| l.chars().count() <= 60), "{said}");
    let all = helm.submit("/crew").unwrap();
    assert!(
        all.contains("scout · ") && all.contains("mock:crew.json"),
        "{all}"
    );
    assert!(
        all.contains("  may read files, change files, run commands, ask you")
            || all.contains("may read files, change files, run commands"),
        "{all}"
    );
    let one = helm.submit("/crew scout").unwrap();
    assert!(
        one.starts_with("scout · ") && !one.contains("shipwright"),
        "{one}"
    );
    assert!(helm.submit("/crew nobody").is_err());
    assert!(!d.join("ledger.db").exists(), "looking creates no ledger");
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
    assert_eq!(stop.options[0].says, "Stop “Sort the notes”");
    assert_eq!(status(d, 2), TaskStatus::Active, "yolo picks nothing");
    assert!(!gone(&d.join("pid")));
    assert_eq!(helm.moot("/stop task/2"), None);

    helm.choose(stop.id, Some(0)).unwrap();
    quiet(&helm);
    assert!(gone(&d.join("pid")));
    assert_eq!(status(d, 2), TaskStatus::Blocked);
    assert_eq!(helm.moot("/stop task/2").unwrap(), "it is stopped already");
    assert_eq!(helm.moot("/stop all").unwrap(), "no work is under way");
    assert_eq!(helm.moot("/resume").unwrap(), "nothing was cut off");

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
        helm.moot("/again task/2").unwrap(),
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
        said,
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

    helm.decide(TaskId(2), true).unwrap();
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Done, "their own start counts");
}

/// A script that leaves its Task's name in `out/` and works until there is a file `go`.
fn until_go(d: &Path) -> String {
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
            after: Vec::new(),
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

/// Work that was cut off waits for the sovereign's word: a standing order is none, and neither is
/// an answer about other work.
#[test]
fn yolo_leaves_what_was_cut_off_alone() {
    let dir = world(&[("crew", &plays("crew.json"))]);
    let d = dir.path();
    split(d, 4);
    let l = ledger(d);
    // 2 and 3 were being worked on when their process was killed, and 4 had just been decided
    for task in [2, 3, 4].map(TaskId) {
        l.record_dispatch(&NewDispatch {
            task,
            autonomy: Autonomy::L2,
            role: "crew".into(),
            rule: "task".into(),
            decision: DispatchDecision::Dispatched,
            reason: "because".into(),
            gate: None,
            standing: None,
        })
        .unwrap();
        if task.0 < 4 {
            l.create_run(&run(d, task)).unwrap();
        }
    }
    std::fs::write(d.join("go"), "").unwrap();
    let yolo = Standing::new(Mode::Yolo, Some("--autonomy yolo".into()));
    yolo.record(&d.join("ledger.db")).unwrap();
    let mut helm = helm_as(d, None, yolo).take_up();
    until("the new one is done", || status(d, 5) == TaskStatus::Done);
    thread::sleep(Duration::from_millis(300));
    quiet(&helm);
    assert_eq!(out(d), [5]);
    let heard: Vec<String> = helm.news().into_iter().map(Result::unwrap).collect();
    assert!(
        heard.iter().any(|n| n.starts_with(
            "“Shelf 0”, “Shelf 1” and “Shelf 2” were cut off when Theseus last closed."
        )),
        "{heard:?}"
    );

    // the word for one of them is for that one
    helm.submit("/resume task/4").unwrap();
    until("it goes on", || status(d, 4) == TaskStatus::Done);
    quiet(&helm);
    assert_eq!(out(d), [4, 5]);
    helm.submit("/resume").unwrap();
    until("all are done", || status(d, 1) == TaskStatus::Done);
    quiet(&helm);
    assert_eq!(out(d), [2, 3, 4, 5]);
}

/// What yolo starts of the talk counts against the same `--max` as what it dispatches.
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
    helm.decide(next, true).unwrap();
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
    yolo.decide(TaskId(2), true).unwrap();
    quiet(&yolo);
    assert_eq!(status(d, 2), TaskStatus::Done);
}
