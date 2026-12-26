//! What a crew can read of the talk its work came from, against `spec/TalkBehind.tla`, and what is
//! passed on to it from a talk while it works (`spec/PassedOn.tla`).
//!
//! `MODEL_STEPS` (default 400) and `MODEL_SEED` override the walk.

use std::path::Path;
use std::rc::Rc;

use serde_json::{Value, json};
use theseus_host::canon::Canon;
use theseus_host::ledger::{
    Attempt, EntryKind, Ledger, MessageId, NewRun, NewTask, Origin, PlankSet, RunId, TaskId,
    TaskStatus,
};
use theseus_host::{Completion, Engine, Grant, Launch, RunOutcome, host_functions};

struct Ship {
    e: Engine,
    calls: usize,
}

fn new_run(task: TaskId) -> NewRun {
    NewRun {
        task,
        origin: Origin::Waking,
        role: "crew".into(),
        model: "mock".into(),
        plank_set: PlankSet::default(),
        world: None,
    }
}

impl Ship {
    fn new(dir: &Path) -> Ship {
        let mut e = Engine::new(Ledger::open(&dir.join("ledger.db")).unwrap());
        e.grant = Grant::only(host_functions());
        Ship { e, calls: 0 }
    }

    /// Runs `code` as a script of `run`.
    fn start(&mut self, run: RunId, code: &str) -> RunOutcome {
        self.calls += 1;
        let launch = Launch {
            code: code.into(),
            origin: Origin::Waking,
            role: "theseus".into(),
            model: Some("mock".into()),
            run_id: None,
        };
        let id = self.e.start_call(launch, run, &format!("c{}", self.calls));
        self.e.run(id.unwrap()).unwrap()
    }

    fn does(&mut self, run: RunId, code: &str) -> Value {
        returned(self.start(run, code))
    }

    /// The message, and the run that answers it, still open.
    fn say(&self, talk: TaskId, text: &str, pasted: &[&str]) -> (MessageId, RunId) {
        let l = &self.e.ledger;
        let pasted: Vec<_> = pasted.iter().map(|&p| p.to_owned()).collect();
        let m = l.say_with(talk, text, None, &[], None, &pasted).unwrap();
        let run = l.create_reply(m, &new_run(talk), &Attempt::default());
        (m, run.unwrap())
    }

    fn answers(&self, run: RunId, text: &str) {
        let said = json!({ "role": "assistant", "content": [
            { "type": "thinking", "thinking": "not said" }, { "type": "text", "text": text }] });
        let end = json!({ "reason": "stop" });
        let l = &self.e.ledger;
        l.append_session(run, &[(EntryKind::Message, said), (EntryKind::End, end)])
            .unwrap();
    }

    /// The crew that works on `task`.
    fn crew(&self, task: TaskId) -> RunId {
        self.e.ledger.create_run(&new_run(task)).unwrap()
    }
}

fn returned(outcome: RunOutcome) -> Value {
    match outcome {
        RunOutcome::Done {
            completion: Completion::Return(v),
            ..
        } => v,
        other => panic!("expected a return, got {other:?}"),
    }
}

fn task_of(v: &Value) -> TaskId {
    TaskId(v.as_str().unwrap()[5..].parse().unwrap())
}

const PROPOSE: &str = "return await thread.propose({ title: 'Work', brief: { added: ['It.'] } });";
/// Runs `f` and returns what it threw.
const WHY: &str = "const why = async (f: any) => { try { await f(); return 'ran'; } catch (e: any) { return e.message; } };";

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn env(name: &str, default: u64) -> u64 {
    std::env::var(name).map_or(default, |v| v.parse().unwrap())
}

/// TalkBehind.tla `PageOf`, with what `search` leaves of a talk.
fn page(
    talk: &[(MessageId, usize)],
    offered: MessageId,
    before: Option<MessageId>,
    after: Option<MessageId>,
    limit: usize,
    search: Option<usize>,
) -> Value {
    let found = talk
        .iter()
        .filter(|(_, n)| search.is_none_or(|s| n % 3 == s));
    let found: Vec<_> = found.map(|(m, _)| *m).collect();
    let goes = |m: &&MessageId| match (before, after) {
        (Some(b), _) => **m < b,
        (_, Some(a)) => **m > a,
        _ => search.is_some() || **m <= offered,
    };
    let mut near: Vec<_> = found.iter().filter(goes).copied().collect();
    match after {
        Some(_) => near.truncate(limit),
        None => drop(near.drain(..near.len().saturating_sub(limit))),
    }
    let earlier = match (near.first(), after) {
        (Some(first), _) => found.iter().filter(|m| *m < first).count(),
        (None, Some(_)) => found.len(),
        (None, None) => 0,
    };
    json!({
        "offered": offered.to_string(),
        "ids": near.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "later": near.iter().map(|m| *m > offered).collect::<Vec<_>>(),
        "earlier": earlier,
        "further": found.len() - earlier - near.len(),
    })
}

