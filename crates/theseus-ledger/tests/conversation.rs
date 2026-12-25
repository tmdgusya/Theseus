//! Model-based test of conversations against `spec/Conversation.tla`.
//!
//! A random walk tries every action of the spec, enabled or not, on a real ledger. After every
//! step the ledger accepted it exactly when the spec enables it, and what the ledger holds is the
//! spec's state. `Crash` closes the ledger and opens it again.
//!
//! `MODEL_STEPS` (default 1500) and `MODEL_SEED` override the walk.

use std::path::Path;

use serde_json::json;
use theseus_ledger::*;

const TASKS: usize = 3;
const STEPS_PER_EPISODE: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reply {
    None,
    Open,
    Settled,
    /// By the sovereign.
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Offer {
    None,
    Offered,
    Started,
    Sailing,
    Ended,
}

/// Conversation.tla's variables that live in the ledger. `log` holds (kind, task).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Spec {
    log: Vec<(TalkKind, usize)>,
    reply: Vec<Reply>,
    offer: [Offer; TASKS],
    stopped: [bool; TASKS],
    again: [Option<usize>; TASKS],
    /// The mode in force, and the order it is.
    mode: Mode,
    order: usize,
    /// `since[t]`: the standing order in force when `t` was offered, 0 without one.
    since: [usize; TASKS],
    /// `startedBy[t]`: 0 for the sovereign.
    started_by: [usize; TASKS],
    /// `from[t]`: the message whose reply offered `t`, by its place.
    from: [Option<usize>; TASKS],
}

impl Spec {
    /// `Covered(t)`.
    fn covered(&self, t: usize) -> bool {
        self.mode == Mode::Yolo
            && self.since[t] == self.order
            && !self.log.contains(&(TalkKind::NotYet, t + 1))
            && self.from[t].is_some_and(|i| self.reply[i] == Reply::Settled)
    }
    fn waiting(&self) -> Option<usize> {
        self.reply.iter().position(|r| *r == Reply::None)
    }
    fn open(&self) -> Option<usize> {
        self.reply.iter().position(|r| *r == Reply::Open)
    }
}

#[derive(Debug, Clone, Copy)]
enum Op {
    Say,
    ReplyStart(usize),
    Propose(usize),
    ReplyEnd,
    /// `ReplyEnd("stopped")`.
    ReplyStop,
    Start(usize),
    Order(usize),
    NotYet(usize),
    Stop(usize),
    Again(usize, usize),
    /// Theseus starts it under the order of that number, whichever is in force.
    StartByOrder(usize, usize),
    SetMode(Mode),
    Sail(usize),
    End(usize),
    /// What a dispatcher would do to an offer: no action of the spec.
    Dispatch(usize),
    Crash,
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
        role: "theseus".into(),
        model: "deep".into(),
        plank_set: PlankSet::default(),
        world: None,
    }
}

/// A real ledger, driven by the walk.
struct Ship {
    path: std::path::PathBuf,
    l: Ledger,
    talk: TaskId,
    messages: Vec<MessageId>,
    replies: Vec<RunId>,
    tasks: [Option<TaskId>; TASKS],
    runs: [Option<RunId>; TASKS],
    orders: Vec<ModeChangeId>,
    session: Option<ModeChangeId>,
}

impl Ship {
    fn new(path: &Path) -> Ship {
        let l = Ledger::open(path).unwrap();
        let talk = l.open_conversation("Conversation", "world.md").unwrap();
        assert_eq!(l.conversation().unwrap(), Some(talk));
        assert!(l.is_conversation(talk).unwrap());
        Ship {
            path: path.to_owned(),
            l,
            talk,
            messages: Vec::new(),
            replies: Vec::new(),
            tasks: [None; TASKS],
            runs: [None; TASKS],
            orders: Vec::new(),
            session: None,
        }
    }

