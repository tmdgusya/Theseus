//! A crew and the talk its work came from, with the real binary on canned turns: it reads the talk
//! (`spec/TalkBehind.tla`), and hears what the talk settles later once it was picked
//! (`spec/PassedOn.tla`), also when it is killed after any event before and after.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};
use theseus_host::ledger::{ActOffer, Ledger, TaskId, TaskStatus, WordId};

const WORK: TaskId = TaskId(2);
/// What only the talk says: Theseus proposed it, and it is in no brief.
const TASTE: &str = "It is good when both lines read apart in print";
const LATER: &str = "Leave out the years before 1950";
const SETTLED: &str = "The first year on the axis is 1950.";

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A project where three messages lead to an offer, whose crew plays `turns`. The fourth message
/// settles something for it.
fn project(turns: &Value) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(
        d,
        "world/world.md",
        "---\ntype: World\ntitle: Tides\nstatus: stable\ntheseus:\n  vision: Show the tides.\n---\n\n# Tides\n",
    );
    let role = |file: &str| {
        format!(
            "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/{file}.json\n    fallback: []\n---\n"
        )
    };
    write(d, "world/crew/theseus.md", &role("voice"));
    write(d, "world/crew/scout.md", &role("scout"));
    let offer = "return await thread.propose({ title: 'Draw the tides', role: 'scout',
        brief: { said: ['Two colours at most'], added: ['One line for each tide.'] } });";
    let voice = json!([
        { "text": "Bars, or lines?" },
        { "text": format!("Lines then. {TASTE}.") },
        { "text": "I offer it.", "run": [offer] },
        { "text": "Pick it and a scout draws them." },
        { "text": "I pass that on.", "run": [tell(&format!("said: ['{LATER}'], added: ['{SETTLED}']"))] },
        { "text": "Pick it and its crew hears that." },
        { "text": "I ask again.", "run": [tell(&format!("said: ['{LATER}'], added: ['{SETTLED}']"))] },
        { "text": "It is on its way." },
        { "text": "The crew is done, so I look at it myself." },
    ]);
    write(d, "mocks/voice.json", &voice.to_string());
    write(d, "mocks/scout.json", &turns.to_string());
    ok(d, &["say", "Draw the tides for me"]);
    ok(d, &["say", "Lines. Two colours at most"]);
    ok(d, &["say", "Go ahead"]);
    dir
}

