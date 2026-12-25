//! What the sovereign says to a crew at work, with the real binary on canned turns: killed after
//! any event before and after the word, the crew hears it once, answers it, and the work ends
//! (`spec/Words.tla`).

use std::path::Path;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use theseus_host::ledger::{Ledger, Ref, TaskId, TaskStatus, Told, WordId};

const WORK: TaskId = TaskId(2);

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A project where Theseus offers one piece of work, whose crew plays `turns`.
fn project(turns: &Value) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(
        d,
        "world/world.md",
        "---\ntype: World\ntitle: Band\nstatus: stable\ntheseus:\n  vision: Make a tune.\n---\n\n# Band\n",
    );
    let role = |file: &str| {
        format!(
            "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/{file}.json\n    fallback: []\n---\n"
        )
    };
    write(d, "world/crew/theseus.md", &role("voice"));
    write(d, "world/crew/scout.md", &role("scout"));
    let offer = "return await thread.propose({ title: '음악 만들기', role: 'scout', brief: { said: ['음악을 만들어줘'] } });";
    let voice = json!([{ "text": "네.", "run": [offer] }, { "text": "카드에 올렸어요." }, { "text": "다시 해 볼까요?" }]);
    write(d, "mocks/voice.json", &voice.to_string());
    write(d, "mocks/scout.json", &turns.to_string());
    ok(d, &["say", "음악을 만들어줘"]);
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

fn events(dir: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join("events.jsonl")).unwrap();
    let names = text.lines().map(|l| {
        let e: Value = serde_json::from_str(l).unwrap();
        e["event"].as_str().unwrap().to_owned()
    });
    names.filter(|n| n != "MessageUpdate").collect()
}

/// Two steps, an answer to whatever was said, and a report. Its own `report` is heard past.
fn turns() -> Value {
    json!([
        { "text": "시작할게요.", "run": ["await log.write({ kind: 'note', text: 'one', cites: [] }).catch(() => 0); return 1;"] },
        { "text": "네, 더 차분하게 할게요.", "run": ["return 2;"] },
        { "run": ["report({ status: 'done', summary: '끝났어요' });"] },
        { "text": "알겠어요.", "run": ["report({ status: 'done', summary: '차분하게 만들었어요' });"] },
    ])
}

/// How often the crew's transcript has the words, and whether the crew spoke after them.
fn heard(l: &Ledger, words: &str) -> usize {
    let run = l.runs_of(WORK).unwrap().pop().unwrap();
    let session = l.session(run.id).unwrap();
    let said = session.iter().filter(|e| e.body["role"] == "user");
    said.map(|e| e.body.to_string().matches(words).count())
        .sum()
}

fn told(l: &Ledger) -> Told {
    l.told_word(WordId(1)).unwrap().unwrap()
}

/// Killed at `first`; the word is said; killed again at `second`, if it comes to that; taken up.
/// Whether the crew heard it.
fn killed_twice(first: &str, second: &str) -> bool {
    let dir = project(&turns());
    let d = dir.path();
    let at = format!("{first}, {second}");
    let died = theseus(d, &["start", "task/2"], Some(first));
    assert!(!died.status.success(), "{at}: it was killed");
    let said = theseus(d, &["tell", "task/2", "음악을 더 차분하게 해줘"], None);
    let l = ledger(d);
    if !said.status.success() {
        // the last event is after the work had settled
        assert_eq!(l.task(WORK).unwrap().status, TaskStatus::Done, "{at}");
        return false;
    }
    theseus(d, &["resume"], Some(second));
    ok(d, &["resume"]);
    let ended = l.task(WORK).unwrap().status;
    assert_eq!(ended, TaskStatus::Done, "{at}");
    let told = told(&l);
    let times = heard(&l, "음악을 더 차분하게 해줘");
    match times {
        1 => {
            assert!(told.answered && told.passed.is_none(), "{at}: {told:?}");
            assert_eq!(told.heard.len(), 1, "{at}");
        }
        // it had reported already: Theseus has it
        n => {
            assert_eq!(n, 0, "{at}: heard twice");
            assert!(
                told.heard.is_empty() && told.passed.is_some(),
                "{at}: {told:?}"
            );
        }
    }
    times == 1
}

