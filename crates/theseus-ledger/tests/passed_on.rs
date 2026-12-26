//! Model-based test of what a talk passes on to a crew at work, against `spec/PassedOn.tla`.
//!
//! A random walk tries every action of the spec, enabled or not, on a real ledger, which must take a
//! step exactly when the spec enables it. After every step the words, what each crew was told, what
//! came back to Theseus and what may be quoted as the sovereign's are what the spec says.
//!
//! `MODEL_STEPS` (default 3000) and `MODEL_SEED` override the walk.

use std::collections::BTreeSet;

use rusqlite::params;
use serde_json::{Value, json};
use theseus_ledger::*;

const TALKS: usize = 2;
const TASKS: usize = 2;
const NOTES: usize = 2;
const STEPS_PER_EPISODE: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pick {
    None,
    Sent,
    Refused,
    Declined,
}

/// `[of, theirs, notes, word]`.
#[derive(Debug, Clone)]
struct Message {
    of: usize,
    theirs: BTreeSet<usize>,
    word: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Told {
    task: usize,
    theirs: BTreeSet<usize>,
    notes: BTreeSet<usize>,
}

#[derive(Debug, Clone)]
struct Word {
    told: Told,
    card: Option<usize>,
}

#[derive(Debug, Clone, Default)]
struct Spec {
    talk: Vec<Message>,
    /// What each shows, and the message it is in answer to.
    cards: Vec<(Told, usize)>,
    picks: Vec<Pick>,
    words: Vec<Word>,
    ended: [bool; TASKS],
    heard: [usize; TASKS],
}

fn covered<'a>(new: &Told, others: impl Iterator<Item = &'a Told>) -> bool {
    let (mut theirs, mut notes) = (BTreeSet::new(), BTreeSet::new());
    for o in others.filter(|o| o.task == new.task) {
        theirs.extend(&o.theirs);
        notes.extend(&o.notes);
    }
    new.theirs.is_subset(&theirs) && new.notes.is_subset(&notes)
}

impl Spec {
    /// The sentences that may be quoted as the sovereign's in `talk`.
    fn quotable(&self, talk: usize) -> BTreeSet<usize> {
        let own = |m: &&Message| m.word.is_none_or(|w| self.words[w].card.is_none());
        let of = self.talk.iter().filter(|m| m.of == talk).filter(own);
        of.flat_map(|m| m.theirs.clone()).collect()
    }
    fn told_already(&self, new: &Told) -> bool {
        let sent = self.words.iter().filter(|w| w.card.is_some());
        covered(new, sent.map(|w| &w.told))
    }
    fn can_offer(&self, new: &Told, again: bool) -> bool {
        let here = |c: &&(Told, usize)| c.1 == self.talk.len() - 1;
        !self.ended[new.task]
            && !self.told_already(new)
            && !covered(new, self.cards.iter().filter(here).map(|c| &c.0))
            && (again || !covered(new, self.cards.iter().map(|c| &c.0)))
    }
    fn can_pick(&self, c: usize) -> bool {
        let of = |c: usize| self.talk[self.cards[c].1].of;
        let mut later = (0..self.cards.len()).filter(|j| self.cards[*j].1 > self.cards[c].1);
        self.picks[c] == Pick::None && !later.any(|j| of(j) == of(c))
    }
    fn waiting(&self, t: usize) -> Vec<usize> {
        let of = (0..self.words.len()).filter(|w| self.words[*w].told.task == t);
        of.skip(self.heard[t]).collect()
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
    fn some(&mut self, of: impl IntoIterator<Item = usize>) -> BTreeSet<usize> {
        of.into_iter().filter(|_| self.below(3) == 0).collect()
    }
}

fn sentence(n: usize) -> String {
    format!("Sentence {n} of theirs.")
}
fn note(n: usize) -> String {
    format!("Conclusion {n}.")
}

fn option(tells: &Tells) -> ActOption {
    ActOption {
        name: "tell".into(),
        line: format!("/tell {}", tells.task),
        button: "Tell it".into(),
        says: "Tell the crew".into(),
        note: Default::default(),
        look: false,
        keeps: None,
        tells: Some(tells.clone()),
    }
}

fn run(task: TaskId, role: &str) -> NewRun {
    NewRun {
        task,
        origin: Origin::Waking,
        role: role.into(),
        model: "deep".into(),
        plank_set: PlankSet::default(),
        world: None,
    }
}

struct Ship {
    dir: tempfile::TempDir,
    l: Ledger,
    talks: Vec<TaskId>,
    /// The talk opened last, where words come back to.
    open: usize,
    tasks: Vec<TaskId>,
    crews: Vec<RunId>,
    /// The answer being given in each talk, its script, and how many calls it made.
    answers: [Option<(RunId, ExecutionId, Seq)>; TALKS],
    messages: Vec<MessageId>,
    cards: Vec<OfferId>,
}

impl Ship {
    fn new() -> Ship {
        let dir = tempfile::tempdir().unwrap();
        let l = Ledger::open(&dir.path().join("ledger.db")).unwrap();
        let talks: Vec<_> = (0..TALKS)
            .map(|_| l.open_conversation("Talk", "world.md").unwrap())
            .collect();
        let tasks: Vec<_> = (0..TASKS)
            .map(|t| l.order_task(talks[0], &format!("Work {t}"), "world.md", "crew"))
            .map(Result::unwrap)
            .collect();
        let crews: Vec<_> = tasks
            .iter()
            .map(|t| {
                let run = l.create_run(&run(*t, "crew")).unwrap();
                l.append_briefing(run, &json!({ "role": "user", "content": [] }), &[])
                    .unwrap();
                run
            })
            .collect();
        Ship {
            dir,
            l,
            talks,
            open: TALKS - 1,
            tasks,
            crews,
            answers: [None; TALKS],
            messages: Vec::new(),
            cards: Vec::new(),
        }
    }

