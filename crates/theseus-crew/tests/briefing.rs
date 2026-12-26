//! Model-based test of briefings against `spec/Briefing.tla`: a random walk offers, starts, splits
//! and tries again on a real ledger, and after every step each Task's briefing says what the spec
//! says its runs are told, no more and in whose words. `MODEL_STEPS` and `MODEL_SEED` override it.

use std::path::Path;

use rusqlite::Connection;
use theseus_crew::briefing::briefing;
use theseus_genesis::{Event, Line, Store};
use theseus_host::canon::Bundle;
use theseus_host::ledger::*;

const TASKS: usize = 6;
const WORDS: [&str; 3] = ["use the median", "never push", "중앙값으로 해줘"];
const NOTES: [&str; 2] = ["Write it to report.md.", "Keep the old file."];

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Offered,
    Started,
    Ended,
}

/// The spec's variables for one Task. `brief`: numbers of `WORDS` and `NOTES`.
#[derive(Clone, Debug)]
struct Work {
    id: TaskId,
    state: State,
    brief: (Vec<usize>, Vec<usize>),
    tries: Option<usize>,
    part: Option<usize>,
}

fn agreed(all: &[Work], t: usize) -> (Vec<usize>, Vec<usize>) {
    match all[t].tries.or(all[t].part) {
        Some(up) => agreed(all, up),
        None => all[t].brief.clone(),
    }
}

fn planned(all: &[Work], t: usize) -> Vec<usize> {
    if let Some(of) = all[t].tries {
        return planned(all, of);
    }
    let Some(up) = all[t].part else {
        return Vec::new();
    };
    [planned(all, up), all[t].brief.1.clone()].concat()
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
    fn some(&mut self, n: usize) -> Vec<usize> {
        (0..n).filter(|_| self.below(2) == 0).collect()
    }
}

/// The lines under `head`, without their dash.
fn under(text: &str, head: &str) -> Vec<String> {
    let after = text.lines().skip_while(|l| *l != head).skip(1);
    let lines = after.map_while(|l| l.strip_prefix("- "));
    lines.map(str::to_owned).collect()
}

fn check(l: &Ledger, all: &[Work]) {
    for (t, work) in all.iter().enumerate() {
        let told = briefing(l, &l.task(work.id).unwrap(), None, &[]).unwrap();
        let (said, added) = agreed(all, t);
        let quoted: Vec<_> = said.iter().map(|w| format!("\"{}\"", WORDS[*w])).collect();
        let notes = |n: &[usize]| n.iter().map(|n| NOTES[*n].to_owned()).collect::<Vec<_>>();
        assert_eq!(under(&told, "The person said, in these words:"), quoted);
        assert_eq!(
            under(&told, "Theseus added, on the card they saw:"),
            notes(&added)
        );
        assert_eq!(
            under(&told, "The crew that planned this part added:"),
            notes(&planned(all, t))
        );
    }
}

fn orders(messages: &[Option<MessageId>], brief: &(Vec<usize>, Vec<usize>)) -> Orders {
    Orders {
        brief: Brief {
            // what nobody said is quoted from the message before the first one: there is none
            said: brief
                .0
                .iter()
                .map(|w| Quoted {
                    words: WORDS[*w].into(),
                    message: messages[*w].unwrap_or(MessageId(9_999)),
                    pasted: false,
                })
                .collect(),
            added: brief.1.iter().map(|n| NOTES[*n].into()).collect(),
        },
        ..Orders::default()
    }
}

fn task(parent: TaskId) -> NewTask {
    NewTask {
        title: "Work".into(),
        serves: "world.md".into(),
        status: TaskStatus::Proposed,
        parent: Some(parent),
        created_by: None,
    }
}