/// A script of Theseus's that offers to tell the crew `what`, and says why when it may not.
fn tell(what: &str) -> String {
    format!(
        "try {{ return await bridge.offer({{ do: 'tell', task: 'task/2', {what} }}); }} catch (e) {{ return e.message; }}"
    )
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

/// Reads the talk, looks something up in it, takes a step, and reports.
fn turns() -> Value {
    json!([
        { "text": "I read how it came about.", "run": ["return await thread.talk();"] },
        { "text": "I look for the colours.", "run": ["return await thread.talk({ search: 'COLOURS' });"] },
        { "text": "Understood.", "run": ["return 3;"] },
        { "run": ["report({ status: 'done', summary: 'drawn' });"] },
        { "text": "Understood.", "run": ["report({ status: 'done', summary: 'drawn from 1950' });"] },
    ])
}

/// What the crew of `task` was told and shown, a string for each entry.
fn transcript(l: &Ledger, task: TaskId) -> Vec<String> {
    let runs = l.runs_of(task).unwrap();
    let entries = runs.iter().flat_map(|r| l.session(r.id).unwrap());
    entries.map(|e| e.body.to_string()).collect()
}

fn count(entries: &[String], what: &str) -> usize {
    entries.iter().map(|e| e.matches(what).count()).sum()
}

/// The card that passes something on, once Theseus has offered one.
fn card(l: &Ledger) -> Option<ActOffer> {
    let talk = l.conversation().unwrap().unwrap();
    let cards = l.act_offers(talk).unwrap();
    cards.into_iter().find(|c| c.options[0].tells.is_some())
}

#[test]
fn a_crew_reads_the_talk_its_work_came_from() {
    let dir = project(&turns());
    let d = dir.path();
    ok(d, &["start", "task/2"]);
    let l = ledger(d);
    assert_eq!(l.task(WORK).unwrap().status, TaskStatus::Done);
    let seen = transcript(&l, WORK);
    // its briefing says that there is a talk, and copies nothing of it
    let briefing = &seen[0];
    assert!(
        briefing.contains("read it with thread.talk()"),
        "{briefing}"
    );
    assert!(briefing.contains("Two colours at most"), "{briefing}");
    assert!(!briefing.contains(TASTE), "{briefing}");
    // it reads who said what, up to the offer
    let page = seen.iter().find(|e| e.contains(TASTE)).unwrap();
    for part in [
        "Draw the tides for me",
        "Bars, or lines?",
        "Go ahead",
        "not an order",
    ] {
        assert!(page.contains(part), "{part}: {page}");
    }
    let found = seen.iter().filter(|e| e.contains(TASTE)).nth(1).unwrap();
    assert!(!found.contains("Bars, or lines?"), "{found}");
    assert_eq!(count(&seen, "later: true"), 0, "nothing was said since");

    // what nobody offered in a talk says so, and what is not its own is out of reach
    let alone = json!([
        { "run": ["const all = await thread.talk();
            const other = await thread.talk({ before: 'talk/1' }).catch((e) => e.name);
            return { offered: all.offered, n: all.entries.length, other };"] },
        { "run": ["report({ status: 'done', summary: 'counted' });"] },
    ]);
    write(d, "mocks/scout.json", &alone.to_string());
    ok(d, &["run", "Count the gauges", "--role", "scout"]);
    let seen = transcript(&l, TaskId(3));
    assert!(!seen[0].contains("thread.talk()"), "{}", seen[0]);
    assert_eq!(count(&seen, "There is no talk to read"), 1, "{seen:?}");
    assert_eq!(count(&seen, TASTE), 0);
}

/// Killed at `first`; the talk goes on and settles something, which is picked; killed again at
/// `second`, if it comes to that; taken up. Whether the crew heard it.
fn killed_twice(first: &str, second: &str) -> bool {
    let dir = project(&turns());
    let d = dir.path();
    let at = format!("{first}, {second}");
    let died = theseus(d, &["start", "task/2"], Some(first));
    assert!(!died.status.success(), "{at}: it was killed");
    let l = ledger(d);
    let said = ok(d, &["say", LATER]);
    let Some(card) = card(&l) else {
        // the last event is after the work had settled
        assert_eq!(l.task(WORK).unwrap().status, TaskStatus::Done, "{at}");
        return false;
    };
    assert!(
        said.contains("◇ Tell the crew of “Draw the tides”"),
        "{said}"
    );
    assert!(said.contains(&format!("I add: {SETTLED}")), "{said}");
    assert!(
        l.told(WORK).unwrap().is_empty(),
        "{at}: a card tells nobody"
    );
    let went = l.pass_on(card.id, 0, &"told".into()).unwrap();
    assert_eq!(went, Ok("told".into()), "{at}");
    assert!(l.pass_on(card.id, 0, &"told".into()).is_err(), "{at}: once");

    theseus(d, &["resume"], Some(second));
    ok(d, &["resume"]);
    assert_eq!(l.task(WORK).unwrap().status, TaskStatus::Done, "{at}");
    let told = l.told_word(WordId(1)).unwrap().unwrap();
    let seen = transcript(&l, WORK);
    // the pages it read are the ones on record, however often it was killed
    assert!(count(&seen, TASTE) >= 1, "{at}: {seen:#?}");
    // between two steps, or in its briefing when it had not even begun
    let ways = [
        "they picked it to be passed on to you",
        "passed on from their talk with Theseus",
    ];
    let heard: usize = ways.iter().map(|way| count(&seen, way)).sum();
    match heard {
        1 => {
            assert!(told.answered && told.passed.is_none(), "{at}: {told:?}");
            assert_eq!(told.heard.len(), 1, "{at}");
            let entry = seen
                .iter()
                .find(|e| ways.iter().any(|way| e.contains(way)))
                .unwrap();
            assert!(
                entry.contains(&format!("they said: \\\"{LATER}\\\"")),
                "{entry}"
            );
            let added = format!("Theseus added, on the card they picked: {SETTLED}");
            assert!(entry.contains(&added), "{entry}");
        }
        // it had reported already: Theseus has it
        n => {
            assert_eq!(n, 0, "{at}: heard twice");
            let after = told.heard.is_empty() && told.passed.is_some();
            assert!(after, "{at}: {told:?}");
        }
    }
    heard == 1
}

#[test]
fn a_crash_around_the_pick_loses_nothing_and_repeats_nothing() {
    let probe = project(&turns());
    let d = probe.path();
    std::fs::remove_file(d.join("events.jsonl")).unwrap();
    ok(d, &["start", "task/2"]);
    let text = std::fs::read_to_string(d.join("events.jsonl")).unwrap();
    let mut names: Vec<(String, u32)> = Vec::new();
    for line in text.lines() {
        let e: Value = serde_json::from_str(line).unwrap();
        let name = e["event"].as_str().unwrap().to_owned();
        if name != "MessageUpdate" {
            let n = names.iter().filter(|(x, _)| *x == name).count() as u32 + 1;
            names.push((name, n));
        }
    }
    assert!(names.len() > 20, "{names:?}");
    let seconds = ["MessageEnd:1", "ExecutionEnd:1", "TurnEnd:1", "TurnEnd:2"];
    let mut heard = 0;
    for (i, (name, n)) in names.iter().enumerate() {
        let by = killed_twice(&format!("{name}:{n}"), seconds[i % seconds.len()]);
        heard += usize::from(by);
    }
    assert!(heard * 3 > names.len() * 2, "{heard} of {}", names.len());
}

/// The same is not offered twice, and `theseus why` leads from what the crew was told to the pick,
/// and to the messages it is from.
#[test]
fn what_was_passed_on_is_offered_once_and_leads_back_to_the_talk() {
    let dir = project(&turns());
    let d = dir.path();
    // killed while its second script runs
    theseus(d, &["start", "task/2"], Some("ExecutionStart:2"));
    ok(d, &["say", LATER]);
    let l = ledger(d);
    let offer = card(&l).unwrap();
    l.pass_on(offer.id, 0, &"Told.".into()).unwrap().unwrap();
    // Theseus knows that it was told, and its script is refused when it tries once more
    ok(d, &["say", "It should start in 1950"]);
    let talk = l.conversation().unwrap().unwrap();
    let seen = transcript(&l, talk);
    assert_eq!(
        count(&seen, "its crew was told this already"),
        1,
        "{seen:#?}"
    );
    let note = "passed on from a talk to its crew, by the sovereign's pick";
    assert!(count(&seen, note) >= 1, "{seen:#?}");

    ok(d, &["resume"]);
    let said = l.talk(talk).unwrap();
    let said = said.iter().find(|m| m.text.as_deref() == Some(LATER));
    let said = said.unwrap().id;
    let why = ok(d, &["why", "word/1"]);
    let places: Vec<usize> = [
        "word/1 · you sent it from a talk at",
        &format!("“{LATER}” · {said}"),
        SETTLED,
        "it said",
        &format!("◀ picked on {}: offered by {}", offer.id, offer.execution),
        &format!("answers  {said}"),
        "◀ said to task/2",
    ]
    .iter()
    .map(|part| why.find(part).unwrap_or_else(|| panic!("{part}: {why}")))
    .collect();
    assert!(places.is_sorted(), "{why}");
    let why = ok(d, &["why", "task/2"]);
    assert!(
        why.contains(&format!("word/1, picked on {}", offer.id)),
        "{why}"
    );
    let why = ok(d, &["why", &offer.execution.to_string()]);
    assert!(why.contains("sent") && why.contains("word/1"), "{why}");
}

/// Work tried again is told what was passed on to the first try, and reads the same talk, where
/// what was said since is marked.
#[test]
fn a_later_try_is_told_what_was_passed_on_and_reads_the_same_talk() {
    let dir = project(&turns());
    let d = dir.path();
    theseus(d, &["start", "task/2"], Some("TurnEnd:1"));
    ok(d, &["say", LATER]);
    let l = ledger(d);
    let offer = card(&l).unwrap();
    l.pass_on(offer.id, 0, &"Told.".into()).unwrap().unwrap();
    ok(d, &["stop", "task/2"]);
    let left = l.told_word(WordId(1)).unwrap().unwrap();
    assert!(left.passed.is_some(), "nobody heard it, so Theseus has it");

    let again = l.try_again(WORK, false).unwrap();
    let reads = json!([
        { "run": ["return 1;"] },
        { "run": ["return await thread.talk({ after: 'talk/3' });"] },
        { "run": ["report({ status: 'done', summary: 'drawn' });"] },
    ]);
    write(d, "mocks/scout.json", &reads.to_string());
    ok(d, &["resume"]);
    let seen = transcript(&l, again);
    let places: Vec<usize> = [
        "Two colours at most",
        "passed on from their talk with Theseus (word/1)",
        LATER,
        &format!("Theseus added, on the card they picked: {SETTLED}"),
        "read it with thread.talk()",
    ]
    .iter()
    .map(|part| {
        seen[0]
            .find(part)
            .unwrap_or_else(|| panic!("{part}: {}", seen[0]))
    })
    .collect();
    assert!(places.is_sorted(), "{}", seen[0]);
    let page = seen[1..].iter().find(|e| e.contains(LATER)).unwrap();
    assert!(
        page.contains("later") && !page.contains("Go ahead"),
        "{page}"
    );
}

/// The scout's page, which allows a run `turns` turns, or as many as it needs.
fn scout(dir: &Path, turns: Option<u32>) {
    let limit = turns.map_or_else(String::new, |n| format!("    turns: {n}\n"));
    let page = format!(
        "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/scout.json\n    fallback: []\n{limit}---\n"
    );
    write(dir, "world/crew/scout.md", &page);
}

/// What the crew of `task` was shown: the transcript it goes on with, and its own.
fn halves(l: &Ledger, task: TaskId) -> (Vec<String>, Vec<String>) {
    let run = l.runs_of(task).unwrap().pop().unwrap().id;
    let all = l.session(run).unwrap();
    let (own, before): (Vec<_>, Vec<_>) = all.into_iter().partition(|e| e.run == run);
    let text = |all: Vec<theseus_host::ledger::SessionEntry>| {
        all.iter().map(|e| e.body.to_string()).collect()
    };
    (text(before), text(own))
}

/// A limit of `turns` turns ends the work after something was picked for its crew, which has heard
/// it by then when it had a turn left. The work goes on with one pick, is killed at `crash`, and is
/// taken up: it knows what was passed on, and reads the talk of the first try.
fn goes_on_after_a_limit(turns: u32, crash: Option<&str>) {
    let at = format!("{turns} turns, {crash:?}");
    let dir = project(&self::turns());
    let d = dir.path();
    scout(d, Some(turns));
    theseus(d, &["start", "task/2"], Some("TurnEnd:1"));
    ok(d, &["say", LATER]);
    let l = ledger(d);
    let offer = card(&l).unwrap();
    l.pass_on(offer.id, 0, &"Told.".into()).unwrap().unwrap();
    theseus(d, &["resume"], None);
    assert_eq!(l.task(WORK).unwrap().status, TaskStatus::Failed, "{at}");
    assert!(l.cut_short(WORK).unwrap().is_some(), "{at}: by the limit");
    let word = l.told_word(WordId(1)).unwrap().unwrap();
    let heard = turns > 1;
    assert_eq!(word.answered, heard, "{at}: {word:?}");
    // what no crew answered, Theseus has
    assert_eq!(word.passed.is_some(), !heard, "{at}: {word:?}");

    let again = l.try_again(WORK, false).unwrap();
    let reads = json!([
        { "text": "I go on.", "run": ["return await thread.talk({ after: 'talk/1' });"] },
        { "run": ["report({ status: 'done', summary: 'drawn' });"] },
    ]);
    write(d, "mocks/scout.json", &reads.to_string());
    scout(d, None);
    if crash.is_some() {
        let died = theseus(d, &["resume"], crash);
        assert!(!died.status.success(), "{at}: it was killed");
    }
    ok(d, &["resume"]);
    assert_eq!(l.task(again).unwrap().status, TaskStatus::Done, "{at}");

    let (before, own) = halves(&l, again);
    let picked = "they picked it to be passed on to you";
    assert_eq!(count(&before, picked), usize::from(heard), "{at}");
    assert!(before[0].contains("Two colours at most"), "{at}");
    // its own briefing says all of it once more, whose words are whose, after what it goes on with
    let briefing = &own[0];
    let places: Vec<usize> = [
        "It goes on with the work of task/2",
        "Two colours at most",
        "passed on from their talk with Theseus (word/1)",
        &format!("they said: \\\"{LATER}\\\""),
        &format!("Theseus added, on the card they picked: {SETTLED}"),
        "read it with thread.talk()",
    ]
    .iter()
    .map(|part| {
        let at = briefing.find(part);
        at.unwrap_or_else(|| panic!("{at:?}: {part}: {briefing}"))
    })
    .collect();
    assert!(places.is_sorted(), "{at}: {briefing}");
    assert_eq!(count(&own, picked), 0, "{at}: told it twice");
    // the talk of the first try, with what was said since
    let page = own[1..].iter().find(|e| e.contains(TASTE)).unwrap();
    for part in ["Go ahead", LATER, "later"] {
        assert!(page.contains(part), "{at}: {part}: {page}");
    }
    assert!(!page.contains("Draw the tides for me"), "{at}: {page}");
    // each run that heard it is on record, once
    let word = l.told_word(WordId(1)).unwrap().unwrap();
    let runs: Vec<TaskId> = word.heard.iter().map(|h| h.task).collect();
    let all: &[TaskId] = if heard { &[WORK, again] } else { &[again] };
    assert_eq!(runs, all, "{at}");
    let last = word.heard.last().unwrap();
    assert!(last.briefed && last.step == 1, "{at}: {last:?}");
}

#[test]
fn work_that_goes_on_after_a_limit_keeps_its_talk_and_what_it_was_told() {
    let crashes = [
        None,
        Some("AgentStart:1"),
        Some("MessageEnd:1"),
        Some("ExecutionStart:1"),
        Some("ExecutionEnd:1"),
        Some("TurnEnd:1"),
    ];
    for turns in [1, 2] {
        for crash in crashes {
            goes_on_after_a_limit(turns, crash);
        }
    }
}

/// It may reach a limit more than once, and be told something in between.
#[test]
fn work_that_goes_on_twice_knows_all_it_was_told() {
    let dir = project(&turns());
    let d = dir.path();
    scout(d, Some(2));
    theseus(d, &["start", "task/2"], Some("TurnEnd:1"));
    ok(d, &["say", LATER]);
    let l = ledger(d);
    l.pass_on(card(&l).unwrap().id, 0, &"Told.".into())
        .unwrap()
        .unwrap();
    theseus(d, &["resume"], None);
    let second = l.try_again(WORK, false).unwrap();
    let typed = "Name the harbour";
    l.say_to(second, typed, &[]).unwrap();
    theseus(d, &["resume"], None);
    assert!(l.cut_short(second).unwrap().is_some());
    // the same card would tell its crew nothing new
    let settled = card(&l).unwrap().options[0].tells.clone().unwrap();
    let third = l.try_again(second, false).unwrap();
    let anew = theseus_host::ledger::Tells {
        task: third,
        ..settled
    };
    let refused = l.can_pass_on(&anew).unwrap_err().to_string();
    assert!(refused.contains("told this already"), "{refused}");
    scout(d, None);
    let reads = json!([
        { "run": ["return (await thread.talk()).offered;"] },
        { "run": ["report({ status: 'done', summary: 'drawn' });"] },
    ]);
    write(d, "mocks/scout.json", &reads.to_string());
    ok(d, &["resume"]);
    assert_eq!(l.task(third).unwrap().status, TaskStatus::Done);
    let (before, own) = halves(&l, third);
    assert_eq!(count(&before, "It goes on with the work of task/2"), 1);
    assert_eq!(
        count(&own, &format!("It goes on with the work of {second}")),
        1
    );
    let told = own[0].find(SETTLED).unwrap();
    assert!(told < own[0].find(typed).unwrap(), "in order: {}", own[0]);
    assert!(own[1..].iter().any(|e| e.contains("talk/3")), "{own:#?}");
}
