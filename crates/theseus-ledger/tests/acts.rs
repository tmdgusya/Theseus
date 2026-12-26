//! Model-based test of offered acts against `spec/ConversationActs.tla`.
//!
//! A random walk tries every action of the spec, enabled or not, on a real ledger, which must take
//! a step exactly when the spec enables it. Two of the spec's parts are the bridge's, not the
//! ledger's, and are tested there: whether an act still makes sense (`moot`), and carrying it out.
//!
//! `MODEL_STEPS` (default 1500) and `MODEL_SEED` override the walk.

use std::path::Path;

use serde_json::json;
use theseus_lang::Phrase;
use theseus_ledger::*;

const ACTS: usize = 4;
const STEPS_PER_EPISODE: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    None,
    Offered,
    Declined,
    Chosen,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Spec {
    /// Messages said, and whether the newest is being answered.
    said: usize,
    open: bool,
    act: [Act; ACTS],
    asked: [usize; ACTS],
}

#[derive(Debug, Clone, Copy)]
enum Op {
    /// `Say` and `ReplyStart` in one, or `ReplyEnd` while an answer is open.
    Talk,
    Offer(usize),
    Choose(usize),
    Decline(usize),
    Tell(usize),
    Crash,
}

fn step(s: &Spec, op: Op) -> Option<Spec> {
    let mut n = s.clone();
    let passed = |a: usize| s.asked.iter().any(|m| *m > s.asked[a]);
    match op {
        Op::Talk if s.open => n.open = false,
        Op::Talk => {
            n.said += 1;
            n.open = true;
        }
        Op::Offer(a) => {
            if !s.open || s.act[a] != Act::None {
                return None;
            }
            n.act[a] = Act::Offered;
            n.asked[a] = s.said;
        }
        Op::Choose(a) | Op::Decline(a) => {
            if s.act[a] != Act::Offered || passed(a) {
                return None;
            }
            n.act[a] = match op {
                Op::Choose(_) => Act::Chosen,
                _ => Act::Declined,
            };
        }
        Op::Tell(a) => {
            if s.act[a] != Act::Chosen {
                return None;
            }
            n.act[a] = Act::Done;
        }
        Op::Crash => {}
    }
    Some(n)
}

fn option(name: &str) -> ActOption {
    ActOption {
        name: name.into(),
        line: format!("/{name}"),
        button: name.into(),
        says: format!("{name} happens").into(),
        note: Phrase::default(),
        look: false,
        keeps: None,
        tells: None,
    }
}

fn run(task: TaskId) -> NewRun {
    NewRun {
        task,
        origin: Origin::Waking,
        role: "theseus".into(),
        model: "deep".into(),
        plank_set: PlankSet::default(),
        world: None,
    }
}

struct Ship {
    path: std::path::PathBuf,
    l: Ledger,
    talk: TaskId,
    reply: Option<RunId>,
    /// The execution of the open answer, and of the last one.
    exec: Option<ExecutionId>,
    acts: [Option<OfferId>; ACTS],
}

impl Ship {
    fn new(path: &Path) -> Ship {
        let l = Ledger::open(path).unwrap();
        let talk = l.open_conversation("Talk", "world.md").unwrap();
        Ship {
            path: path.to_owned(),
            l,
            talk,
            reply: None,
            exec: None,
            acts: [None; ACTS],
        }
    }

    fn talk(&mut self) {
        if let Some(run) = self.reply.take() {
            let stop = (EntryKind::End, json!({ "reason": "stop" }));
            return self.l.append_session(run, &[stop]).unwrap();
        }
        let m = self.l.say(self.talk, "do it", None).unwrap();
        let r = self
            .l
            .create_reply(m, &run(self.talk), &Attempt::default())
            .unwrap();
        let code = NewExecution {
            run_id: None,
            code: "1".into(),
            origin: Origin::Waking,
            plank_set: PlankSet::default(),
            role: "theseus".into(),
            model: None,
        };
        self.exec = Some(self.l.create_call_execution(r, "c1", &code).unwrap());
        self.reply = Some(r);
    }

    fn perform(&mut self, op: Op) -> bool {
        match op {
            Op::Talk => {
                self.talk();
                true
            }
            Op::Offer(a) => {
                let (Some(e), None) = (self.exec, self.acts[a]) else {
                    return false;
                };
                let seq = a as u32 + 1;
                let Ok(id) = self.l.offer_acts(e, seq, &[option("one"), option("two")]) else {
                    return false;
                };
                // asked again after a crash, it is the same card
                assert_eq!(self.l.offer_acts(e, seq, &[option("one")]).unwrap(), id);
                self.acts[a] = Some(id);
                true
            }
            Op::Choose(a) => {
                self.acts[a].is_some_and(|id| self.l.choose_act(id, Some(a % 2)).is_ok())
            }
            Op::Decline(a) => self.acts[a].is_some_and(|id| self.l.choose_act(id, None).is_ok()),
            Op::Tell(a) => {
                self.acts[a].is_some_and(|id| self.l.act_came(id, &Ok("did it".into())).is_ok())
            }
            Op::Crash => {
                self.l = Ledger::open(&self.path).unwrap();
                true
            }
        }
    }

