//! Work that a limit ended, and that goes on from there: a limit is only what the user set, and
//! what stopped at one that Theseus used to have is not lost.

use theseus_host::ledger::{EntryKind, NewRun, PlankSet, SessionEntry};

use super::crews::status;
use super::*;

/// The page of the crew in the World, which plays `file`; `turns`: the limit it sets.
fn page(turns: Option<u32>) -> String {
    let limit = turns.map_or_else(String::new, |n| format!("    turns: {n}\n"));
    format!(
        "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/crew.json\n    fallback: []\n{limit}---\n"
    )
}

/// A conversation that offered “Sort the notes” to that crew, which takes `steps` steps, each a
/// line in `done.txt`, and then reports.
fn offered(turns: Option<u32>, steps: usize) -> (tempfile::TempDir, Helm) {
    let dir = world(&[("theseus", &plays("voice.json")), ("crew", &page(turns))]);
    let d = dir.path();
    let offer = "await thread.propose({ title: 'Sort the notes', role: 'crew' });";
    let voice = json!([{ "run": [offer] }, { "text": "I offer to sort them." }]);
    super::turns(d, "voice.json", voice);
    crew(d, "first", steps);
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("Sort my notes").unwrap();
    quiet(&helm);
    (dir, helm)
}

fn crew(d: &Path, who: &str, steps: usize) {
    let file = d.join("done.txt").display().to_string();
    let step = |n| {
        let script = format!("await sh('echo {who} {n} >> {file}');");
        json!({ "text": format!("{who} did {n}."), "run": [script] })
    };
    let end = json!({ "run": ["report({ status: 'done', summary: 'sorted' });"] });
    let all: Vec<Value> = (1..=steps).map(step).chain([end]).collect();
    turns(d, "crew.json", json!(all));
}

fn lines(d: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(d.join("done.txt")).unwrap_or_default();
    text.lines().map(str::to_owned).collect()
}

/// The transcript of the last run of `task`, and where its own part begins.
fn transcript(d: &Path, task: i64) -> (Vec<SessionEntry>, usize) {
    let l = ledger(d);
    let run = l.runs_of(TaskId(task)).unwrap().pop().unwrap();
    let all = l.session(run.id).unwrap();
    let own = all.iter().position(|e| e.run == run.id).unwrap();
    (all, own)
}

/// What is said where the conversation does not show how `task` ended.
fn ended(d: &Path, task: i64) -> String {
    let l = ledger(d);
    let stop = l.runs_of(TaskId(task)).unwrap().pop().unwrap().stop;
    let exit = theseus_loop::Exit::Ended(serde_json::from_value(stop.unwrap()).unwrap());
    crate::words::ended(&l, TaskId(task), &exit)
        .unwrap_err()
        .why
        .en()
        .to_owned()
}

/// Whether the conversation offers to go on from where `task` ended.
fn cut_short(d: &Path, task: i64) -> bool {
    ledger(d).cut_short(TaskId(task)).unwrap().is_some()
}

#[test]
fn a_crew_without_a_limit_takes_as_many_turns_as_the_work_needs() {
    let (dir, mut helm) = offered(None, 120);
    let d = dir.path();
    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Done);
    assert_eq!(lines(d).len(), 120);
}

