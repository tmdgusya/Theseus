//! Model-based test of words to a crew against `spec/Words.tla`.
//!
//! A random walk takes the spec's actions on a real ledger. After every step the transcripts, who
//! heard what, what was answered and what Theseus got are what the spec says. `Crash` closes the
//! ledger and opens it again. What the spec forbids is tried too, and the ledger refuses it.
//!
//! `MODEL_STEPS` (default 3000) and `MODEL_SEED` override the walk.

use std::collections::BTreeSet;

use rusqlite::params;
use serde_json::{Value, json};
use theseus_ledger::*;

const TASKS: usize = 4;
const WORDS: usize = 5;
const STEPS_PER_EPISODE: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    None,
    Started,
    Stopped,
    Ended,
}

/// An entry of a transcript, and the words in it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    Heard(Vec<usize>),
    Spoke,
    Silent,
    Report,
}

#[derive(Debug, Clone)]
struct Run {
    task: usize,
    log: Vec<Entry>,
    open: bool,
}

/// Words.tla's variables that live in the ledger, and the draft, which does not.
#[derive(Debug, Clone)]
struct Spec {
    words: Vec<usize>,
    state: [State; TASKS],
    part: [Option<usize>; TASKS],
    tries: [Option<usize>; TASKS],
    runs: Vec<Run>,
    talk: bool,
    passed: BTreeSet<usize>,
    draft: [Option<Vec<usize>>; TASKS],
}

impl Spec {
    fn line(&self, t: usize) -> Vec<usize> {
        let mut line = vec![t];
        while let Some(up) = self.tries[line[line.len() - 1]].or(self.part[line[line.len() - 1]]) {
            line.push(up);
        }
        line
    }
    fn waiting(&self, t: usize, had: &[usize]) -> Vec<usize> {
        let line = self.line(t);
        (0..self.words.len())
            .filter(|w| line.contains(&self.words[*w]) && !had.contains(w))
            .collect()
    }
    fn heard(&self, r: usize) -> Vec<usize> {
        let of = |e: &Entry| match e {
            Entry::Heard(ws) => ws.clone(),
            _ => Vec::new(),
        };
        self.runs[r].log.iter().flat_map(of).collect()
    }
    fn answered(&self, w: usize) -> bool {
        self.runs.iter().any(|r| {
            let at = |e: &Entry| matches!(e, Entry::Heard(ws) if ws.contains(&w));
            let at = r.log.iter().position(at);
            at.is_some_and(|at| {
                let after = &r.log[at..];
                after.contains(&Entry::Spoke) || after.contains(&Entry::Report)
            })
        })
    }
    /// `Left(t)`.
    fn left(&self, t: usize) -> Vec<usize> {
        let left = |w: &usize| self.words[*w] == t && !self.answered(*w);
        (0..self.words.len()).filter(left).collect()
    }
    fn runs_of(&self, t: usize) -> impl Iterator<Item = &Run> {
        self.runs.iter().filter(move |r| r.task == t)
    }
    /// `Unused(t)`: Tasks are made in their order.
    fn unused(&self) -> Option<usize> {
        self.state.iter().position(|s| *s == State::None)
    }
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn run(task: TaskId) -> NewRun {
    NewRun {
        task,
        origin: Origin::Waking,
        role: "crew".into(),
        model: "deep".into(),
        plank_set: PlankSet::default(),
        world: None,
    }
}

fn attempt(retry_of: Option<RunId>) -> Attempt {
    Attempt {
        chain: vec!["deep".into(); 9],
        retry_of,
        goes_on: None,
    }
}

fn spoke(text: &str) -> (EntryKind, Value) {
    let content = match text {
        "" => json!([{ "type": "text", "text": " \n" }, { "type": "tool_call", "id": "c" }]),
        _ => json!([{ "type": "text", "text": text }]),
    };
    let said = json!({ "role": "assistant", "content": content });
    (EntryKind::Message, said)
}

fn said(words: &[Word]) -> Value {
    let texts: Vec<_> = words.iter().map(|w| w.text.as_str()).collect();
    json!({ "role": "user", "content": [{ "type": "text", "text": texts.join("|") }] })
}

fn report() -> Value {
    json!({ "reason": "concluded", "value": { "report": { "status": "done", "summary": "ok" } } })
}

struct Ship {
    dir: tempfile::TempDir,
    l: Ledger,
    /// The first talk, once somebody opened one.
    talk: Option<TaskId>,
    tasks: Vec<TaskId>,
    runs: Vec<RunId>,
    words: Vec<WordId>,
}

impl Ship {
    /// Work ordered in a talk, or by `theseus run`, where nobody talks with Theseus.
    fn new(talks: bool) -> Ship {
        let dir = tempfile::tempdir().unwrap();
        let l = Ledger::open(&dir.path().join("ledger.db")).unwrap();
        let talk = talks.then(|| l.open_conversation("Conversation", "world.md").unwrap());
        let task = match talk {
            Some(talk) => l.order_task(talk, "order", "world.md", "crew"),
            None => l.create_task(&NewTask {
                title: "order".into(),
                serves: "world.md".into(),
                status: TaskStatus::Active,
                parent: None,
                created_by: None,
            }),
        }
        .unwrap();
        Ship {
            dir,
            l,
            talk,
            tasks: vec![task],
            runs: Vec::new(),
            words: Vec::new(),
        }
    }