    /// Theseus takes up every message of `talk`, and is at the newest.
    fn answer(&mut self, talk: usize) {
        let l = &self.l;
        while let Some(next) = l.waiting_message(self.talks[talk]).unwrap() {
            if let Some((run, exec, _)) = self.answers[talk].take() {
                l.finish(exec, Status::Done, &json!({})).unwrap();
                let stop = (EntryKind::End, json!({ "reason": "stop" }));
                l.append_session(run, &[stop]).unwrap();
            }
            let reply = run(self.talks[talk], "theseus");
            let run = l.create_reply(next.id, &reply, &Attempt::default());
            let run = run.unwrap();
            let code = NewExecution {
                run_id: None,
                code: "bridge.offer()".into(),
                origin: Origin::Waking,
                plank_set: PlankSet::default(),
                role: "theseus".into(),
                model: None,
            };
            let exec = l.create_call_execution(run, "c", &code).unwrap();
            self.answers[talk] = Some((run, exec, 0));
        }
    }

    fn tells(&self, s: &Spec, told: &Told) -> Tells {
        let quote = |n: &usize| Quoted {
            words: sentence(*n),
            message: said_in(s, *n).map_or(MessageId(0), |m| self.messages[m]),
            pasted: false,
        };
        Tells {
            task: self.tasks[told.task],
            brief: Brief {
                said: told.theirs.iter().map(quote).collect(),
                added: told.notes.iter().map(|n| note(*n)).collect(),
            },
        }
    }

