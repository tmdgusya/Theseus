//! What the sovereign says to a crew at work (`spec/Words.tla`), from the bridge.

use super::crews::{status, until};
use super::*;
use theseus_host::ledger::TalkKind;

/// A step that lasts until the file `go` is there, and says so with the file `at`.
fn waits(d: &Path, at: &str, go: &str) -> String {
    let file = |f: &str| d.join(f).display().to_string();
    format!(
        "await sh('touch {}; until test -e {}; do sleep 0.02; done');",
        file(at),
        file(go)
    )
}

/// A word from the page of the work and one that Theseus offered to pass on reach the crew between
/// two steps. What it did not hear before it was stopped, Theseus gets and answers without being
/// asked again.
#[test]
fn a_word_reaches_the_crew_at_work_and_theseus_once_there_is_none() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    let tell = |said: &str| {
        json!({ "run": [format!(
            "try {{ return await bridge.offer({{ do: 'tell', task: 'task/2', said: '{said}' }}); }} catch (e) {{ return e.message; }}"
        )] })
    };
    turns(
        d,
        "voice.json",
        json!([
            tell("make the music louder"),
            tell("dont make the music any faster"),
            { "text": "Pick it and they hear it." },
            { "text": "You had stopped it, so I offer it anew with a drum." },
            { "text": "It made a tune." },
        ]),
    );
    turns(
        d,
        "crew.json",
        json!([
            { "run": [waits(d, "first", "go")] },
            { "text": "Understood, no faster.", "run": [waits(d, "second", "never")] },
        ]),
    );
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("/task Write a tune").unwrap();
    until("the first step runs", || d.join("first").exists());
    helm.discuss_work(TaskId(2), "더 차분하게 해줘").unwrap();
    let ask = "Please dont make the music any faster. I go for lunch now";
    helm.submit(ask).unwrap();
    until("answered", || !lock(&helm.ctx.voice).answering);
    let l = ledger(d);
    let transcript = |l: &Ledger, task| -> String {
        let runs = l.runs_of(task).unwrap();
        let entries = runs.iter().flat_map(|r| l.session(r.id).unwrap());
        entries.map(|e| e.body.to_string()).collect()
    };
    let talk = l.conversation().unwrap().unwrap();
    assert!(transcript(&l, talk).contains("they did not say"));
    let offer = card(&l);
    let sentence = "Please dont make the music any faster.";
    assert_eq!(
        offer.options[0].says,
        format!("Tell the crew of “Write a tune”: “{sentence}”")
    );
    assert_eq!(l.told(TaskId(2)).unwrap().len(), 1, "a card tells nobody");
    helm.choose(offer.id, Some(0)).unwrap();
    let told = l.told(TaskId(2)).unwrap();
    assert_eq!(told[1].word.text, sentence);
    assert!(told.iter().all(|w| w.heard.is_empty()));

    std::fs::write(d.join("go"), "").unwrap();
    until("the second step runs", || d.join("second").exists());
    let told = l.told(TaskId(2)).unwrap();
    assert!(told.iter().all(|w| w.heard[0].step == 2 && w.answered));
    let line = format!("/tell task/2 {sentence}");
    assert_eq!(helm.moot(&line), None);

    helm.discuss_work(TaskId(2), "And add a drum").unwrap();
    helm.submit("/stop task/2").unwrap();
    let passed = || l.told(TaskId(2)).unwrap().pop().unwrap().passed;
    until("Theseus has it", || passed().is_some());
    helm.answer_left().unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let passed = loop {
        let word = l.told(TaskId(2)).unwrap().pop().unwrap();
        let said = l.talk(talk).unwrap();
        let reply = said.iter().find(|m| Some(m.id) == word.passed);
        if let Some(run) = reply.and_then(|m| m.reply)
            && l.runs_of(talk)
                .unwrap()
                .iter()
                .any(|r| r.id == run && r.stop.is_some())
        {
            break run;
        }
        assert!(Instant::now() < deadline, "Theseus never answered it");
        thread::sleep(Duration::from_millis(20));
    };
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Failed);
    let shown = l.session(passed).unwrap()[0].body.to_string();
    assert!(
        shown.contains("had ended before it could hear it"),
        "{shown}"
    );
    assert_eq!(
        helm.moot(&line).as_deref(),
        Some("nobody works on it any more")
    );
    assert!(helm.submit(&line).is_err());

    helm.discuss_work(TaskId(2), "What did it make?").unwrap();
    quiet(&helm);
    let said: Vec<_> = l.talk(talk).unwrap();
    let words = |m: &theseus_host::ledger::Talk| (m.kind == TalkKind::Said, m.word.is_some());
    let said: Vec<bool> = said
        .iter()
        .map(words)
        .filter(|(said, _)| *said)
        .map(|(_, word)| word)
        .collect();
    assert_eq!(said, [false, true, false]);
}

/// A crew that is told something as it ends hears it before it may.
#[test]
fn a_report_waits_for_the_word_said_before_it() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    let report = |what: &str| format!("report({{ status: 'done', summary: '{what}' }});");
    turns(d, "voice.json", json!([{ "text": "Never asked." }]));
    turns(
        d,
        "crew.json",
        json!([
            { "run": [format!("{}\n{}", waits(d, "first", "go"), report("loud"))] },
            { "text": "I make it calm.", "run": [report("calm")] },
        ]),
    );
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("/task Write a tune").unwrap();
    until("the step runs", || d.join("first").exists());
    helm.discuss_work(TaskId(2), "make it calm").unwrap();
    std::fs::write(d.join("go"), "").unwrap();
    quiet(&helm);
    helm.news();
    let l = ledger(d);
    assert_eq!(status(d, 2), TaskStatus::Done);
    let told = l.told(TaskId(2)).unwrap().remove(0);
    assert!(told.answered && told.passed.is_none(), "{told:?}");
    let run = l.runs_of(TaskId(2)).unwrap().pop().unwrap();
    assert_eq!(run.stop.unwrap()["value"]["report"]["summary"], "calm");
}