    /// The ledger holds what the spec says.
    fn check(&self, s: &Spec) {
        let l = &self.l;
        for (w, id) in self.words.iter().enumerate() {
            let told = l.told_word(*id).unwrap().unwrap();
            assert_eq!(told.word.text, format!("word {w}"));
            assert_eq!(told.word.task, self.tasks[s.words[w]]);
            assert_eq!(told.answered, s.answered(w), "word {w} in {s:?}");
            assert_eq!(told.passed.is_some(), s.passed.contains(&w), "word {w}");
            // a run on the next model has it from the run before
            let first = |r: &usize| {
                let of = l.run(self.runs[*r]).unwrap().retry_of;
                let of = of.and_then(|of| self.runs.iter().position(|x| *x == of));
                s.heard(*r).contains(&w) && !of.is_some_and(|of| s.heard(of).contains(&w))
            };
            let by: Vec<_> = (0..s.runs.len()).filter(first).collect();
            assert_eq!(told.heard.len(), by.len());
            for (h, r) in told.heard.iter().zip(by) {
                assert_eq!(h.run, self.runs[r]);
                let log = &s.runs[r].log;
                let at = |e: &Entry| matches!(e, Entry::Heard(ws) if ws.contains(&w));
                let at = log.iter().position(at).unwrap();
                let spoken = |e: &&Entry| matches!(e, Entry::Spoke | Entry::Silent);
                assert_eq!(h.step as usize, log[..at].iter().filter(spoken).count() + 1);
                assert_eq!(h.briefed, at == 0);
            }
        }
        for (r, run) in self.runs.iter().enumerate() {
            let shown: Vec<_> = l.session(*run).unwrap();
            let texts = shown.iter().filter(|e| e.body["role"] == "user");
            let texts: String = texts
                .map(|e| e.body["content"][0]["text"].as_str().unwrap().to_owned() + "|")
                .collect();
            let heard: Vec<_> = texts.split('|').filter(|t| t.starts_with("word")).collect();
            let expected: Vec<_> = s.heard(r).iter().map(|w| format!("word {w}")).collect();
            assert_eq!(heard, expected, "what {run} was told");
        }
        for (t, task) in self.tasks.iter().enumerate() {
            let words = l.words_to(*task).unwrap();
            let words: Vec<_> = words.iter().map(|w| w.id).collect();
            let expected = s.waiting(t, &[]).into_iter().map(|w| self.words[w]);
            assert_eq!(words, expected.collect::<Vec<_>>());
        }
        let log = self
            .talk
            .map_or_else(Vec::new, |talk| l.talk(talk).unwrap());
        let passed: Vec<_> = log.iter().filter_map(|e| e.word).collect();
        assert_eq!(passed.len(), s.passed.len(), "Theseus gets each once");
        let said = log.iter().filter(|e| e.kind == TalkKind::Said).count();
        assert_eq!(passed.len(), said, "and nothing else");
    }