    fn state(&self, a: usize) -> Act {
        let Some(id) = self.acts[a] else {
            return Act::None;
        };
        match self.l.act_offer(id).unwrap().choice {
            None => Act::Offered,
            Some(ActChoice { option: None, .. }) => Act::Declined,
            Some(ActChoice { came: None, .. }) => Act::Chosen,
            Some(_) => Act::Done,
        }
    }
}

fn env(name: &str, default: u64) -> u64 {
    std::env::var(name).map_or(default, |v| v.parse().unwrap())
}

#[test]
fn the_ledger_takes_a_step_exactly_when_the_spec_does() {
    let mut seed = env("MODEL_SEED", 0xac75_0ff3).max(1);
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let steps = env("MODEL_STEPS", 1500) as usize;
    let (mut taken, mut refused) = (0, 0);
    for episode in 0..steps.div_ceil(STEPS_PER_EPISODE) {
        let dir = tempfile::tempdir().unwrap();
        let mut ship = Ship::new(&dir.path().join("ledger.db"));
        let mut spec = Spec {
            said: 0,
            open: false,
            act: [Act::None; ACTS],
            asked: [0; ACTS],
        };
        for n in 0..STEPS_PER_EPISODE {
            let a = below(ACTS);
            let op = match below(8) {
                0 => Op::Talk,
                1 | 2 => Op::Offer(a),
                3 | 4 => Op::Choose(a),
                5 => Op::Decline(a),
                6 => Op::Tell(a),
                _ => Op::Crash,
            };
            let next = step(&spec, op);
            assert_eq!(
                ship.perform(op),
                next.is_some(),
                "episode {episode} step {n}: {op:?} at {spec:?}"
            );
            match next {
                Some(next) => {
                    spec = next;
                    taken += 1;
                }
                None => refused += 1,
            }
            let state: [Act; ACTS] = std::array::from_fn(|a| ship.state(a));
            assert_eq!(state, spec.act, "episode {episode} step {n}: {op:?}");
        }
    }
    assert!(
        taken > steps / 5 && refused > steps / 5,
        "{taken} {refused}"
    );
}

#[test]
fn a_card_keeps_what_was_shown_and_what_came_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    let mut ship = Ship::new(&path);
    ship.talk();
    let (l, e) = (&ship.l, ship.exec.unwrap());
    let act = l.offer_acts(e, 1, &[option("one"), option("two")]).unwrap();
    assert_eq!(act.to_string(), "offer/1");
    assert!(l.choose_act(act, Some(2)).is_err(), "no such option");
    assert!(
        l.act_came(act, &Ok(Phrase::default())).is_err(),
        "not chosen"
    );
    l.choose_act(act, Some(1)).unwrap();
    l.act_came(act, &Err("it was refused".into())).unwrap();
    let o = l.act_offer_at(e, 1).unwrap().unwrap();
    assert_eq!(o.chosen(), Some(&option("two")));
    assert_eq!(o.choice.unwrap().came, Some(Err("it was refused".into())));
    let next = MessageId(o.message.0 + 1);
    let decided = |from, to| l.acts_decided(ship.talk, from, to).unwrap().len();
    assert_eq!((decided(o.message, next), decided(next, next)), (1, 0));

    // what only shows something is nothing to decide, and takes no other card's place
    let open = l.offer_acts(e, 2, &[option("three")]).unwrap();
    let look = ActOption {
        look: true,
        keeps: None,
        tells: None,
        ..option("open.log")
    };
    let look = l.offer_acts(e, 3, &[look]).unwrap();
    assert!(l.choose_act(look, Some(0)).is_err());
    l.choose_act(open, None).unwrap();

    // only an answer offers anything
    let lone = NewExecution {
        run_id: None,
        code: "1".into(),
        origin: Origin::Waking,
        plank_set: PlankSet::default(),
        role: "theseus".into(),
        model: None,
    };
    let lone = l.create_execution(&lone).unwrap();
    assert!(l.offer_acts(lone, 1, &[option("one")]).is_err());

    let conn = rusqlite::Connection::open(&path).unwrap();
    for sql in [
        "UPDATE action_offers SET options = '[1]'",
        "DELETE FROM action_offers",
        "UPDATE action_choices SET option = 0",
        "DELETE FROM action_choices",
        "UPDATE action_outcomes SET ok = 1",
        "DELETE FROM action_outcomes",
    ] {
        assert!(conn.execute_batch(sql).is_err(), "{sql}");
    }
}

#[test]
fn a_conversation_left_can_be_gone_back_to() {
    let dir = tempfile::tempdir().unwrap();
    let ship = Ship::new(&dir.path().join("ledger.db"));
    let l = &ship.l;
    l.say(ship.talk, "about the pears", None).unwrap();
    let empty = l.open_conversation("Talk", "world.md").unwrap();
    let second = l.open_conversation("Talk", "world.md").unwrap();
    assert_eq!(l.conversation().unwrap(), Some(second));
    let earlier = l.earlier_conversations().unwrap();
    assert_eq!(earlier.len(), 1, "nothing was said in {empty}");
    assert_eq!(earlier[0].conversation, ship.talk);
    assert_eq!(earlier[0].text.as_deref(), Some("about the pears"));
    l.reopen_conversation(ship.talk).unwrap();
    assert_eq!(l.conversation().unwrap(), Some(ship.talk));
    assert!(l.earlier_conversations().unwrap().is_empty());
    assert!(l.reopen_conversation(TaskId(99)).is_err());
}
