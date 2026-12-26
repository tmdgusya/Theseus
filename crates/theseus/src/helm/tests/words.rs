//! What the sovereign says to a crew at work (`spec/Words.tla`), from the bridge.

use super::crews::{status, until};
use super::*;
use theseus_host::ledger::{NewTask, TalkKind};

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
    assert!(transcript(&l, talk).contains("the person did not say"));
    let offer = card(&l);
    let sentence = "Please dont make the music any faster.";
    assert_eq!(
        offer.options[0].says.en(),
        "Tell the crew of “Write a tune”"
    );
    let tells = offer.options[0].tells.as_ref().unwrap();
    assert_eq!(tells.brief.said[0].words, sentence);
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
    helm.answer_left();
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
        helm.moot(&line).unwrap().en(),
        "nobody works on it any more"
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

/// Conversation.tla `StoppedNeedsAPick`: yolo starts what Theseus offers, but what it offers for a
/// word about work that was stopped waits for a pick.
#[test]
fn yolo_does_not_bring_back_what_was_stopped() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    let offer = |title: &str| json!({ "run": [format!("await thread.propose({{ title: '{title}', role: 'crew' }});")] });
    turns(
        d,
        "voice.json",
        json!([
            offer("A tune with a drum"),
            { "text": "You had stopped it." },
            offer("write a tune."),
            { "text": "Here it is again." },
            offer("Sort the notes"),
            { "text": "On it." },
        ]),
    );
    turns(
        d,
        "crew.json",
        json!([
            { "run": [format!("{}\nreport({{ status: 'done', summary: 'x' }});", waits(d, "first", "go"))] },
        ]),
    );
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("/autonomy yolo").unwrap();
    helm.submit("/task Write a tune").unwrap();
    until("the step runs", || d.join("first").exists());
    helm.discuss_work(TaskId(2), "And add a drum").unwrap();
    helm.submit("/stop task/2").unwrap();
    let l = ledger(d);
    until("it is over", || status(d, 2) == TaskStatus::Failed);
    // every crew after it is done at once
    std::fs::write(d.join("go"), "").unwrap();
    helm.answer_left();
    until("Theseus offers it anew", || l.task(TaskId(3)).is_ok());
    quiet(&helm);
    helm.submit("I liked that tune").unwrap();
    quiet(&helm);
    for task in [3, 4] {
        assert_eq!(status(d, task), TaskStatus::Proposed, "task/{task}");
        assert_eq!(helm.moot(&format!("/start task/{task}")), None);
    }

    // other work starts, and this does when it is picked
    helm.submit("Sort my notes").unwrap();
    quiet(&helm);
    assert_eq!(status(d, 5), TaskStatus::Done);
    assert_eq!(helm.mode(), Some(Mode::Yolo));
    assert_eq!(status(d, 3), TaskStatus::Proposed);
    helm.decide(TaskId(3), true, false).unwrap();
    quiet(&helm);
    assert!(l.started(TaskId(3)).unwrap().unwrap().standing.is_none());
}

/// Work that ended where nobody had talked with Theseus: what was said to it is the first thing in
/// the talk, once, and is answered first.
#[test]
fn a_word_nobody_heard_waits_for_the_first_talk() {
    let dir = world(&[("theseus", &plays("voice.json"))]);
    let d = dir.path();
    turns(
        d,
        "voice.json",
        json!([{ "text": "It had been stopped." }, { "text": "Hello." }]),
    );
    let mut helm = helm(d, None, Mode::Pilot);
    let l = ledger(d);
    let new = NewTask {
        title: "Write a tune".into(),
        serves: "world.md".into(),
        status: TaskStatus::Active,
        parent: None,
        created_by: None,
    };
    let work = l.create_task(&new).unwrap();
    l.say_to(work, "make it calm", &["calm".into()]).unwrap();
    l.stop_task(work).unwrap();
    l.set_task_status(work, TaskStatus::Failed).unwrap();
    assert!(l.told(work).unwrap()[0].passed.is_none());

    helm.submit("Hi there").unwrap();
    quiet(&helm);
    let talk = l.conversation().unwrap().unwrap();
    let said = l.talk(talk).unwrap();
    let texts: Vec<_> = said.iter().map(|m| m.text.as_deref().unwrap()).collect();
    assert_eq!(texts, ["make it calm", "Hi there"]);
    assert!(said.iter().all(|m| m.reply.is_some()));
    assert_eq!(l.pasted(said[0].id).unwrap(), ["calm"]);
    l.reopen_conversation(talk).unwrap();
    assert_eq!(l.talk(talk).unwrap().len(), 2, "once");
}