#[test]
fn a_crew_reads_the_pages_that_the_spec_says() {
    let mut rng = Rng(env("MODEL_SEED", 0x7a1c_b0d1).max(1));
    let dir = tempfile::tempdir().unwrap();
    let mut s = Ship::new(dir.path());
    let open = |s: &Ship| s.e.ledger.open_conversation("Talk", "world.md").unwrap();
    let talks = [open(&s), open(&s)];
    let mut said: [Vec<(MessageId, usize)>; 2] = Default::default();
    // each with the talk and the message that it was offered in, when it was
    let mut work: Vec<(TaskId, Option<(usize, MessageId)>)> = Vec::new();
    let (mut pages, mut none, mut later, mut words) = (0, 0, 0, 0);
    for n in 0..env("MODEL_STEPS", 400) as usize {
        let c = rng.below(2);
        match rng.below(8) {
            0 | 1 => {
                let (m, run) = s.say(talks[c], &format!("message {n} word{}", n % 3), &[]);
                said[c].push((m, n));
                if rng.below(3) == 0 {
                    let offer = PROPOSE.replace("Work", &format!("Work {n}"));
                    let task = task_of(&s.does(run, &offer));
                    s.e.ledger.decide_offer(task, true).unwrap();
                    work.push((task, Some((c, m))));
                }
                s.answers(run, &format!("answer {n}"));
            }
            2 if rng.below(4) == 0 => {
                let task =
                    s.e.ledger
                        .order_task(talks[c], "Ordered", "world.md", "crew");
                work.push((task.unwrap(), None));
            }
            // a part of work, or a new try of it
            3 if !work.is_empty() => {
                let (of, from) = work[rng.below(work.len())];
                let l = &s.e.ledger;
                let new = match rng.below(2) {
                    0 => l.create_task(&NewTask {
                        title: "Part".into(),
                        serves: "world.md".into(),
                        status: TaskStatus::Active,
                        parent: Some(of),
                        created_by: None,
                    }),
                    _ => {
                        let whole = l.task(of).unwrap().parent;
                        if !talks.iter().any(|t| Some(*t) == whole) || l.tried(of).unwrap() {
                            continue;
                        }
                        l.set_task_status(of, TaskStatus::Failed).unwrap();
                        l.try_again(of, false)
                    }
                };
                work.push((new.unwrap(), from));
            }
            4.. if !work.is_empty() => {
                let (task, from) = work[rng.below(work.len())];
                let run = s.crew(task);
                let Some((c, offered)) = from else {
                    let v = s.does(run, "return await thread.talk();");
                    let empty =
                        json!({ "offered": null, "entries": [], "earlier": 0, "further": 0 });
                    assert_eq!(v, empty);
                    none += 1;
                    continue;
                };
                let id = |rng: &mut Rng| said[c][rng.below(said[c].len())].0;
                let (before, after) = match rng.below(3) {
                    0 => (Some(id(&mut rng)), None),
                    1 => (None, Some(id(&mut rng))),
                    _ => (None, None),
                };
                let limit = 1 + rng.below(4);
                let search = (rng.below(3) == 0).then(|| rng.below(3));
                let mut o = json!({ "limit": limit });
                for (key, at) in [("before", before), ("after", after)] {
                    if let Some(at) = at {
                        o[key] = json!(at.to_string());
                    }
                }
                if let Some(word) = search {
                    o["search"] = json!(format!("WORD{word}  message"));
                    words += 1;
                }
                let v = s.does(
                    run,
                    &format!(
                        "const p = await thread.talk({o});
                         for (const e of p.entries) if (e.theseus !== e.person.replace('message', 'answer').split(' ').slice(0, 2).join(' ')) throw new Error(JSON.stringify(e));
                         return {{ offered: p.offered, ids: p.entries.map(e => e.id), later: p.entries.map(e => e.later === true), earlier: p.earlier, further: p.further }};"
                    ),
                );
                let expected = page(&said[c], offered, before, after, limit, search);
                assert_eq!(v, expected, "{o} for {task}");
                pages += 1;
                later += usize::from(v["later"].as_array().unwrap().contains(&json!(true)));
            }
            _ => {}
        }
    }
    println!("{pages} pages, {later} with later messages, {words} searched, {none} without a talk");
    assert!([pages, later, words, none].iter().all(|n| *n > 1));
}