#[test]
fn a_crash_between_the_word_and_the_hearing_loses_nothing_and_repeats_nothing() {
    let probe = project(&turns());
    let d = probe.path();
    std::fs::remove_file(d.join("events.jsonl")).unwrap();
    ok(d, &["start", "task/2"]);
    let mut names: Vec<(String, u32)> = Vec::new();
    for name in events(d) {
        let n = names.iter().filter(|(x, _)| *x == name).count() as u32 + 1;
        names.push((name, n));
    }
    assert!(names.len() > 20, "{names:?}");
    let seconds = [
        "MessageStart:1",
        "MessageEnd:1",
        "ExecutionEnd:1",
        "TurnEnd:1",
        "TurnEnd:2",
    ];
    let heard = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for part in names.chunks(names.len().div_ceil(4)) {
            let heard = &heard;
            s.spawn(move || {
                for (i, (name, n)) in part.iter().enumerate() {
                    let by = killed_twice(&format!("{name}:{n}"), seconds[i % seconds.len()]);
                    heard.fetch_add(usize::from(by), Ordering::Relaxed);
                }
            });
        }
    });
    let heard = heard.into_inner();
    assert!(heard * 3 > names.len() * 2, "{heard} of {}", names.len());
}

/// Heard after its last request, the word keeps a report from counting; a crew with no turn left
/// has not heard it, and Theseus answers instead.
#[test]
fn a_word_is_answered_by_the_crew_or_by_theseus_and_the_record_says_which() {
    let dir = project(&turns());
    let d = dir.path();
    // killed while its third script, which reports, is run
    theseus(d, &["start", "task/2"], Some("ExecutionStart:3"));
    let said = ok(d, &["tell", "task/2", "왜 그렇게 했어?"]);
    assert!(said.contains("word/1"), "{said}");
    ok(d, &["resume"]);
    let l = ledger(d);
    let word = told(&l);
    assert!(word.answered, "{word:?}");
    assert_eq!(word.heard[0].step, 4);
    let run = l.runs_of(WORK).unwrap().pop().unwrap();
    assert_eq!(
        run.stop.unwrap()["value"]["report"]["summary"],
        "차분하게 만들었어요"
    );
    let transcript: String = (l.session(run.id).unwrap().iter())
        .map(|e| e.body.to_string())
        .collect();
    assert!(
        transcript.contains("Your report was not taken"),
        "{transcript}"
    );
    let answer = l.answer_to(WordId(1)).unwrap();
    assert_eq!(answer.said.as_deref(), Some("알겠어요."));
    assert_eq!(answer.did.len(), 1);

    let why = ok(d, &["why", "word/1"]);
    for part in [
        "word/1 · you said it at",
        "“왜 그렇게 했어?”",
        "before its step 4",
        "it said  “알겠어요.”",
        "it ran   exec/",
        "◀ said to task/2",
    ] {
        assert!(why.contains(part), "{part}: {why}");
    }
    assert!(ok(d, &["why", "task/2"]).contains("“왜 그렇게 했어?”"));
    let late = theseus(d, &["tell", "task/2", "하나 더"], None);
    let late = String::from_utf8_lossy(&late.stderr).into_owned();
    assert!(late.contains("“음악 만들기” has ended"), "{late}");

    // no turn is left when it is said
    let dir = project(&turns());
    let d = dir.path();
    theseus(
        d,
        &["start", "task/2", "--max-turns", "3"],
        Some("ExecutionStart:3"),
    );
    ok(d, &["tell", "task/2", "왜 그렇게 했어?"]);
    ok(d, &["resume", "--max-turns", "3"]);
    let l = ledger(d);
    let word = told(&l);
    assert!(word.heard.is_empty() && !word.answered, "{word:?}");
    let talk = l.conversation().unwrap().unwrap();
    let waits = l.waiting_message(talk).unwrap().unwrap();
    assert_eq!(Some(waits.id), word.passed);
    assert_eq!(waits.text.as_deref(), Some("왜 그렇게 했어?"));
    assert!(l.origin_of(&Ref::Word(WordId(1))).unwrap().is_some());
}

/// Work tried again begins with what was said to the first try, though nobody had heard it.
#[test]
fn a_later_try_is_told_what_was_said_to_the_first() {
    let dir = project(&turns());
    let d = dir.path();
    theseus(d, &["start", "task/2"], Some("TurnEnd:1"));
    ok(d, &["tell", "task/2", "음악을 더 차분하게 해줘"]);
    ok(d, &["stop", "task/2"]);
    let l = ledger(d);
    assert!(told(&l).passed.is_some(), "Theseus has it");
    let again = l.try_again(WORK, false).unwrap();
    ok(d, &["resume"]);
    let run = l.runs_of(again).unwrap().pop();
    let run = run.map_or_else(
        || {
            let task = l.task(again).unwrap();
            panic!("{task:?} was not taken up")
        },
        |r| r.id,
    );
    let briefing = l.session(run).unwrap()[0].body.to_string();
    let agreed = briefing.find("The person said, in these words:").unwrap();
    let since = "Since the work began the person said to its crew, the oldest first:\\n- \\\"음악을 더 차분하게 해줘\\\" (word/1)";
    assert!(briefing.find(since).unwrap() > agreed, "{briefing}");
    let word = told(&l);
    assert!(word.heard[0].briefed && word.heard[0].task == again);
}
