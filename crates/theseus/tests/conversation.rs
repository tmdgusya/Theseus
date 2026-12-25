//! A conversation with the real binary on canned turns: `theseus say` and `theseus start`, a
//! crash after every event of an answer that offers work, and a provider that fails. Read back
//! from the ledger, it is what `spec/Conversation.tla` allows.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::json;
use theseus_host::ledger::{Ledger, Mode, NewModeChange, TalkKind, TaskId, TaskStatus};

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn role(first: &str, fallback: &str) -> String {
    format!(
        "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/{first}\n    fallback: [{fallback}]\n---\n"
    )
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(
        d,
        "world/world.md",
        "---\ntype: World\ntitle: Notes\nstatus: stable\ntheseus:\n  vision: Keep the notes tidy.\n---\n\n# Notes\n",
    );
    write(d, "world/crew/theseus.md", &role("voice.json", ""));
    write(d, "world/crew/scout.md", &role("scout.json", ""));
    let offer = "const brief = { said: ['how many PEARS'], added: ['Count the red ones too.'] };
        const t = await thread.propose({ title: 'Count the pears', role: 'scout', brief });\nreturn t;";
    write(
        d,
        "mocks/voice.json",
        &json!([
            { "text": "I will look.", "run": [offer] },
            { "text": "A scout can count them." },
            { "text": "You are welcome." },
        ])
        .to_string(),
    );
    write(
        d,
        "mocks/scout.json",
        &json!([{ "run": ["report({ status: 'done', summary: 'four pears' });"] }]).to_string(),
    );
    dir
}

fn theseus(dir: &Path, args: &[&str], crash: Option<&str>) -> Output {
    let mut cmd = Command::new("prlimit");
    cmd.args(["--core=0", "--", env!("CARGO_BIN_EXE_theseus")])
        .args(args)
        .args(["--db", "ledger.db", "--events", "events.jsonl"])
        .current_dir(dir)
        .env_remove("THESEUS_UNDER")
        .env_remove("THESEUS_CRASH_AT");
    if let Some(at) = crash {
        cmd.env("THESEUS_CRASH_AT", at);
    }
    cmd.output().unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = theseus(dir, args, None);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "theseus {args:?}: {err}");
    String::from_utf8(out.stdout).unwrap()
}

fn ledger(dir: &Path) -> Ledger {
    Ledger::open(&dir.join("ledger.db")).unwrap()
}

#[test]
fn a_question_an_offer_the_work_and_a_word_of_thanks() {
    let dir = fixture();
    let d = dir.path();
    let said = ok(d, &["say", "How many pears?"]);
    assert_eq!(
        said,
        "I will look.\n\nA scout can count them.\n\n◇ task/2 \"Count the pears\"\n  you said: “How many pears?”\n  I add: Count the red ones too.\n  start it with: theseus start task/2\n"
    );
    ok(d, &["dispatch", "--autonomy", "L2"]);
    ok(d, &["resume"]);
    let l = ledger(d);
    assert!(
        l.runs_of(TaskId(2)).unwrap().is_empty(),
        "nobody started it"
    );

    let done = ok(d, &["start", "task/2"]);
    assert!(done.contains("four pears"), "{done}");
    let why = ok(d, &["why", "exec/2"]);
    assert!(why.contains("answers  talk/1 \"How many pears?\""), "{why}");
    let why = ok(d, &["why", "task/2"]);
    for part in ["task/2", "started", "run/", "exec/", "◀ part of task/1"] {
        assert!(why.contains(part), "{part}: {why}");
    }
    let none = theseus(d, &["why", "task/99"], None);
    let said = String::from_utf8_lossy(&none.stderr).into_owned();
    assert!(
        !none.status.success() && said.contains("task/99 does not exist"),
        "{said}"
    );
    assert!(!theseus(d, &["start", "2"], None).status.success());
    assert_eq!(ok(d, &["say", "thanks"]), "You are welcome.\n");
    let kinds: Vec<TalkKind> = l.talk(TaskId(1)).unwrap().iter().map(|t| t.kind).collect();
    use TalkKind::{Ended, Said, Started};
    assert_eq!(kinds, [Said, Started, Ended, Said]);
}

#[test]
fn the_talk_hears_which_files_the_work_changed() {
    let dir = fixture();
    let d = dir.path();
    let grant = "    fallback: []\n    grant: all\n";
    let scout = role("scout.json", "").replace("    fallback: []\n", grant);
    assert!(scout.contains(grant), "{scout}");
    write(d, "world/crew/scout.md", &scout);
    let work = "await fs.write('pears.md', 'four\\n');
        await sh('echo x > made.txt');
        report({ status: 'done', summary: 'four pears' });";
    write(
        d,
        "mocks/scout.json",
        &json!([{ "run": [work] }]).to_string(),
    );
    ok(d, &["say", "How many pears?"]);
    ok(d, &["start", "task/2"]);
    ok(d, &["say", "thanks"]);
    let l = ledger(d);
    let last = l.runs_of(TaskId(1)).unwrap().pop().unwrap();
    let heard = serde_json::to_string(&l.session(last.id).unwrap()[0].body).unwrap();
    assert!(
        heard.contains("; files it wrote: pears.md (+1 -0)"),
        "{heard}"
    );
    // `--events` writes beside it; the ledger's own files are not told
    assert!(
        heard.contains("by whom nobody saw: events.jsonl, made.txt\\n"),
        "{heard}"
    );
}