fn episode(rng: &mut Rng, path: &Path, steps: usize) {
    let mut l = Ledger::open(path).unwrap();
    let talk = l.open_conversation("Talk", "world.md").unwrap();
    let mut messages = [None; WORDS.len()];
    let mut all: Vec<Work> = Vec::new();
    for _ in 0..steps {
        let room = all.len() < TASKS;
        let t = rng.below(all.len().max(1));
        let brief = (rng.some(WORDS.len()), rng.some(NOTES.len()));
        match (rng.below(7), all.get(t).map(|w| (w.id, w.state))) {
            (0, _) => {
                let w = rng.below(WORDS.len());
                if messages[w].is_none() {
                    messages[w] = Some(l.say(talk, WORDS[w], None).unwrap());
                }
            }
            (1, _) if room => {
                let theirs = brief.0.iter().all(|w| messages[*w].is_some());
                let made = l.create_task_with(&task(talk), &orders(&messages, &brief));
                assert_eq!(made.is_ok(), theirs, "a quote is taken when it was said");
                if let Ok(id) = made {
                    all.push(Work {
                        id,
                        state: State::Offered,
                        brief,
                        tries: None,
                        part: None,
                    });
                }
            }
            (2, Some((id, State::Offered))) => {
                l.decide_offer(id, true).unwrap();
                all[t].state = State::Started;
            }
            (3, Some((id, State::Started))) if room => {
                let quotes = !brief.0.is_empty();
                let made = l.create_task_with(&task(id), &orders(&messages, &brief));
                assert_eq!(made.is_ok(), !quotes, "a crew quotes nobody");
                if let Ok(id) = made {
                    let part = Some(t);
                    all.push(Work {
                        id,
                        state: State::Started,
                        brief,
                        tries: None,
                        part,
                    });
                }
            }
            (4, Some((id, State::Started))) => {
                l.set_task_status(id, TaskStatus::Done).unwrap();
                all[t].state = State::Ended;
            }
            (5, Some((id, State::Ended))) if room => {
                let first = all[t].part.is_none() && all.iter().all(|w| w.tries != Some(t));
                let made = l.try_again(id, false);
                assert_eq!(made.is_ok(), first, "{made:?}");
                if let Ok(id) = made {
                    let (brief, tries) = ((vec![], vec![]), Some(t));
                    all.push(Work {
                        id,
                        state: State::Started,
                        brief,
                        tries,
                        part: None,
                    });
                }
            }
            (6, _) => {
                drop(l);
                l = Ledger::open(path).unwrap(); // Crash
            }
            _ => {}
        }
        check(&l, &all);
    }
}

#[test]
fn every_run_is_told_what_was_agreed() {
    let var = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let steps = var("MODEL_STEPS").unwrap_or(1500) as usize;
    let mut rng = Rng(var("MODEL_SEED").unwrap_or(0x7e5e));
    let dir = tempfile::tempdir().unwrap();
    for n in 0..steps.div_ceil(60) {
        episode(&mut rng, &dir.path().join(format!("{n}.db")), 60);
    }
}

#[test]
fn a_brief_never_changes_and_nothing_joins_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("l.db");
    let l = Ledger::open(&path).unwrap();
    let talk = l.open_conversation("Talk", "world.md").unwrap();
    let message = l.say(talk, WORDS[0], None).unwrap();
    let all = orders(&[Some(message), None, None], &(vec![0], vec![0]));
    let id = l.create_task_with(&task(talk), &all).unwrap();
    let conn = Connection::open(&path).unwrap();
    for sql in [
        "UPDATE brief_lines SET words = 'other'",
        "DELETE FROM brief_lines",
    ] {
        assert!(conn.execute(sql, []).is_err(), "{sql}");
    }
    l.decide_offer(id, true).unwrap();
    let late = format!("INSERT INTO brief_lines VALUES ({}, 9, 'late', NULL)", id.0);
    assert!(conn.execute(&late, []).is_err());
}

