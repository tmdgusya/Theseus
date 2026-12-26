//! Work offered anew: once they want it changed, the earlier card starts nothing, whoever tries.
//! Work offered beside other work: a pick is for its own card.

use super::crews::{status, until};
use super::*;

const LETTER: &str = "Write to 김서연";

/// A script that offers `task`, and what Theseus says beside the card.
fn offer(task: &str, says: &str) -> [Value; 2] {
    let code = format!(
        "try {{ return await thread.propose({task}); }} catch (e: any) {{ return `no: ${{e.message}}`; }}"
    );
    [json!({ "run": [code] }), json!({ "text": says })]
}

fn talks(answers: Vec<[Value; 2]>) -> tempfile::TempDir {
    let dir = world(&[
        ("theseus", &plays("voice.json")),
        ("crew", &plays("crew.json")),
    ]);
    let d = dir.path();
    let mut turns_of = answers.concat();
    turns_of.extend((0..6).map(|_| json!({ "text": "All right." })));
    turns(d, "voice.json", Value::from(turns_of));
    let done = "report({ status: 'done', summary: 'It is written.' });";
    turns(d, "crew.json", json!([{ "run": [done] }]));
    dir
}

/// What the scripts of the talk returned, and what the model was told beside it.
fn returned(l: &Ledger) -> String {
    let mut out = String::new();
    for run in l.runs_of(TaskId(1)).unwrap() {
        for entry in l.session(run.id).unwrap() {
            out.push_str(&entry.body.to_string());
        }
    }
    out
}

/// "아 메모 얘기는 하지마": the card with the condition takes the place of the one without it, named
/// or, when the model forgets, by its title. One pick does the work once, as they last said it.
#[test]
fn the_card_that_was_changed_neither_starts_nor_comes_back() {
    for named in [true, false] {
        let first = format!("{{ title: '{LETTER}', role: 'crew' }}");
        let (title, replaces) = match named {
            true => ("Write to 김서연 without the memo", "replaces: 'task/2'"),
            false => (LETTER, ""),
        };
        let changed = format!(
            "{{ title: '{title}', role: 'crew', brief: {{ said: ['메모 얘기는 하지마'] }}, {replaces} }}"
        );
        let dir = talks(vec![
            offer(&first, "It is on the card."),
            offer(&changed, "The memo stays out."),
        ]);
        let d = dir.path();
        let mut b = Bridged::new(d, helm(d, None, Mode::Pilot));
        b.say("write to 김서연");
        b.until(" Start it ");
        b.say("아 메모 얘기는 하지마");
        b.until("replaced by the card below");
        let screen = b.until("The memo stays out.");
        // the test's screen loses Hangul that moves by one column, so the words are read here
        let agreed = ledger(d).agreed(TaskId(3)).unwrap().brief;
        assert_eq!(agreed.said[0].words, "아 메모 얘기는 하지마");
        assert!(screen.contains("replaced by the card below"), "{screen}");
        assert_eq!(screen.matches(" Start it ").count(), 1, "{screen}");
        assert_eq!(status(d, 2), TaskStatus::Replaced);
        let told = returned(&ledger(d));
        assert!(told.contains("task/3 took the place of task/2"), "{told}");

        b.press(KeyCode::Right);
        b.press(KeyCode::Enter);
        let screen = b.until("It is written.");
        assert_eq!(screen.matches(" Start it ").count(), 0, "{screen}");
        assert_eq!(status(d, 3), TaskStatus::Done);
        // nor does it come back after the next thing they say
        b.say("thanks");
        let screen = b.until("All right.");
        assert_eq!(screen.matches(" Start it ").count(), 0, "{screen}");

        // by hand, from a command line, by a pick made on a screen that was drawn before
        let mut helm = helm(d, None, Mode::Pilot);
        let no = |why: Phrase| {
            let why = why.en();
            assert!(why.contains("was replaced by the newer card"), "{why}");
            assert!(why.contains(title) && why.contains("task/3"), "{why}");
        };
        no(helm.submit("/start task/2").unwrap_err());
        no(helm.decide(TaskId(2), true, false).unwrap_err());
        no(helm.decide(TaskId(2), true, true).unwrap_err());
        let setup = &helm.ctx.setup;
        no(talk::start_offer(setup, &d.join("world"), TaskId(2), None)
            .unwrap_err()
            .why);
        assert_eq!(
            helm.ctx.moot(&Said::parse("/start task/2")).unwrap().en(),
            "a newer card took its place"
        );
        assert!(ledger(d).runs_of(TaskId(2)).unwrap().is_empty());
        assert_eq!(ledger(d).tasks(TaskStatus::Done).unwrap().len(), 1);
    }
}

/// Yolo starts what waits as soon as a crew has room, and never what was replaced while it waited.
#[test]
fn yolo_starts_only_the_newer_of_two_offers() {
    let dir = talks(vec![
        offer(&format!("{{ title: '{LETTER}', role: 'crew' }}"), "Here."),
        offer(
            "{ title: 'Write it short', role: 'crew', replaces: ['task/2'] }",
            "Changed.",
        ),
    ]);
    let d = dir.path();
    let mut helm = helm_as(
        d,
        None,
        Standing::new(Mode::Yolo, Some("--autonomy".into())),
    );
    let seat = helm.ctx.setup.fleet.seat(TaskId(2), 4).ok().unwrap();
    helm.submit("write to 김서연").unwrap();
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Proposed);
    helm.submit("make it short").unwrap();
    until("the newer one is done", || {
        ledger(d).task(TaskId(3)).is_ok() && status(d, 3) == TaskStatus::Done
    });
    // there is room for the older one now
    drop(seat);
    helm.ctx.yolo(true);
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Replaced);
    assert!(ledger(d).runs_of(TaskId(2)).unwrap().is_empty());
}