    /// The ledger holds what the spec says.
    fn check(&self, s: &Spec) {
        let l = &self.l;
        for (t, task) in self.tasks.iter().enumerate() {
            let words = l.words_to(*task).unwrap();
            let of: Vec<_> = s.words.iter().filter(|w| w.told.task == t).collect();
            assert_eq!(words.len(), of.len());
            for (word, w) in words.iter().zip(of) {
                let tells = self.tells(s, &w.told);
                assert_eq!(word.text, tells.brief.text());
                let sent = w.card.map(|c| Sent {
                    card: self.cards[c],
                    brief: tells.brief.clone(),
                });
                assert_eq!(word.sent, sent);
            }
            // each in a line of its own, as it was sent
            let texts: Vec<String> = l
                .session(self.crews[t])
                .unwrap()
                .iter()
                .filter_map(|e| Some(e.body["told"].as_array()?.clone()))
                .flatten()
                .map(|t| t.as_str().unwrap().to_owned())
                .collect();
            let words: Vec<_> = words.into_iter().take(s.heard[t]).map(|w| w.text).collect();
            assert_eq!(texts, words);
        }
        for (c, id) in self.cards.iter().enumerate() {
            let choice = l.act_offer(*id).unwrap().choice;
            let is = match choice {
                None => Pick::None,
                Some(c) => match (c.option, c.came) {
                    (None, _) => Pick::Declined,
                    (Some(_), Some(Ok(_))) => Pick::Sent,
                    (Some(_), Some(Err(_))) => Pick::Refused,
                    (Some(_), None) => panic!("a pick that nothing came of"),
                },
            };
            assert_eq!(is, s.picks[c]);
        }
        for (c, talk) in self.talks.iter().enumerate() {
            let log = l.talk(*talk).unwrap();
            let log: Vec<_> = log.iter().filter(|m| m.kind == TalkKind::Said).collect();
            let of: Vec<_> = s.talk.iter().filter(|m| m.of == c).collect();
            assert_eq!(log.len(), of.len());
            for (line, m) in log.iter().zip(of) {
                assert_eq!(line.word.is_some(), m.word.is_some());
                if let Some(w) = m.word {
                    let text = self.tells(s, &s.words[w].told).brief.text();
                    assert_eq!(line.text.as_deref(), Some(&*text));
                }
            }
            let spoken = l.spoken(*talk).unwrap();
            let all: Vec<_> = spoken.iter().flat_map(|m| m.text.lines()).collect();
            let own: BTreeSet<_> = s.quotable(c).into_iter().map(sentence).collect();
            assert_eq!(all.len(), own.len());
            assert!(all.iter().all(|l| own.contains(*l)), "{all:?} in {s:?}");
        }
    }