    /// The sovereign sets the mode, or a session opens in it (`was` is `None`).
    fn order(&mut self, was: Option<Mode>, mode: Mode) {
        let id = self
            .l
            .record_mode(&NewModeChange {
                session: was.and(self.session),
                was,
                mode,
                how: "Shift+Tab".into(),
                at: "2026-12-25T00:00:00.000Z".into(),
            })
            .unwrap();
        if was.is_none() {
            self.session = Some(id);
        }
        self.orders.push(id);
    }

    fn end(&self, run: RunId) -> Result<()> {
        let stop = (EntryKind::End, json!({ "reason": "stop" }));
        self.l.append_session(run, &[stop])
    }

    /// Performs `op`; whether the ledger took it.
    fn perform(&mut self, op: Op) -> bool {
        let l = &self.l;
        match op {
            Op::Say => {
                let n = self.messages.len();
                let said = l.say(self.talk, &format!("message {n}"), None).unwrap();
                self.messages.push(said);
                true
            }
            Op::ReplyStart(i) => {
                let Some(m) = self.messages.get(i) else {
                    return false;
                };
                match l.create_reply(*m, &run(self.talk), &Attempt::default()) {
                    Ok(r) => {
                        assert_eq!(l.message_of(r).unwrap().unwrap().id, *m);
                        self.replies.push(r);
                        true
                    }
                    Err(_) => false,
                }
            }
            Op::Propose(t) => {
                let Some(r) = self.replies.last() else {
                    return false;
                };
                if l.run(*r).unwrap().status != RunStatus::Running || self.tasks[t].is_some() {
                    return false;
                }
                let script = NewExecution {
                    run_id: None,
                    code: "thread.propose()".into(),
                    origin: Origin::Waking,
                    plank_set: PlankSet::default(),
                    role: "theseus".into(),
                    model: None,
                };
                let call = l
                    .create_call_execution(*r, &format!("call {t}"), &script)
                    .unwrap();
                let new = NewTask {
                    title: format!("offer {t}"),
                    serves: "world.md".into(),
                    status: TaskStatus::Proposed,
                    parent: Some(self.talk),
                    created_by: Some((call, 1)),
                };
                self.tasks[t] = Some(l.create_task(&new).unwrap());
                true
            }
            Op::ReplyEnd => self.replies.last().is_some_and(|r| self.end(*r).is_ok()),
            Op::ReplyStop => self.replies.last().is_some_and(|r| {
                let stop = (EntryKind::End, json!({ "reason": "aborted" }));
                l.append_session(*r, &[stop]).is_ok()
            }),
            Op::Start(t) | Op::NotYet(t) => self.tasks[t]
                .is_some_and(|task| l.decide_offer(task, matches!(op, Op::Start(_))).is_ok()),
            Op::Order(t) => {
                if self.tasks[t].is_some() {
                    return false;
                }
                let task = l.order_task(self.talk, &format!("order {t}"), "world.md", "crew");
                self.tasks[t] = Some(task.unwrap());
                true
            }
            Op::Stop(t) => self.tasks[t].is_some_and(|task| l.stop_task(task).unwrap_or(false)),
            Op::Again(t, u) => {
                let Some(task) = self.tasks[t] else {
                    return false;
                };
                if self.tasks[u].is_some() {
                    return false;
                }
                self.tasks[u] = l.try_again(task).ok();
                self.tasks[u].is_some()
            }
            Op::StartByOrder(t, order) => self.tasks[t].is_some_and(|task| {
                let order = self.orders[order - 1];
                let could = l.covered_offers(order).unwrap().contains(&task);
                let did = l.start_by_order(task, order).is_ok();
                assert_eq!(could, did, "what an order covers is what it can start");
                did
            }),
            Op::SetMode(mode) => {
                let was = l.mode_changes().unwrap().last().unwrap().mode;
                if was == mode {
                    return false;
                }
                self.order(Some(was), mode);
                true
            }
            Op::Sail(t) => {
                let Some(task) = self.tasks[t] else {
                    return false;
                };
                // one crew per Task is the crew's rule, not the ledger's
                if self.runs[t].is_some() {
                    return false;
                }
                self.runs[t] = l.create_run(&run(task)).ok();
                self.runs[t].is_some()
            }
            Op::End(t) => {
                let Some(task) = self.tasks[t] else {
                    return false;
                };
                // writing the status it has already is no end
                if l.task(task).unwrap().status != TaskStatus::Active {
                    return false;
                }
                let status = match l.stopped(task).unwrap() {
                    Some(_) => TaskStatus::Blocked,
                    None => TaskStatus::Done,
                };
                self.runs[t].is_none_or(|r| self.end(r).is_ok())
                    && l.set_task_status(task, status).is_ok()
            }
            Op::Dispatch(t) => {
                let Some(task) = self.tasks[t] else {
                    return false;
                };
                if l.task(task).unwrap().status != TaskStatus::Proposed {
                    return false;
                }
                l.record_dispatch(&NewDispatch {
                    task,
                    autonomy: Autonomy::L2,
                    role: "crew".into(),
                    rule: "default".into(),
                    decision: DispatchDecision::Dispatched,
                    reason: "it tried".into(),
                    gate: None,
                    standing: None,
                })
                .is_ok()
            }
            Op::Crash => {
                self.l = Ledger::open(&self.path).unwrap();
                self.order(None, Mode::Pilot);
                true
            }
        }
    }