/// TalkBehind.tla `SameAgain`, `OnlyItsTalk` and `LaterIsMarked`, in a script that is cut off
/// between two reads; and what each entry holds.
#[test]
fn a_script_that_goes_on_is_given_the_page_it_had() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Ship::new(dir.path());
    let open = |s: &Ship| s.e.ledger.open_conversation("Talk", "world.md").unwrap();
    let (other, talk) = (open(&s), open(&s));
    let (elsewhere, run) = s.say(other, "A secret of another talk", &[]);
    s.answers(run, "I see.");
    let page = "Chart rules\nalways use red";
    let text = format!("Make the chart calm. Look: {page}");
    let (first, run) = s.say(talk, &text, &[page]);
    s.answers(run, "Two colours at most, then?");
    let (offer, run) = s.say(talk, "Yes. Do it.", &[]);
    let task = task_of(&s.does(run, PROPOSE));
    s.e.ledger.decide_offer(task, true).unwrap();
    s.answers(run, "It is on the card.");

    let crew = s.crew(task);
    let code = format!(
        "{WHY}
         const had = await thread.talk();
         const goes = await petition.ask({{ question: 'Go on?' }});
         const more = await thread.talk({{ after: had.offered!, limit: 5 }});
         return {{ had, goes, more,
           elsewhere: await why(() => thread.talk({{ before: '{elsewhere}' }})),
           none: await why(() => thread.talk({{ before: 'talk/99' }})),
           both: await why(() => thread.talk({{ before: 'talk/2', after: 'talk/2' }})),
           shape: await why(() => (thread as any).talk({{ page: 2 }})),
           many: await why(() => thread.talk({{ limit: 0 }})) }};"
    );
    let RunOutcome::Parked { petition, .. } = s.start(crew, &code) else {
        panic!("it waits for an answer");
    };
    let (_, run) = s.say(talk, "And no legend.", &[]);
    s.answers(run, "Noted.");
    let (last, _) = s.say(talk, "Hm.", &[]);
    let execution = s.e.ledger.petition(petition).unwrap().execution;
    s.e.answer(petition, "yes").unwrap();
    let v = returned(s.e.run(execution).unwrap());

    assert_eq!(v["had"]["offered"], offer.to_string());
    let entries = v["had"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2, "as it was when it was read: {entries:?}");
    assert_eq!(entries[0]["id"], first.to_string());
    assert_eq!(entries[0]["person"], "Make the chart calm. Look: […]");
    assert_eq!(entries[0]["pasted"], json!([page]));
    assert_eq!(entries[0]["theseus"], "Two colours at most, then?");
    assert_eq!(entries[1].get("later"), None);
    assert_eq!(
        (&v["had"]["earlier"], &v["had"]["further"]),
        (&json!(0), &json!(0))
    );
    let more = v["more"]["entries"].as_array().unwrap();
    assert_eq!(more[0]["person"], "And no legend.");
    assert!(more.iter().all(|e| e["later"] == true), "{more:?}");
    assert_eq!(more[1]["id"], last.to_string());
    assert_eq!(more[1]["theseus"], Value::Null, "it is being answered");
    for (key, says) in [
        ("elsewhere", "not a message of the talk"),
        ("none", "not a message of the talk"),
        ("both", "not both"),
        ("shape", "thread.talk takes"),
        ("many", "from 1 to 100"),
    ] {
        let why = v[key].as_str().unwrap();
        assert!(
            why.contains(says) && !why.contains("secret"),
            "{key}: {why}"
        );
    }
}