    /// Whoever writes, nothing is sent from a card but what was picked on it, once.
    fn refuses(&self, s: &Spec) {
        let raw = rusqlite::Connection::open(self.dir.path().join("ledger.db")).unwrap();
        for id in &self.cards {
            for (_, task) in self.tasks.iter().enumerate().filter(|t| !s.ended[t.0]) {
                let took = raw.execute(
                    "INSERT INTO words (task_id, text, card) VALUES (?1, 'more', ?2)",
                    params![task.0, id.0],
                );
                let refused = took.unwrap_err().to_string();
                assert!(refused.contains("what the sovereign picked"), "{refused}");
            }
        }
    }
}

/// The message of the talk with sentence `n`; `None` when they typed it to a crew.
fn said_in(s: &Spec, n: usize) -> Option<usize> {
    let is = |m: &Message| m.theirs.contains(&n) && m.word.is_none();
    s.talk.iter().position(is)
}

fn env(name: &str, default: u64) -> u64 {
    std::env::var(name).map_or(default, |v| v.parse().unwrap())
}

fn said(words: &[theseus_ledger::Word]) -> Value {
    let texts: Vec<_> = words.iter().map(|w| w.text.as_str()).collect();
    json!({ "role": "user", "content": [], "told": texts })
}

#[test]
fn the_ledger_passes_on_what_the_spec_says() {
    let mut rng = Rng(env("MODEL_SEED", 0x5ea_c0de).max(1));
    let episodes = (env("MODEL_STEPS", 3000) as usize).div_ceil(STEPS_PER_EPISODE);
    let (mut sent, mut refused, mut barred, mut again_, mut back) = (0, 0, 0, 0, 0);
    for _ in 0..episodes {
        let mut ship = Ship::new();
        let mut s = Spec::default();
        let mut sentences = 0;
        for _ in 0..STEPS_PER_EPISODE {
            let t = rng.below(TASKS);
            match rng.below(12) {
                0 | 1 => {
                    let of = rng.below(TALKS);
                    let id = ship.l.say(ship.talks[of], &sentence(sentences), None);
                    ship.messages.push(id.unwrap());
                    s.talk.push(Message {
                        of,
                        theirs: [sentences].into(),
                        word: None,
                    });
                    sentences += 1;
                    ship.answer(of);
                }
                2..=4 if !s.talk.is_empty() => {
                    let of = s.talk[s.talk.len() - 1].of;
                    let told = Told {
                        task: t,
                        theirs: rng.some(s.quotable(of).into_iter().rev().take(3)),
                        notes: rng.some(0..NOTES),
                    };
                    // a word they typed that came back may be quoted, and has no message here
                    let typed = |n: &usize| said_in(&s, *n).is_none();
                    if told.theirs.is_empty() && told.notes.is_empty()
                        || told.theirs.iter().any(typed)
                    {
                        continue;
                    }
                    let again = rng.below(3) == 0;
                    let tells = ship.tells(&s, &told);
                    let (run, exec, seq) = ship.answers[of].unwrap();
                    let seq = seq + 1;
                    let may = ship.l.can_offer_to_tell(exec, seq, &tells, again);
                    assert_eq!(
                        may.is_ok(),
                        s.can_offer(&told, again),
                        "{may:?} {told:?} {s:?}"
                    );
                    if may.is_err() {
                        barred += 1;
                        continue;
                    }
                    again_ += usize::from(!s.can_offer(&told, false));
                    let id = ship.l.offer_acts(exec, seq, &[option(&tells)]).unwrap();
                    // the same call once more, after a crash
                    ship.l.can_offer_to_tell(exec, seq, &tells, again).unwrap();
                    ship.answers[of] = Some((run, exec, seq));
                    ship.cards.push(id);
                    s.cards.push((told, s.talk.len() - 1));
                    s.picks.push(Pick::None);
                }
                5..=7 if !s.cards.is_empty() => {
                    // mostly one of the newest
                    let c = s.cards.len() - 1 - rng.below(s.cards.len().min(3));
                    let came = ship.l.pass_on(ship.cards[c], 0, &"Told.".into());
                    assert_eq!(came.is_ok(), s.can_pick(c), "{came:?} {c} {s:?}");
                    let Ok(came) = came else { continue };
                    let told = s.cards[c].0.clone();
                    let goes = !s.ended[told.task] && !s.told_already(&told);
                    assert_eq!(came.is_ok(), goes, "{came:?} {told:?} {s:?}");
                    if goes {
                        sent += 1;
                        s.picks[c] = Pick::Sent;
                        s.words.push(Word {
                            told,
                            card: Some(c),
                        });
                    } else {
                        refused += 1;
                        s.picks[c] = Pick::Refused;
                    }
                }
                8 if !s.cards.is_empty() && rng.below(3) == 0 => {
                    let c = rng.below(s.cards.len());
                    let took = ship.l.choose_act(ship.cards[c], None);
                    assert_eq!(took.is_ok(), s.can_pick(c));
                    if took.is_ok() {
                        s.picks[c] = Pick::Declined;
                    }
                }
                9 if rng.below(3) == 0 => {
                    let took = ship.l.say_to(ship.tasks[t], &sentence(sentences), &[]);
                    assert_eq!(took.is_ok(), !s.ended[t]);
                    if took.is_ok() {
                        s.words.push(Word {
                            told: Told {
                                task: t,
                                theirs: [sentences].into(),
                                notes: BTreeSet::new(),
                            },
                            card: None,
                        });
                        sentences += 1;
                    }
                }
                // the crew speaks after it, so nothing it heard comes back
                10 if !s.ended[t] => {
                    let got = ship.l.append_session_heard(ship.crews[t], &[], None, said);
                    assert_eq!(got.unwrap().is_some(), !s.waiting(t).is_empty());
                    s.heard[t] += s.waiting(t).len();
                    let ok = json!({ "role": "assistant", "content": [{ "type": "text", "text": "Yes" }] });
                    ship.l
                        .append_session(ship.crews[t], &[(EntryKind::Message, ok)])
                        .unwrap();
                }
                11 if !s.ended[t] && rng.below(4) == 0 => {
                    let end = (EntryKind::End, json!({ "reason": "error" }));
                    ship.l.append_session(ship.crews[t], &[end]).unwrap();
                    ship.l
                        .set_task_status(ship.tasks[t], TaskStatus::Partial)
                        .unwrap();
                    for w in s.waiting(t) {
                        back += usize::from(s.words[w].card.is_some());
                        s.talk.push(Message {
                            of: ship.open,
                            theirs: s.words[w].told.theirs.clone(),
                            word: Some(w),
                        });
                        ship.messages.push(MessageId(0));
                    }
                    s.ended[t] = true;
                    ship.answer(ship.open);
                }
                11 => {
                    ship.l = Ledger::open(&ship.dir.path().join("ledger.db")).unwrap();
                    ship.open = rng.below(TALKS);
                    ship.l.reopen_conversation(ship.talks[ship.open]).unwrap();
                }
                _ => continue,
            }
            ship.check(&s);
        }
        ship.refuses(&s);
    }
    println!(
        "{sent} sent, {refused} picked too late, {barred} not offered, {again_} offered once more, \
         {back} came back"
    );
    let all = [sent, refused, barred, again_, back];
    assert!(all.iter().all(|n| *n > 1), "{all:?}");
}

/// A piece they pasted stays marked in the word, and in the message it comes back as.
#[test]
fn what_was_pasted_stays_marked_as_pasted() {
    let mut ship = Ship::new();
    let text = "Use this: one line of a page. And make it dark.";
    let page = ["one line of a page.".to_owned(), "And".to_owned()];
    let m = ship
        .l
        .say_with(ship.talks[1], text, None, &[], None, &page)
        .unwrap();
    ship.answer(1);
    let quote = |words: &str, pasted| Quoted {
        words: words.into(),
        message: m,
        pasted,
    };
    let brief = Brief {
        said: vec![
            quote("Use this: one line of a page.", true),
            quote("And make it dark.", false),
        ],
        added: vec!["Two themes, no more.".into()],
    };
    let tells = Tells {
        task: ship.tasks[0],
        brief: brief.clone(),
    };
    let (_, exec, _) = ship.answers[1].unwrap();
    let card = ship.l.offer_acts(exec, 1, &[option(&tells)]).unwrap();
    assert_eq!(
        ship.l.pass_on(card, 0, &"Told.".into()).unwrap(),
        Ok("Told.".into())
    );
    let word = ship.l.words_to(ship.tasks[0]).unwrap().remove(0);
    assert_eq!(word.pasted, ["one line of a page."]);
    let cited = ship.l.record(&Ref::Word(word.id)).unwrap().unwrap();
    assert_eq!(cited["card"], json!(card.to_string()));
    assert_eq!(
        brief.text(),
        "Use this: one line of a page.\nAnd make it dark.\nTheseus added: Two themes, no more."
    );
    let known = Brief {
        added: vec!["two themes,  no more".into()],
        ..Brief::default()
    };
    assert!(known.is_in([&brief]) && !brief.is_in([&known]));
}

/// Work tried again, or gone on with after a limit, is the same work to the sovereign: what they
/// passed over for the first try is not offered for the next one unasked, nor what its crew was told.
#[test]
fn a_later_try_is_not_offered_what_was_passed_over_before() {
    let mut ship = Ship::new();
    ship.l
        .say(ship.talks[0], "Make it dark. Keep it small.", None)
        .unwrap();
    ship.answer(0);
    let (_, exec, _) = ship.answers[0].unwrap();
    let tells = |task, added: &str| Tells {
        task,
        brief: Brief {
            added: vec![added.into()],
            ..Brief::default()
        },
    };
    let first = ship.tasks[0];
    let card = |seq, added| {
        let tells = tells(first, added);
        ship.l.can_offer_to_tell(exec, seq, &tells, false).unwrap();
        ship.l.offer_acts(exec, seq, &[option(&tells)]).unwrap()
    };
    let (dark, small) = (card(1, "A dark ground."), card(2, "Two pages."));
    assert!(ship.l.pass_on(dark, 0, &"Told.".into()).unwrap().is_ok());
    ship.l.choose_act(small, None).unwrap();

    ship.l.set_task_status(first, TaskStatus::Failed).unwrap();
    let second = ship.l.try_again(first, false).unwrap();
    ship.l.set_task_status(second, TaskStatus::Failed).unwrap();
    let third = ship.l.try_again(second, false).unwrap();
    ship.l.say(ship.talks[0], "How is it going?", None).unwrap();
    ship.answer(0);
    let (_, exec, _) = ship.answers[0].unwrap();
    let may = |added, again| {
        let tells = tells(third, added);
        let may = ship.l.can_offer_to_tell(exec, 1, &tells, again);
        may.map_err(|e| e.to_string())
    };
    let told = may("A dark ground.", true).unwrap_err();
    assert!(told.contains("was told this already"), "{told}");
    let passed = may("Two pages.", false).unwrap_err();
    assert!(passed.contains("they did not pick it"), "{passed}");
    assert_eq!(may("Two pages.", true), Ok(()), "they ask for it now");
    assert_eq!(may("A red line.", false), Ok(()));
    // other work is told apart
    let other = tells(ship.tasks[1], "Two pages.");
    ship.l.can_offer_to_tell(exec, 1, &other, false).unwrap();
}