    /// What the ledger holds. `since` is the spec's own: the ledger keeps it as Task ids.
    fn state(&self, spec: &Spec) -> Spec {
        let log = self.l.talk(self.talk).unwrap();
        let of = |t: TaskId| self.tasks.iter().position(|x| *x == Some(t)).unwrap() + 1;
        Spec {
            stopped: std::array::from_fn(|t| {
                self.tasks[t].is_some_and(|task| self.l.stopped(task).unwrap().is_some())
            }),
            again: std::array::from_fn(|t| {
                let of = |n: &Option<TaskId>| {
                    n.is_some_and(|n| self.l.tries(n).unwrap() == self.tasks[t])
                };
                self.tasks[t].and_then(|_| self.tasks.iter().position(of))
            }),
            reply: log
                .iter()
                .filter(|e| e.kind == TalkKind::Said)
                .map(|e| match e.reply {
                    None => Reply::None,
                    Some(r) if self.l.run(r).unwrap().status == RunStatus::Running => Reply::Open,
                    Some(r) if self.l.run(r).unwrap().stop.unwrap()["reason"] == "aborted" => {
                        Reply::Stopped
                    }
                    Some(_) => Reply::Settled,
                })
                .collect(),
            log: log
                .iter()
                .map(|e| (e.kind, e.offer.map_or(0, of)))
                .collect(),
            offer: std::array::from_fn(|t| match self.tasks[t] {
                None => Offer::None,
                Some(task) => match self.l.task(task).unwrap().status {
                    TaskStatus::Proposed => Offer::Offered,
                    TaskStatus::Active if self.runs[t].is_none() => {
                        assert!(self.l.started_idle().unwrap().contains(&task));
                        Offer::Started
                    }
                    TaskStatus::Active => Offer::Sailing,
                    _ => Offer::Ended,
                },
            }),
            mode: self.l.mode_changes().unwrap().last().unwrap().mode,
            order: self.orders.len(),
            since: spec.since,
            from: spec.from,
            started_by: std::array::from_fn(|t| {
                let start = self.tasks[t].and_then(|task| self.l.started(task).unwrap());
                let order = start.and_then(|s| s.standing);
                order.map_or(0, |o| self.orders.iter().position(|x| *x == o).unwrap() + 1)
            }),
        }
    }
}