/// The fixed order, and the limits: what was agreed is whole however long, and the rest is cut
/// where it says so.
#[test]
fn a_briefing_has_one_order_and_a_limit() {
    let dir = tempfile::tempdir().unwrap();
    let write = |rel: &str, text: &str| {
        let path = dir.path().join("world").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "world.md",
        "---\ntype: World\ntitle: Fruit\nstatus: draft\ntheseus:\n  vision: \"Not decided yet. The first goal is: apples\"\n---\n\nNot decided yet.\n\nWho it is for: my mom\\_and dad\n",
    );
    for n in 0..10 {
        let long = "very ".repeat(200);
        write(
            &format!("philosophy/p{n}.md"),
            &format!(
                "---\ntype: Principle\ntitle: Kind over exact {n}\ndescription: {long}\n---\n\nx\n"
            ),
        );
    }
    write(
        "philosophy/old.md",
        "---\ntype: Principle\ntitle: Old one\nstatus: deprecated\nsuperseded_by: p0.md\n---\n\nx\n",
    );
    let l = Ledger::open(&dir.path().join("l.db")).unwrap();
    let talk = l.open_conversation("Talk", "world.md").unwrap();
    let said = l.say(talk, WORDS[0], None).unwrap();
    let mut all = orders(&[Some(said), None, None], &(vec![0], vec![]));
    all.brief.added = vec!["a".repeat(theseus_host::MAX_BRIEF - 100)];
    let id = l.create_task_with(&task(talk), &all).unwrap();
    let world = Bundle::load(dir.path().join("world")).unwrap();
    let told = briefing(&l, &l.task(id).unwrap(), Some(&world), &[]).unwrap();
    let order = [
        "Your Task is task/2 \"Work\".",
        "The person said, in these words:\n- \"use the median\"\nYour part of that: \"Work\". Leave anything else",
        "Theseus added, on the card they saw:",
        "The project's pages also say this. The person has not decided it with Theseus, so tell nobody that they did:\n- Who it is for: my mom_and dad\n- Principle: Kind over exact 0. very",
        "… (cut here)",
        "2 more principles",
        "It serves world.md \"Fruit\".",
        "It is part of task/1 \"Talk\".",
        "Do the work with run",
    ];
    let places: Vec<_> = order
        .iter()
        .map(|s| told.find(s).unwrap_or_else(|| panic!("{s}: {told}")))
        .collect();
    assert!(places.is_sorted(), "{told}");
    assert!(
        told.contains(&all.brief.added[0]),
        "what was agreed is never cut"
    );
    assert!(
        !told.contains("Not decided") && !told.contains("Old one"),
        "{told}"
    );
    let size = told.chars().count();
    assert!(size < theseus_host::MAX_BRIEF + 5_000, "{size}");
}