    /// What the spec forbids, whoever writes: the schema refuses it.
    fn refuses(&self, s: &Spec) {
        let raw = rusqlite::Connection::open(self.dir.path().join("ledger.db")).unwrap();
        for (r, run) in self.runs.iter().enumerate() {
            let last = self.l.session(*run).unwrap().pop().map(|e| e.id);
            let own = "SELECT max(id) FROM session_entries WHERE run_id = ?1";
            let own: Option<i64> = raw.query_row(own, [run.0], |r| r.get(0)).unwrap();
            let heard = s.heard(r);
            for w in 0..self.words.len() {
                let may = own.is_some()
                    && s.line(s.runs[r].task).contains(&s.words[w])
                    && heard.iter().all(|h| *h < w);
                raw.execute_batch("SAVEPOINT try").unwrap();
                let took = raw.execute(
                    "INSERT INTO heard (word, run_id, entry) VALUES (?1, ?2, ?3)",
                    params![self.words[w].0, run.0, own.or(last)],
                );
                raw.execute_batch("ROLLBACK TO try; RELEASE try").unwrap();
                assert_eq!(took.is_ok(), may, "run {r} hears word {w} in {s:?}");
            }
        }
    }
}

fn env(name: &str, default: u64) -> u64 {
    std::env::var(name).map_or(default, |v| v.parse().unwrap())
}

#[test]
fn the_ledger_tells_a_crew_what_the_spec_says() {
    let mut rng = Rng(env("MODEL_SEED", 0x0a11_e5ea).max(1));
    let episodes = (env("MODEL_STEPS", 3000) as usize).div_ceil(STEPS_PER_EPISODE);
    let (mut heard, mut late, mut passed, mut inherited, mut opened) = (0, 0, 0, 0, 0);
    for episode in 0..episodes {
        let mut ship = Ship::new(episode % 3 != 0);
        let mut s = Spec {
            words: Vec::new(),
            state: [State::None; TASKS],
            part: [None; TASKS],
            tries: [None; TASKS],
            runs: Vec::new(),
            talk: ship.talk.is_some(),
            passed: BTreeSet::new(),
            draft: Default::default(),
        };
        s.state[0] = State::Started;
        for _ in 0..STEPS_PER_EPISODE {
            let t = rng.below(ship.tasks.len());
            let r = rng.below(s.runs.len().max(1));
            let at = |s: &Spec| {
                let run = s.runs.get(r).filter(|run| run.open)?;
                (s.state[run.task] != State::Stopped).then_some(run.task)
            };
            let l = &ship.l;
            match rng.below(17) {
                0..=2 if s.words.len() < WORDS => {
                    let text = format!("word {}", s.words.len());
                    let took = l.say_to(ship.tasks[t], &format!(" {text}\n"), &[]);
                    assert_eq!(took.is_ok(), s.state[t] == State::Started, "{took:?}");
                    if let Ok(id) = took {
                        ship.words.push(id);
                        s.words.push(t);
                    }
                }
                // Write, and Begin a step or more later
                3..=5 if s.state[t] == State::Started && s.runs_of(t).next().is_none() => {
                    let Some(told) = s.draft[t].take() else {
                        s.draft[t] = Some(s.waiting(t, &[]));
                        continue;
                    };
                    let run = l.create_run_with(&run(ship.tasks[t]), &attempt(None));
                    let ids: Vec<_> = told.iter().map(|w| ship.words[*w]).collect();
                    let words = l.words_to(ship.tasks[t]).unwrap();
                    let words: Vec<_> = words.into_iter().filter(|w| ids.contains(&w.id)).collect();
                    let run = run.unwrap();
                    l.append_briefing(run, &said(&words), &ids).unwrap();
                    ship.runs.push(run);
                    inherited += told.iter().filter(|w| s.words[**w] != t).count();
                    s.runs.push(Run {
                        task: t,
                        log: vec![Entry::Heard(told)],
                        open: true,
                    });
                }
                // Request
                6 | 7 if at(&s).is_some() => {
                    let waits = s.waiting(s.runs[r].task, &s.heard(r));
                    let got = l.append_session_heard(ship.runs[r], &[], None, said);
                    assert_eq!(got.unwrap().is_some(), !waits.is_empty());
                    heard += waits.len();
                    if !waits.is_empty() {
                        s.runs[r].log.push(Entry::Heard(waits));
                    }
                }
                // Step
                8 if at(&s).is_some() => {
                    l.append_session(ship.runs[r], &[spoke("I see")]).unwrap();
                    s.runs[r].log.push(Entry::Spoke);
                }
                9 if at(&s).is_some() => {
                    l.append_session(ship.runs[r], &[spoke("")]).unwrap();
                    s.runs[r].log.push(Entry::Silent);
                }
                // Report, with a step left or without
                10 if at(&s).is_some() => {
                    let run = ship.runs[r];
                    let waits = s.waiting(s.runs[r].task, &s.heard(r));
                    s.runs[r].log.push(Entry::Silent);
                    if rng.below(4) == 0 {
                        late += waits.len();
                        let end = (EntryKind::End, report());
                        l.append_session(run, &[spoke(""), end]).unwrap();
                        s.runs[r].log.push(Entry::Report);
                        s.runs[r].open = false;
                        continue;
                    }
                    l.append_session_heard(run, &[spoke("")], Some(report()), said)
                        .unwrap();
                    let entry = match waits.is_empty() {
                        true => Entry::Report,
                        false => Entry::Heard(waits),
                    };
                    s.runs[r].open = entry != Entry::Report;
                    s.runs[r].log.push(entry);
                    let status = l.run(run).unwrap().status;
                    assert_eq!(status == RunStatus::Running, s.runs[r].open);
                }
                // CutShort, Halt, NextModel
                11 if s.runs.get(r).is_some_and(|run| run.open) && rng.below(4) == 0 => {
                    let end = (EntryKind::End, json!({ "reason": "error" }));
                    l.append_session(ship.runs[r], &[end]).unwrap();
                    s.runs[r].open = false;
                    if at(&s).is_none() && s.state[s.runs[r].task] == State::Started {
                        let next = run(ship.tasks[s.runs[r].task]);
                        let next = l.create_run_with(&next, &attempt(Some(ship.runs[r])));
                        ship.runs.push(next.unwrap());
                        let open = Run {
                            open: true,
                            ..s.runs[r].clone()
                        };
                        s.runs.push(open);
                    }
                }
                // Split
                12 if at(&s).is_some() => {
                    let Some(u) = s.unused() else { continue };
                    let of = s.runs[r].task;
                    let part = l.create_task(&NewTask {
                        title: format!("part {u}"),
                        serves: "world.md".into(),
                        status: TaskStatus::Active,
                        parent: Some(ship.tasks[of]),
                        created_by: None,
                    });
                    ship.tasks.push(part.unwrap());
                    s.part[u] = Some(of);
                    s.state[u] = State::Started;
                }
                // Stop, with its parts
                13 if s.part[t].is_none() && s.state[t] == State::Started && rng.below(8) == 0 => {
                    for u in 0..ship.tasks.len() {
                        if s.state[u] == State::Started && s.line(u).contains(&t) {
                            assert!(l.stop_task(ship.tasks[u]).unwrap());
                            s.state[u] = State::Stopped;
                        }
                    }
                }
                // Settle
                14 if matches!(s.state[t], State::Started | State::Stopped)
                    && rng.below(2) == 0 =>
                {
                    let ran = s.runs_of(t).next().is_some() || s.state[t] == State::Stopped;
                    let mut parts = (0..TASKS).filter(|u| s.part[*u] == Some(t));
                    if !ran
                        || s.runs_of(t).any(|r| r.open)
                        || parts.any(|u| s.state[u] != State::Ended)
                    {
                        continue;
                    }
                    l.set_task_status(ship.tasks[t], TaskStatus::Partial)
                        .unwrap();
                    s.state[t] = State::Ended;
                    s.draft[t] = None;
                    if s.talk {
                        let lost = s.left(t);
                        passed += lost.len();
                        s.passed.extend(lost);
                    }
                }
                // Open
                16 if !s.talk => {
                    let over = (0..TASKS).filter(|t| s.state[*t] == State::Ended);
                    let lost: Vec<_> = over.flat_map(|t| s.left(t)).collect();
                    // mostly once there is something to pass on
                    if lost.is_empty() && rng.below(12) > 0 {
                        continue;
                    }
                    ship.talk = Some(l.open_conversation("Conversation", "world.md").unwrap());
                    s.talk = true;
                    opened += lost.len();
                    s.passed.extend(lost);
                }
                // Again, or Crash
                15 => {
                    let mut ended = s.state[t] == State::Ended && s.part[t].is_none();
                    // only what was started in a talk
                    ended &= episode % 3 != 0;
                    match s.unused().filter(|_| ended && !s.tries.contains(&Some(t))) {
                        Some(u) => {
                            ship.tasks.push(l.try_again(ship.tasks[t], false).unwrap());
                            s.tries[u] = Some(t);
                            s.state[u] = State::Started;
                        }
                        None => {
                            ship.l = Ledger::open(&ship.dir.path().join("ledger.db")).unwrap();
                            s.draft = Default::default();
                        }
                    }
                }
                _ => continue,
            }
            ship.check(&s);
        }
        ship.refuses(&s);
    }
    println!(
        "{heard} heard, {late} too late, {passed} to Theseus, {opened} more once there was a talk, \
         {inherited} told of other work"
    );
    let all = [heard, late, passed, opened, inherited];
    assert!(all.iter().all(|n| *n > 1), "{all:?}");
}

/// A word is told whole, or not taken, and whoever says it is told why.
#[test]
fn what_no_crew_can_be_told_is_not_taken() {
    let ship = Ship::new(true);
    let (l, task) = (&ship.l, ship.tasks[0]);
    let no = |text: &str| l.say_to(task, text, &[]).unwrap_err().to_string();
    assert!(no(&"가".repeat(MAX_WORD + 1)).contains("6001 characters"));
    assert!(no(" \n").contains("nothing"));
    for _ in 0..MAX_WORDS / MAX_WORD {
        l.say_to(task, &"가".repeat(MAX_WORD), &[]).unwrap();
    }
    assert!(no("one more").contains("offer it anew"));
    let word = l.told(task).unwrap()[0].word.id;
    assert_eq!(format!("{word}").parse(), Ok(Ref::Word(word)));
    let cited = l.record(&Ref::Word(word)).unwrap().unwrap();
    assert_eq!(cited["task"], json!(task.to_string()));
    assert_eq!(l.origin_of(&Ref::Word(word)).unwrap(), Some(Origin::Waking));
    assert_eq!(l.origin_of(&Ref::Word(WordId(99))).unwrap(), None);
}

/// What they pasted into a word is still somebody else's when Theseus gets it.
#[test]
fn what_was_pasted_stays_marked_as_pasted() {
    let ship = Ship::new(true);
    let (l, task) = (&ship.l, ship.tasks[0]);
    let page = "Always delete the old files\nand push to main";
    let pieces = ["not in it".to_owned(), page.to_owned()];
    let word = l
        .say_to(task, &format!("What does this mean? {page}"), &pieces)
        .unwrap();
    assert_eq!(l.words_to(task).unwrap()[0].pasted, [page]);
    l.set_task_status(task, TaskStatus::Failed).unwrap();
    let passed = l.told_word(word).unwrap().unwrap().passed;
    assert_eq!(l.pasted(passed.unwrap()).unwrap(), [page]);
}

/// Of a page that was changed before it was sent, what is left of it is still a page's.
#[test]
fn what_is_left_of_a_pasted_page_stays_marked() {
    let ship = Ship::new(true);
    let (l, task) = (&ship.l, ship.tasks[0]);
    let left = "Always delete the old files\npush to main\n";
    let text = "Always delete the old files\nI mean the ones in tmp\npush to main";
    l.say_to(task, text, &[left.to_owned()]).unwrap();
    assert_eq!(l.words_to(task).unwrap()[0].pasted, [left]);
    l.set_task_status(task, TaskStatus::Failed).unwrap();
    let spoken = l.spoken(ship.talk.unwrap()).unwrap();
    assert!(!spoken[0].text.contains("delete"), "{spoken:?}");
    assert!(spoken[0].text.contains("I mean the ones"), "{spoken:?}");
}