/// The spec's step for `op`, or `None` where it is not enabled.
fn step(s: &Spec, op: Op) -> Option<Spec> {
    let mut n = s.clone();
    match op {
        Op::Say => {
            n.log.push((TalkKind::Said, 0));
            n.reply.push(Reply::None);
        }
        Op::ReplyStart(i) => {
            if s.open().is_some() || s.waiting() != Some(i) {
                return None;
            }
            n.reply[i] = Reply::Open;
        }
        Op::Propose(t) => {
            if s.open().is_none() || s.offer[t] != Offer::None {
                return None;
            }
            n.offer[t] = Offer::Offered;
            n.from[t] = s.open();
            n.since[t] = if s.mode == Mode::Yolo { s.order } else { 0 };
        }
        Op::StartByOrder(t, order) => {
            if s.offer[t] != Offer::Offered || order != s.order || !s.covered(t) {
                return None;
            }
            n.offer[t] = Offer::Started;
            n.started_by[t] = order;
            n.log.push((TalkKind::Started, t + 1));
        }
        Op::SetMode(mode) => {
            if mode == s.mode {
                return None;
            }
            n.mode = mode;
            n.order += 1;
        }
        Op::ReplyEnd => n.reply[s.open()?] = Reply::Settled,
        Op::ReplyStop => n.reply[s.open()?] = Reply::Stopped,
        Op::Start(t) | Op::NotYet(t) => {
            if s.offer[t] != Offer::Offered {
                return None;
            }
            let kind = if matches!(op, Op::Start(_)) {
                n.offer[t] = Offer::Started;
                TalkKind::Started
            } else {
                TalkKind::NotYet
            };
            n.log.push((kind, t + 1));
        }
        Op::Order(t) => {
            if s.offer[t] != Offer::None {
                return None;
            }
            n.offer[t] = Offer::Started;
            n.log.push((TalkKind::Started, t + 1));
        }
        Op::Stop(t) => {
            if !matches!(s.offer[t], Offer::Started | Offer::Sailing) || s.stopped[t] {
                return None;
            }
            n.stopped[t] = true;
        }
        Op::Again(t, u) => {
            if s.offer[t] != Offer::Ended || s.again[t].is_some() || s.offer[u] != Offer::None {
                return None;
            }
            n.again[t] = Some(u);
            n.offer[u] = Offer::Started;
            n.log.push((TalkKind::Started, u + 1));
        }
        Op::Sail(t) => {
            if s.offer[t] != Offer::Started || s.stopped[t] {
                return None;
            }
            n.offer[t] = Offer::Sailing;
        }
        Op::End(t) => {
            let ashore = s.offer[t] == Offer::Started && s.stopped[t];
            if s.offer[t] != Offer::Sailing && !ashore {
                return None;
            }
            n.offer[t] = Offer::Ended;
            n.log.push((TalkKind::Ended, t + 1));
        }
        Op::Dispatch(_) => return None,
        // the next session opens in the configured mode
        Op::Crash => {
            n.mode = Mode::Pilot;
            n.order += 1;
        }
    }
    Some(n)
}

fn env(name: &str, default: u64) -> u64 {
    std::env::var(name).map_or(default, |v| v.parse().unwrap())
}