/// Killed after any event of the answer, or of the work, the ledger goes on where it stood: one
/// answer, one offer, one start, one result.
#[test]
fn a_crash_anywhere_loses_nothing_and_repeats_nothing() {
    let probe = fixture();
    ok(probe.path(), &["say", "How many pears?"]);
    ok(probe.path(), &["start", "task/2"]);
    let events = std::fs::read_to_string(probe.path().join("events.jsonl")).unwrap();
    let mut names: Vec<(String, u32)> = Vec::new();
    for line in events.lines() {
        let e: serde_json::Value = serde_json::from_str(line).unwrap();
        let name = e["event"].as_str().unwrap().to_owned();
        if name == "MessageUpdate" {
            continue;
        }
        let n = names.iter().filter(|(x, _)| *x == name).count() as u32 + 1;
        names.push((name, n));
    }
    assert!(names.len() > 20, "{names:?}");
    std::thread::scope(|s| {
        for part in names.chunks(names.len().div_ceil(4)) {
            s.spawn(move || {
                for (name, n) in part {
                    let at = format!("{name}:{n}");
                    let dir = fixture();
                    let d = dir.path();
                    // The count is the process's own, so either command may be the one that dies.
                    theseus(d, &["say", "How many pears?"], Some(&at));
                    ok(d, &["resume"]);
                    theseus(d, &["start", "task/2"], Some(&at));
                    ok(d, &["resume"]);
                    let l = ledger(d);
                    let talk = l.talk(TaskId(1)).unwrap();
                    let kinds: Vec<TalkKind> = talk.iter().map(|t| t.kind).collect();
                    use TalkKind::{Ended, Said, Started};
                    assert_eq!(kinds, [Said, Started, Ended], "{at}");
                    let offers = l.children(TaskId(1)).unwrap();
                    assert_eq!(offers.len(), 1, "{at}");
                    assert_eq!(offers[0].status, TaskStatus::Done, "{at}");
                    let answer = theseus_crew::talk::answer(&l, &talk[0]).unwrap();
                    assert_eq!(answer, "I will look.\n\nA scout can count them.", "{at}");
                    assert_agreed_is_told(&l, TaskId(2), &at);
                }
            });
        }
    });
}

/// Briefing.tla `AgreedIsTold`, read from what the crew's model was sent.
fn assert_agreed_is_told(l: &Ledger, task: TaskId, at: &str) {
    let run = l.runs_of(task).unwrap().remove(0);
    let first = l.session(run.id).unwrap()[0].body.to_string();
    for line in [r#"- \"How many pears?\""#, "- Count the red ones too."] {
        assert_eq!(first.matches(line).count(), 1, "{at}: {first}");
    }
}

#[test]
fn a_provider_that_fails_hands_over_and_with_none_left_says_so() {
    let dir = fixture();
    let d = dir.path();
    let fails = json!([{ "end": "error" }, { "end": "error" }]).to_string();
    write(d, "mocks/down.json", &fails);
    write(
        d,
        "world/crew/theseus.md",
        &role("down.json", "mock:../mocks/voice.json"),
    );
    assert!(ok(d, &["say", "How many pears?"]).starts_with("I will look."));
    write(d, "world/crew/theseus.md", &role("down.json", ""));
    let out = theseus(d, &["say", "And now?"], None);
    assert!(!out.status.success());
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(
        said.starts_with("✗ no answer:") && said.contains("overloaded"),
        "{said}"
    );
    // the conversation goes on once a model answers again
    write(
        d,
        "mocks/fresh.json",
        &json!([{ "text": "Here." }]).to_string(),
    );
    write(d, "world/crew/theseus.md", &role("fresh.json", ""));
    assert_eq!(ok(d, &["say", "Still there?"]), "Here.\n");
}

/// Killed between a failed answer and its retry, `theseus say` leaves an answer that is not over;
/// and what it offered is never for a bridge's yolo to start, there or once the retry answered.
#[test]
fn what_a_say_offered_waits_for_the_sovereign_even_when_it_died_between_two_attempts() {
    let dir = fixture();
    let d = dir.path();
    let offer = "await thread.propose({ title: 'Count the pears', role: 'scout' });";
    let breaks = json!([{ "text": "I will look.", "run": [offer] }, { "end": "error" }]);
    write(d, "mocks/breaks.json", &breaks.to_string());
    let answers = json!([{ "text": "unused" }, { "text": "A scout can count them." }]);
    write(d, "mocks/voice.json", &answers.to_string());
    write(
        d,
        "world/crew/theseus.md",
        &role("breaks.json", "mock:../mocks/voice.json"),
    );
    let l = ledger(d);
    let yolo = NewModeChange {
        session: None,
        was: None,
        mode: Mode::Yolo,
        how: "--autonomy yolo".into(),
        at: "2026-12-25T00:00:00.000Z".into(),
    };
    let order = l.record_mode_in(Some("a bridge"), &yolo).unwrap();
    let died = theseus(d, &["say", "How many pears?"], Some("AgentEnd:1"));
    assert!(!died.status.success());
    let runs = l.runs_of(TaskId(1)).unwrap();
    assert_eq!(runs.len(), 1, "the retry never began");
    assert_eq!(runs[0].stop.as_ref().unwrap()["reason"], "error");
    let waits = || {
        assert_eq!(l.covered_offers(order).unwrap(), []);
        assert!(l.start_by_order(TaskId(2), order).is_err());
    };
    waits();
    ok(d, &["resume"]);
    assert_eq!(l.runs_of(TaskId(1)).unwrap().len(), 2);
    waits();
    let done = ok(d, &["start", "task/2"]);
    assert!(done.contains("four pears"), "{done}");
}