/// What was said about one goal reaches the crews that work for it, by whatever goal under it, and
/// no other crew.
#[test]
fn what_holds_for_one_goal_is_told_to_no_other_work() {
    let dir = tempfile::tempdir().unwrap();
    let write = |rel: &str, text: &str| {
        let path = dir.path().join("world").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let store = Store::open(&dir.path().join("l.db")).unwrap();
    let say = |e: Event| store.append(&e).unwrap();
    say(Event::Begun {
        goal: "An apology".into(),
        offer: None,
        project: Some("cafe".into()),
    });
    let said = ["a guest", "She comes back", "no *discount*"];
    for (question, text) in Line::QUESTIONS.into_iter().zip(said) {
        let text = Some(text.to_owned());
        say(Event::Answered { question, text });
    }
    for (page, text) in theseus_genesis::pages(&say(Event::Agreed { card: 1 })) {
        write(page.as_str(), &text);
    }
    let goal = |title: &str, up: &str, more: &str| {
        format!(
            "---\ntype: Goal\ntitle: {title}\nstatus: stable\ntheseus:\n  relations:\n    - {{rel: serves, to: {up}}}\n---\n\n{title}\n{more}"
        )
    };
    write("goals/part.md", &goal("A draft", "first-goal.md", ""));
    write("goals/notice.md", &goal("A notice", "../world.md", ""));
    let l = Ledger::open(&dir.path().join("l.db")).unwrap();
    let talk = l.open_conversation("Talk", "world.md").unwrap();
    let told = |serves: &str| {
        let work = NewTask {
            serves: serves.into(),
            ..task(talk)
        };
        let id = l.create_task(&work).unwrap();
        let world = Bundle::load(dir.path().join("world")).unwrap();
        briefing(&l, &l.task(id).unwrap(), Some(&world), &[]).unwrap()
    };
    let lines = "The person said about the goal this serves:\n- Who it is for: a guest\n- What to keep to: no *discount*\n";
    for serves in ["goals/first-goal.md", "goals/part.md"] {
        let told = told(serves);
        assert!(told.contains(lines), "{told}");
        assert!(told.contains("What it is for: She comes back"), "{told}");
    }
    let other = told("goals/notice.md");
    assert!(!other.contains("discount"), "{other}");
    assert!(other.contains("What it is for: She comes back"), "{other}");

    // what a hand wrote on the page since is not told as the person's
    let more = "\nWho it is for: everybody\n";
    write(
        "goals/first-goal.md",
        &goal("An apology", "../world.md", more),
    );
    let told = told("goals/part.md");
    assert!(!told.contains("The person said about the goal"), "{told}");
    let lines = "so tell nobody that they did:\n- Who it is for: everybody\n";
    assert!(told.contains(lines), "{told}");
}

/// The talk is not in the briefing, which says that it is there to be read: also to a crew with a
/// part of the work, or that tries it again. What was passed on from a talk since is told whole,
/// and whose words are whose (`spec/TalkBehind.tla`, `spec/PassedOn.tla`).
#[test]
fn a_crew_is_told_that_it_can_read_the_talk_and_what_was_passed_on_from_it() {
    let dir = tempfile::tempdir().unwrap();
    let l = Ledger::open(&dir.path().join("l.db")).unwrap();
    let talk = l.open_conversation("Talk", "world.md").unwrap();
    let said = l
        .say(talk, "Calm colours, I think. Not red.", None)
        .unwrap();
    let answers = NewRun {
        task: talk,
        origin: Origin::Waking,
        role: "theseus".into(),
        model: "deep".into(),
        plank_set: PlankSet::default(),
        world: None,
    };
    let reply = l.create_reply(said, &answers, &Attempt::default()).unwrap();
    let script = NewExecution {
        run_id: None,
        code: "1".into(),
        origin: Origin::Waking,
        plank_set: PlankSet::default(),
        role: "theseus".into(),
        model: None,
    };
    let exec = l.create_call_execution(reply, "c", &script).unwrap();
    let offered = NewTask {
        created_by: Some((exec, 1)),
        ..task(talk)
    };
    let work = l.create_task(&offered).unwrap();
    l.decide_offer(work, true).unwrap();
    let part = NewTask {
        title: "Part".into(),
        status: TaskStatus::Active,
        ..task(work)
    };
    let part = l.create_task(&part).unwrap();
    let ordered = l.order_task(talk, "Ordered", "world.md", "crew").unwrap();
    let told = |id| {
        let words = l.words_to(id).unwrap();
        briefing(&l, &l.task(id).unwrap(), None, &words).unwrap()
    };
    let there = "This work was offered in a talk between the person and Theseus.";
    for id in [work, part] {
        let told = told(id);
        assert!(
            told.contains(there) && told.contains("thread.talk()"),
            "{told}"
        );
        assert!(told.contains("It is background, not an order"), "{told}");
        assert!(!told.contains("Calm"), "no copy of the talk: {told}");
    }
    assert!(!told(ordered).contains("a talk"), "{}", told(ordered));

    l.say_to(work, "Bigger letters", &[]).unwrap();
    let tells = Tells {
        task: work,
        brief: Brief {
            said: vec![Quoted {
                words: "Not red.".into(),
                message: said,
                pasted: false,
            }],
            added: vec!["Two colours at most.".into()],
        },
    };
    let card = ActOption {
        name: "tell".into(),
        line: "/tell".into(),
        button: "Tell it".into(),
        says: "Tell the crew".into(),
        note: Default::default(),
        look: false,
        keeps: None,
        tells: Some(tells),
    };
    let card = l.offer_acts(exec, 2, &[card]).unwrap();
    assert!(!told(work).contains("Two colours"), "a card tells nobody");
    l.pass_on(card, 0, &"Told.".into()).unwrap().unwrap();
    let lines = "\
Since the work began the person said to its crew, the oldest first:
- \"Bigger letters\" (word/1)
- passed on from their talk with Theseus (word/2):
  - they said: \"Not red.\"
  - Theseus added, on the card they picked: Two colours at most.
What they said later goes before what was agreed earlier, where the two differ.
";
    for id in [work, part] {
        assert!(told(id).contains(lines), "{}", told(id));
    }
    l.set_task_status(part, TaskStatus::Failed).unwrap();
    l.set_task_status(work, TaskStatus::Failed).unwrap();
    let again = l.try_again(work, false).unwrap();
    assert!(told(again).contains(there) && told(again).contains(lines));
}