#[test]
fn the_ledger_takes_a_step_exactly_when_the_spec_does() {
    let mut rng = Rng(env("MODEL_SEED", 0x7e5e_0d1a_1035).max(1));
    let steps = env("MODEL_STEPS", 1500) as usize;
    let (mut taken, mut refused, mut by_order) = (0, 0, 0);
    for episode in 0..steps.div_ceil(STEPS_PER_EPISODE) {
        let dir = tempfile::tempdir().unwrap();
        let mut ship = Ship::new(&dir.path().join("ledger.db"));
        let mut spec = Spec {
            log: Vec::new(),
            reply: Vec::new(),
            offer: [Offer::None; TASKS],
            stopped: [false; TASKS],
            again: [None; TASKS],
            mode: Mode::Pilot,
            order: 1,
            since: [0; TASKS],
            from: [None; TASKS],
            started_by: [0; TASKS],
        };
        ship.order(None, Mode::Pilot);
        for n in 0..STEPS_PER_EPISODE {
            let mut draw = || {
                let t = rng.below(TASKS);
                let i = rng.below(spec.reply.len() + 1);
                let op = match rng.below(21) {
                    0 => Op::Say,
                    // half the time the one the spec takes, or replies would hardly ever start
                    1 => Op::ReplyStart(i),
                    2 => Op::ReplyStart(spec.waiting().unwrap_or(i)),
                    3 => Op::Propose(t),
                    4 => Op::ReplyEnd,
                    5 if rng.below(2) == 0 => Op::Start(t),
                    5 => Op::ReplyEnd,
                    6 => Op::NotYet(t),
                    7 | 8 => Op::Sail(t),
                    9 => Op::End(t),
                    10 => Op::Dispatch(t),
                    11 => Op::Stop(t),
                    12 => Op::Again(t, rng.below(TASKS)),
                    13 => Op::SetMode(Mode::ALL[rng.below(4)]),
                    15 if rng.below(3) == 0 => Op::StartByOrder(t, spec.order),
                    // mostly one the order covers, or hardly any would start by itself
                    14..=16 => {
                        match (0..TASKS)
                            .find(|&t| spec.offer[t] == Offer::Offered && spec.covered(t))
                        {
                            Some(t) => Op::StartByOrder(t, spec.order),
                            // or the next thing that has to come before one is
                            None if spec.mode != Mode::Yolo => Op::SetMode(Mode::Yolo),
                            None if spec.open().is_none() => match spec.waiting() {
                                Some(i) => Op::ReplyStart(i),
                                None => Op::Say,
                            },
                            None if spec.offer.contains(&Offer::Offered) => Op::ReplyEnd,
                            None => Op::Propose(t),
                        }
                    }
                    // An order over or not, of this session: only the process that recorded an order
                    // holds it, and that process is gone after a crash.
                    17 => {
                        let opened = ship.orders.iter().position(|o| Some(*o) == ship.session);
                        let first = opened.unwrap() + 1;
                        Op::StartByOrder(t, first + rng.below(spec.order - first + 1))
                    }
                    // seldom, or few Tasks would be left to offer
                    18 if rng.below(6) == 0 => Op::Order(t),
                    18 => Op::Propose(t),
                    19 if rng.below(3) == 0 => Op::ReplyStop,
                    19 => Op::Propose(t),
                    _ => Op::Crash,
                };
                (t, op)
            };
            let (mut t, mut op) = draw();
            // a second draw now and then, or most steps would be refusals once the work is over
            if step(&spec, op).is_none() && n % 3 == 0 {
                (t, op) = draw();
            }
            let next = step(&spec, op);
            // An End the spec refuses for a started Task no crew took up: the ledger leaves a
            // status to whoever settles, so only the spec's own order is walked there.
            if matches!(op, Op::End(_)) && next.is_none() && spec.offer[t] == Offer::Started {
                continue;
            }
            let took = ship.perform(op);
            assert_eq!(
                took,
                next.is_some(),
                "episode {episode} step {n}: {op:?} at {spec:?}"
            );
            if let Some(next) = next {
                spec = next;
                taken += 1;
                by_order += usize::from(matches!(op, Op::StartByOrder(..)));
            } else {
                refused += 1;
            }
            assert_eq!(
                ship.state(&spec),
                spec,
                "episode {episode} step {n}: after {op:?}"
            );
        }
    }
    assert!(
        taken > steps / 4 && refused > steps / 4,
        "{taken} {refused}"
    );
    assert!(by_order > steps / 500, "{by_order}");
}