#[test]
fn a_limit_in_the_world_holds_and_the_work_goes_on_from_there_with_one_pick() {
    let (dir, mut helm) = offered(Some(3), 9);
    let d = dir.path();
    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    let said = ended(d, 2);
    let by = "it took all 3 turns that crew/crew.md in the World (`turns`) allows; raise that";
    assert!(said.contains(by), "{said}");
    let then = "What it did stays: /again task/2, or a word to Theseus, takes it up from there.";
    assert!(said.contains(then), "{said}");
    assert_eq!(status(d, 2), TaskStatus::Failed);
    assert_eq!(lines(d), ["first 1", "first 2", "first 3"]);
    assert!(cut_short(d, 2));

    // the limit still holds: three more, and nothing is done over
    crew(d, "second", 9);
    assert_eq!(helm.submit("/again task/2").unwrap().en(), "");
    quiet(&helm);
    assert_eq!(lines(d).len(), 6);
    assert_eq!(lines(d)[3], "second 1");
    let (all, own) = transcript(d, 3);
    assert_eq!(
        own,
        1 + 2 * 3,
        "the briefing and three steps of the crew before"
    );
    let briefing = all[own].body.to_string();
    assert!(
        briefing.contains("It goes on with the work of task/2")
            && !briefing.contains("It tries again"),
        "{briefing}"
    );
    let l = ledger(d);
    let run = l.runs_of(TaskId(3)).unwrap().pop().unwrap();
    assert_eq!(
        (run.retry_of, run.stop.unwrap()["turns"].as_u64()),
        (None, Some(3))
    );

    // without it the work gets done, on top of both
    write(d, "world/crew/crew.md", &page(None));
    crew(d, "third", 5);
    helm.submit("/again task/3").unwrap();
    quiet(&helm);
    assert_eq!(status(d, 4), TaskStatus::Done);
    assert_eq!(lines(d).len(), 11);
    let (all, own) = transcript(d, 4);
    assert_eq!(own, 2 * (1 + 2 * 3));
    let words: Vec<String> = all.iter().map(|e| e.body.to_string()).collect();
    assert!(words.iter().any(|w| w.contains("first did 1.")));
}

/// As the ledgers have it that were written when every role had a limit nobody had set.
#[test]
fn work_that_the_old_limit_ended_goes_on_from_where_it_stopped() {
    let (dir, mut helm) = offered(None, 2);
    let d = dir.path();
    let l = ledger(d);
    let task = TaskId(2);
    l.decide_offer(task, true).unwrap();
    let run = l
        .create_run(&NewRun {
            task,
            origin: Origin::Waking,
            role: "crew".into(),
            model: "deep".into(),
            plank_set: PlankSet::default(),
            world: Some(d.join("world").display().to_string()),
        })
        .unwrap();
    let step = json!({ "role": "assistant", "content": [{ "type": "text", "text": "Half of it is sorted." }],
"stop_reason": "stop", "usage": theseus_ai::Usage::default(),
        "model": { "provider": "p", "api": "mock", "id": "m" }, "response_id": null });
    let step: theseus_ai::Message = serde_json::from_value(step).unwrap();
    l.append_session(
        run,
        &[
            (EntryKind::Message, json!({ "role": "user", "content": [{ "type": "text", "text": "The old briefing." }] })),
            (EntryKind::Message, json!(step)),
            (EntryKind::End, json!({ "reason": "budget", "turns": 40 })),
        ],
    )
    .unwrap();
    l.set_task_status(task, TaskStatus::Failed).unwrap();
    assert!(cut_short(d, 2));
    let said = ended(d, 2);
    let old = "it was cut off after 40 turns, by a limit that Theseus had then and has no more.";
    assert!(
        said.contains(old) && said.contains("/again task/2"),
        "{said}"
    );

    helm.submit("/again task/2").unwrap();
    quiet(&helm);
    assert_eq!(status(d, 3), TaskStatus::Done);
    assert_eq!(lines(d), ["first 1", "first 2"]);
    let (all, own) = transcript(d, 3);
    assert_eq!(own, 2);
    assert!(all[1].body.to_string().contains("Half of it is sorted."));
    assert!(helm.submit("/again task/2").is_err(), "once");
}

/// Work that ended otherwise starts over, as its button says.
#[test]
fn work_that_no_limit_ended_starts_over() {
    let (dir, mut helm) = offered(None, 0);
    let d = dir.path();
    let failed = json!([{ "run": ["report({ status: 'failed', summary: 'no notes' });"] }]);
    turns(d, "crew.json", failed);
    helm.decide(TaskId(2), true, false).unwrap();
    quiet(&helm);
    assert!(!cut_short(d, 2));
    helm.submit("/again task/2").unwrap();
    quiet(&helm);
    let (all, own) = transcript(d, 3);
    assert_eq!(own, 0);
    assert!(
        all[0]
            .body
            .to_string()
            .contains("It tries again what task/2 reported failed")
    );
}