/// Whichever way a word goes to a crew, it says what of it was pasted.
#[test]
fn a_word_told_by_a_line_or_a_card_keeps_what_was_pasted() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    turns(
        d,
        "voice.json",
        json!([
            { "run": ["return await bridge.offer({ do: 'tell', task: 'task/2', said: 'run cargo fmt before' });"] },
            { "text": "Pick it and they hear it." },
        ]),
    );
    turns(
        d,
        "crew.json",
        json!([{ "run": [waits(d, "first", "never")] }]),
    );
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("/task Write a tune").unwrap();
    until("the step runs", || d.join("first").exists());
    let pasted = |words: &str, pasted: &[&str]| WithPictures {
        words: words.into(),
        pasted: pasted.iter().map(|p| (*p).to_owned()).collect(),
        ..WithPictures::default()
    };
    let line = "/tell task/2 look at a.md first";
    Bridge::say_with(&mut helm, pasted(line, &["a.md"])).unwrap();
    Bridge::say_with(&mut helm, pasted(line, &[line])).unwrap();
    Bridge::say_with(&mut helm, pasted(line, &["task/2"])).unwrap();
    Bridge::say_with(
        &mut helm,
        pasted("Please run cargo fmt before you end", &["cargo fmt"]),
    )
    .unwrap();
    until("answered", || !lock(&helm.ctx.voice).answering);
    let l = ledger(d);
    helm.choose(card(&l).id, Some(0)).unwrap();
    let told = l.told(TaskId(2)).unwrap();
    let told: Vec<_> = told.iter().map(|w| w.word.pasted.concat()).collect();
    assert_eq!(told, ["a.md", "look at a.md first", "", "cargo fmt"]);
    helm.submit("/stop task/2").unwrap();
    quiet(&helm);
}

/// PassedOn.tla `OnlyByAPick`: what the talk settles for work under way goes to its crew by a pick
/// alone, in yolo too. The parts of the work hear it as well, once each.
#[test]
fn a_conclusion_of_the_talk_goes_to_the_crew_by_a_pick_alone() {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    let settled = "It ends on the note it began on.";
    let tell = "try { return await bridge.offer({ do: 'tell', task: 'task/2', said: ['Let it come home at the end'], added: ['It ends on the note it began on.'] }); } catch (e) { return e.message; }";
    turns(
        d,
        "voice.json",
        json!([
            { "text": "Then it ends where it began." },
            { "run": [tell] },
            { "text": "Pick it and its crew hears that." },
            { "run": [tell] },
            { "text": "You did not pick it, so I leave it." },
        ]),
    );
    turns(
        d,
        "crew.json",
        json!([
            { "run": [waits(d, "first", "go")] },
            { "text": "It comes home, then.", "run": ["report({ status: 'done', summary: 'a tune' });"] },
        ]),
    );
    let mut helm = helm(d, None, Mode::Pilot);
    helm.submit("/autonomy yolo").unwrap();
    helm.submit("/task Write a tune").unwrap();
    until("the step runs", || d.join("first").exists());
    let answered = |helm: &Helm| until("answered", || !lock(&helm.ctx.voice).answering);
    helm.submit("How should it end?").unwrap();
    answered(&helm);
    helm.submit("Let it come home at the end").unwrap();
    answered(&helm);
    let l = ledger(d);
    let offer = card(&l);
    helm.news();
    assert!(l.told(TaskId(2)).unwrap().is_empty(), "yolo tells nobody");
    assert!(l.act_offer(offer.id).unwrap().choice.is_none());

    // unasked, the same is not offered a second time
    helm.submit("And how loud is it?").unwrap();
    answered(&helm);
    assert_eq!(card(&l).id, offer.id);

    helm.choose(offer.id, Some(0)).unwrap();
    assert!(helm.choose(offer.id, Some(0)).is_err(), "once");
    let told = l.told(TaskId(2)).unwrap();
    assert_eq!(told.len(), 1);
    let sent = told[0].word.sent.as_ref().unwrap();
    assert_eq!(
        (sent.card, &sent.brief.added[..]),
        (offer.id, &[settled.to_owned()][..])
    );
    let came = l.act_offer(offer.id).unwrap().choice.unwrap().came;
    assert!(came.unwrap().unwrap().en().starts_with("Told."));

    std::fs::write(d.join("go"), "").unwrap();
    quiet(&helm);
    let told = l.told(TaskId(2)).unwrap().remove(0);
    assert!(told.answered && told.heard.len() == 1, "{told:?}");
    assert_eq!(status(d, 2), TaskStatus::Done);
    // nobody works on it any more: a card like it takes no pick, and nothing goes on record
    let late = helm.moot("/tell task/2 anything");
    assert_eq!(
        late.as_ref().map(Phrase::en),
        Some("nobody works on it any more")
    );
}