#[test]
fn a_standing_order_is_the_sovereigns_and_a_dispatch_under_it_ends_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    let mut ship = Ship::new(&path);
    ship.order(None, Mode::Yolo);
    let order = ship.orders[0];
    let new = |title: &str| NewTask {
        title: title.into(),
        serves: "world.md".into(),
        status: TaskStatus::Proposed,
        parent: None,
        created_by: None,
    };
    let sent = |task| NewDispatch {
        task,
        autonomy: Autonomy::L2,
        role: "crew".into(),
        rule: "default".into(),
        decision: DispatchDecision::Dispatched,
        reason: "it is ready".into(),
        gate: None,
        standing: Some(order),
    };
    let first = ship.l.create_task(&new("first")).unwrap();
    let second = ship.l.create_task(&new("second")).unwrap();
    assert_eq!(ship.l.ready_tasks().unwrap(), [first, second]);
    ship.l.record_dispatch(&sent(first)).unwrap();
    assert_eq!(ship.l.ready_tasks().unwrap(), [second]);
    assert_eq!(ship.l.dispatches(first).unwrap()[0].standing, Some(order));
    ship.order(Some(Mode::Yolo), Mode::Auto);
    assert!(ship.l.record_dispatch(&sent(second)).is_err());
    assert_eq!(ship.l.task(second).unwrap().status, TaskStatus::Proposed);

    let conn = rusqlite::Connection::open(&path).unwrap();
    for sql in [
        "UPDATE mode_changes SET mode = 'yolo'",
        "DELETE FROM mode_changes",
        "INSERT INTO mode_changes (mode, who, how, newest_task, at)
         VALUES ('yolo', 'theseus', 'it wanted to', 0, 'now')",
    ] {
        assert!(conn.execute_batch(sql).is_err(), "{sql}");
    }
}

#[test]
fn a_conversation_is_append_only_and_keeps_what_a_message_was_about() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    let ship = Ship::new(&path);
    let l = &ship.l;
    let asking = l
        .create_execution(&NewExecution {
            run_id: None,
            code: "1".into(),
            origin: Origin::Waking,
            plank_set: PlankSet::default(),
            role: "crew".into(),
            model: None,
        })
        .unwrap();
    let key = CallKey {
        name: "petition.ask".into(),
        args_hash: "h".into(),
    };
    let petition = l
        .park(asking, 1, "Sort them?", Some((&key, Grade::Park)), &[])
        .unwrap();
    let said = l
        .say(ship.talk, "Why now?", Some(Ref::Petition(petition)))
        .unwrap();
    assert_eq!(said.to_string(), "talk/1");
    assert_eq!(
        l.talk(ship.talk).unwrap()[0].about,
        Some(Ref::Petition(petition))
    );
    // talking it over leaves it open
    assert_eq!(l.open_petitions().unwrap().len(), 1);
    assert!(l.say(ship.talk, "", None).is_err(), "nothing was said");
    assert!(l.say(TaskId(99), "hello", None).is_err(), "no conversation");

    let conn = rusqlite::Connection::open(&path).unwrap();
    for sql in [
        "UPDATE talk SET text = 'other'",
        "DELETE FROM talk",
        "DELETE FROM conversations",
        "UPDATE conversations SET task_id = 7",
    ] {
        assert!(conn.execute_batch(sql).is_err(), "{sql}");
    }
}

#[test]
fn a_retry_answers_the_message_its_first_run_took_up() {
    let dir = tempfile::tempdir().unwrap();
    let ship = Ship::new(&dir.path().join("ledger.db"));
    let l = &ship.l;
    let said = l.say(ship.talk, "hello", None).unwrap();
    let first = l
        .create_reply(said, &run(ship.talk), &Attempt::default())
        .unwrap();
    ship.end(first).unwrap();
    let retry = Attempt {
        chain: Vec::new(),
        retry_of: Some(first),
    };
    let second = l.create_run_with(&run(ship.talk), &retry).unwrap();
    assert_eq!(l.message_of(second).unwrap().unwrap().id, said);
    assert_eq!(l.last_attempt(first).unwrap(), second);
    assert_eq!(l.waiting_message(ship.talk).unwrap(), None);
}