/// They started it while the answer that changes it was still being given: then there is nothing to
/// replace, no second crew sets out on the same work, and Theseus is told to offer a stop.
#[test]
fn work_they_started_meanwhile_is_not_offered_a_second_time() {
    for changed in [
        "{ title: 'Write it short', role: 'crew', replaces: 'task/2' }".to_owned(),
        format!("{{ title: '{LETTER}', role: 'crew' }}"),
    ] {
        let dir = talks(vec![
            offer(&format!("{{ title: '{LETTER}', role: 'crew' }}"), "Here."),
            offer(&changed, "It is under way already."),
        ]);
        let d = dir.path();
        let mut helm = helm(d, None, Mode::Pilot);
        helm.submit("write to 김서연").unwrap();
        quiet(&helm);
        ledger(d).decide_offer(TaskId(2), true).unwrap();
        helm.submit("make it short").unwrap();
        until("both are answered", || {
            returned(&ledger(d)).contains("It is under way already.")
        });
        let l = ledger(d);
        assert!(returned(&l).contains("ffer to stop it"), "{}", returned(&l));
        assert!(l.tasks(TaskStatus::Proposed).unwrap().is_empty());
        assert_eq!(status(d, 2), TaskStatus::Active);
    }
}

/// Other work, though its title is near, stays open in its place: the model is told of it, it does
/// not push itself to the box, and Work has it with its buttons.
#[test]
fn other_work_stays_open_where_it_is_and_under_work() {
    let dir = talks(vec![
        offer("{ title: 'Write to 정유나', role: 'crew' }", "The first."),
        offer(
            &format!("{{ title: '{LETTER}', role: 'crew' }}"),
            "The second.",
        ),
    ]);
    let d = dir.path();
    let mut b = Bridged::new(d, helm(d, None, Mode::Pilot));
    b.say("write to 정유나");
    b.until(" Start it ");
    b.say("and to 김서연");
    b.until("The second.");
    let told = returned(&ledger(d));
    assert!(
        told.contains("Still open on earlier cards: task/2 “Write to 정유나”"),
        "{told}"
    );
    b.press(KeyCode::Right);
    b.press(KeyCode::Enter);
    b.until("It is written.");
    b.say("thanks");
    b.until("All right.");
    let screen = b.screen();
    assert!(!screen.contains("its card is below"), "{screen}");
    // the first is still where it was offered
    assert_eq!(status(d, 2), TaskStatus::Proposed);

    b.say("/open work");
    let screen = b.until("not started");
    assert!(screen.contains("Write to 정유나"), "{screen}");
    while !b.screen().contains(" Start it ") {
        b.press(KeyCode::Down);
    }
    b.press(KeyCode::Right);
    // the list has its title alone, so its page comes first
    b.press(KeyCode::Enter);
    b.until("Enter do it");
    assert_eq!(status(d, 2), TaskStatus::Proposed);
    b.press(KeyCode::Enter);
    until("it is done too", || status(d, 2) == TaskStatus::Done);
}

/// "Start both": a card for each, so picking one leaves the other open.
#[test]
fn two_starts_are_two_cards_and_a_pick_closes_its_own() {
    let both = "await thread.propose({ title: 'Write to 정유나', role: 'crew' });
        await thread.propose({ title: 'Write to 김서연', role: 'crew' });";
    let starts = "const no: string[] = [];
        try { await bridge.offer([{ do: 'start', with: 'task/2' }, { do: 'start', with: 'task/3' }]); }
        catch (e: any) { no.push(e.message); }
        await bridge.offer({ do: 'start', with: 'task/2' });
        await bridge.offer({ do: 'start', with: 'task/3' });
        return no;";
    let dir = talks(vec![
        [json!({ "run": [both] }), json!({ "text": "Two." })],
        [json!({ "text": "Yes." }), json!({ "text": "Indeed." })],
        [json!({ "run": [starts] }), json!({ "text": "Pick them." })],
    ]);
    let d = dir.path();
    let mut helm = helm(d, None, Mode::Pilot);
    for line in ["write to both", "nice day", "is it", "start both then"] {
        helm.submit(line).unwrap();
        quiet(&helm);
    }
    let l = ledger(d);
    let told = returned(&l);
    assert!(
        told.contains("start takes a card for each piece of work"),
        "{told}"
    );
    let cards = l.act_offers(TaskId(1)).unwrap();
    assert_eq!(cards.len(), 2);
    helm.choose(cards[0].id, Some(0)).unwrap();
    quiet(&helm);
    assert_eq!(status(d, 2), TaskStatus::Done);
    assert_eq!(status(d, 3), TaskStatus::Proposed);
    let cards = l.act_offers(TaskId(1)).unwrap();
    assert!(cards[0].choice.is_some() && cards[1].choice.is_none());
}