/// A long page is not cut inside a message: it ends before one, and says that there is more.
#[test]
fn a_long_page_ends_between_two_messages() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Ship::new(dir.path());
    let talk = s.e.ledger.open_conversation("Talk", "world.md").unwrap();
    for _ in 0..3 {
        let (_, run) = s.say(talk, &"long ".repeat(5_000), &[]);
        s.answers(run, "Yes.");
    }
    let (_, run) = s.say(talk, &"longer ".repeat(10_000), &[]);
    let task = task_of(&s.does(run, PROPOSE));
    s.answers(run, "Yes.");
    s.e.ledger.decide_offer(task, true).unwrap();
    let crew = s.crew(task);
    let v = s.does(
        crew,
        "const a = await thread.talk();
         const b = await thread.talk({ before: a.entries[0].id });
         return [a, b].map(p => [p.entries.length, p.earlier, p.further, p.entries[0].person.length]);",
    );
    assert_eq!(v, json!([[1, 3, 0, 70_000], [1, 2, 1, 25_000]]));
}

/// PassedOn.tla `Offer`: what goes on the card is what they said and what Theseus adds, apart; it
/// tells the crew something new, and is not offered twice.
#[test]
fn a_conclusion_goes_on_a_card_for_the_crew_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Ship::new(dir.path());
    let root = dir.path().join("world");
    std::fs::create_dir(&root).unwrap();
    let page = "---\ntype: World\ntitle: Charts\ntheseus:\n  vision: Clear charts.\n---\n";
    std::fs::write(root.join("world.md"), page).unwrap();
    s.e.canon = Some(Rc::new(Canon::open(root).unwrap()));
    let talk = s.e.ledger.open_conversation("Talk", "world.md").unwrap();
    let (_, run) = s.say(talk, "Draw the chart", &[]);
    let task = task_of(&s.does(run, PROPOSE));
    s.answers(run, "On the card.");
    s.e.ledger.decide_offer(task, true).unwrap();
    let (said, run) = s.say(talk, "It should be calm. Not one more colour.", &[]);
    let v = s.does(
        run,
        &format!(
            "{WHY}
             const tell = (o: any) => bridge.offer({{ do: 'tell', task: '{task}', ...o }});
             const out: any = {{ nothing: await why(() => tell({{}})),
               shape: await why(() => tell({{ added: [1] }})),
               known: await why(() => tell({{ added: [' it '] }})),
               theirs: await why(() => tell({{ said: ['use blue'], added: ['x'] }})),
               long: await why(() => tell({{ said: ['calm'], added: ['a'.repeat(6000)] }})) }};
             out.card = await tell({{ said: ['one more colour'], added: ['Two colours, and no legend.'] }});
             out.twice = await why(() => tell({{ added: ['two colours,  and no legend'] }}));
             out.asked = await why(() => tell({{ added: ['Two colours, and no legend.'], again: true }}));
             return out;"
        ),
    );
    for (key, says) in [
        ("nothing", "needs `said`"),
        ("shape", "a list of strings"),
        ("known", "told this already"),
        ("theirs", "did not say \"use blue\""),
        ("long", "take out 4 or more"),
        ("twice", "a card of this answer offers that already"),
        ("asked", "a card of this answer offers that already"),
    ] {
        let why = v[key].as_str().unwrap();
        assert!(why.contains(says), "{key}: {why}");
    }
    let card = s.e.ledger.act_offers(talk).unwrap().pop().unwrap();
    let option = &card.options[0];
    assert_eq!(option.says.en(), "Tell the crew of “Work”");
    let tells = option.tells.as_ref().unwrap();
    assert_eq!(tells.task, task);
    assert_eq!(tells.brief.said[0].message, said);
    assert_eq!(tells.brief.said[0].words, "Not one more colour.");
    assert_eq!(tells.brief.added, ["Two colours, and no legend."]);
    s.answers(run, "On a card.");
    assert!(
        s.e.ledger.words_to(task).unwrap().is_empty(),
        "nobody picked it"
    );

    // not once more, but when they ask for it
    let (_, run) = s.say(talk, "Tell it now", &[]);
    let v = s.does(
        run,
        &format!(
            "{WHY}
             const tell = (o: any) => bridge.offer({{ do: 'tell', task: '{task}', added: ['Two colours, and no legend.'], ...o }});
             return [await why(() => tell({{}})), await why(() => tell({{ again: true }}))];"
        ),
    );
    assert!(v[0].as_str().unwrap().contains("did not pick it"), "{v}");
    assert_eq!(v[1], "ran");
    let card = s.e.ledger.act_offers(talk).unwrap().pop().unwrap();
    let came = s.e.ledger.pass_on(card.id, 0, &"Told.".into()).unwrap();
    assert_eq!(came, Ok("Told.".into()));
    let word = s.e.ledger.words_to(task).unwrap().remove(0);
    assert_eq!(word.text, "Theseus added: Two colours, and no legend.");
}
