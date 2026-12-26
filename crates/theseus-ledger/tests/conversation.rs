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
    /// An attempt failed, and the next has not begun.
    Between,
    /// At the last attempt.
    Last,
    Settled,
    /// By the sovereign.
    Stopped,
}

/// `Answerers`: this bridge, or anyone else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    Bridge,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Offer {
    None,
    Offered,
    Replaced,
    Started,
    Sailing,
    Ended,
}

/// Conversation.tla's variables that live in the ledger. `log` holds (kind, task), the task a
/// message is about among them, from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Spec {
    log: Vec<(TalkKind, usize)>,
    reply: Vec<Reply>,
    offer: [Offer; TASKS],
    stopped: [bool; TASKS],
    again: [Option<usize>; TASKS],
    newer: [Option<usize>; TASKS],
    /// The spec's `SameTitle`, here for every title by itself.
    title: [usize; TASKS],
    /// The mode in force, and the order it is.
    mode: Mode,
    order: usize,
    /// `since[t]`: the standing order in force when `t` was offered, 0 without one.
    since: [usize; TASKS],
    /// `startedBy[t]`: 0 for the sovereign.
    started_by: [usize; TASKS],
    /// `from[t]`: the message whose reply offered `t`, by its place.
    from: [Option<usize>; TASKS],
    giver: [Option<Who>; TASKS],
    talking: Option<Who>,
}

impl Spec {
    /// `Covered(t)`.
    fn covered(&self, t: usize) -> bool {
        self.mode == Mode::Yolo
            && self.since[t] == self.order
            && !self.log.contains(&(TalkKind::NotYet, t + 1))
            && self.giver[t] == Some(Who::Bridge)
            && self.from[t].is_some_and(|i| self.reply[i] == Reply::Settled)
            && !self.brings_back(t)
    }
    /// `BringsBack(t)`.
    fn brings_back(&self, t: usize) -> bool {
        let said = |i| self.log.iter().filter(|e| e.0 == TalkKind::Said).nth(i);
        let about = self.from[t].and_then(said).map_or(0, |e| e.1);
        let start = |u: &usize| {
            self.log
                .iter()
                .position(|e| *e == (TalkKind::Started, u + 1))
        };
        let twins = self.twins(t, self.title[t]);
        let last = twins.filter(|u| start(u).is_some()).max_by_key(start);
        about > 0 && self.stopped[about - 1]
            || last.is_some_and(|u| self.stopped[u])
            || (0..TASKS).any(|u| self.newer[u] == Some(t) && self.brings_back(u))
    }
    fn waiting(&self) -> Option<usize> {
        self.reply.iter().position(|r| *r == Reply::None)
    }
    fn open(&self) -> Option<usize> {
        let open = |r: &Reply| matches!(r, Reply::Open | Reply::Between | Reply::Last);
        self.reply.iter().position(open)
    }
    fn twins(&self, t: usize, title: usize) -> impl Iterator<Item = usize> + '_ {
        let there = move |u: &usize| *u != t && self.offer[*u] != Offer::None;
        (0..TASKS).filter(move |u| there(u) && self.title[*u] == title)
    }
    /// `Answering`, and somebody at it.
    fn answering(&self) -> Option<usize> {
        self.talking?;
        self.open().filter(|i| self.reply[*i] != Reply::Between)
    }
}

#[derive(Debug, Clone, Copy)]
enum Op {
    /// About that Task, if there is one.
    Say(Option<usize>),
    ReplyStart(usize, Who),
    ReplyResume(Who),
    AttemptFails,
    Retry,
    /// The Task, the offers it names, a bit for each, and its title.
    Propose(usize, usize, usize),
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
    OtherDies,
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
    /// This bridge's name: the process that opened the session.
    bridge: String,
    /// Volatile, like the spec's.
    talking: Option<Who>,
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
            bridge: String::new(),
            talking: None,
        }
    }

    /// `who` takes up the answer whose last attempt is `run`.
    fn take_up(&mut self, run: RunId, who: Who) {
        let bridge = (who == Who::Bridge).then_some(self.bridge.as_str());
        self.l.record_answerer(run, bridge).unwrap();
        self.talking = Some(who);
    }

    fn attempt(&self, retry_of: Option<RunId>) -> Attempt {
        Attempt {
            chain: vec!["deep".into(), "fast".into()],
            retry_of,
            goes_on: None,
        }
    }

    /// The last attempt at the reply under way, if it is one of `at`.
    fn reply_at(&self, at: &[Reply]) -> Option<RunId> {
        let run = self.replies.last()?;
        at.contains(&self.reply(*run)).then_some(*run)
    }

    /// How the reply stands whose last attempt is `run`.
    fn reply(&self, run: RunId) -> Reply {
        let run = self.l.run(run).unwrap();
        let reason = run.stop.map(|s| s["reason"].as_str().unwrap().to_owned());
        match (reason.as_deref(), run.retry_of) {
            (None, None) => Reply::Open,
            (None, Some(_)) => Reply::Last,
            (Some("error"), None) => Reply::Between,
            (Some("aborted"), _) => Reply::Stopped,
            _ => Reply::Settled,
        }
    }

    /// The sovereign sets the mode, or a session opens in it (`was` is `None`).
    fn order(&mut self, was: Option<Mode>, mode: Mode) {
        if was.is_none() {
            self.bridge = format!("bridge {}", self.orders.len());
        }
        let id = self
            .l
            .record_mode_in(
                Some(&self.bridge),
                &NewModeChange {
                    session: was.and(self.session),
                    was,
                    mode,
                    how: "Shift+Tab".into(),
                    at: "2026-12-25T00:00:00.000Z".into(),
                },
            )
            .unwrap();
        if was.is_none() {
            self.session = Some(id);
        }
        self.orders.push(id);
    }

    fn end(&self, run: RunId, reason: &str) -> Result<()> {
        let stop = (EntryKind::End, json!({ "reason": reason }));
        self.l.append_session(run, &[stop])
    }

    /// Performs `op`; whether the ledger took it.
    fn perform(&mut self, op: Op) -> bool {
        let l = &self.l;
        match op {
            Op::Say(about) => {
                let n = self.messages.len();
                let about = about.map(|t| Ref::Task(self.tasks[t].unwrap()));
                let said = l.say(self.talk, &format!("message {n}"), about).unwrap();
                self.messages.push(said);
                true
            }
            Op::ReplyStart(i, who) => {
                let Some(m) = self.messages.get(i) else {
                    return false;
                };
                match l.create_reply(*m, &run(self.talk), &self.attempt(None)) {
                    Ok(r) => {
                        assert_eq!(l.message_of(r).unwrap().unwrap().id, *m);
                        self.replies.push(r);
                        self.take_up(r, who);
                        true
                    }
                    Err(_) => false,
                }
            }
            // The lock on answering, which is freed when its process ends, is not the ledger's.
            Op::ReplyResume(who) => {
                let open = self.reply_at(&[Reply::Open, Reply::Between, Reply::Last]);
                let free = open.filter(|_| self.talking.is_none());
                if let Some(r) = free {
                    self.take_up(r, who);
                }
                free.is_some()
            }
            Op::AttemptFails => {
                let at = self.reply_at(&[Reply::Open]);
                self.talking.is_some() && at.is_some_and(|r| self.end(r, "error").is_ok())
            }
            Op::Retry => {
                let due = self.reply_at(&[Reply::Between]);
                let Some(failed) = due.filter(|_| self.talking.is_some()) else {
                    return false;
                };
                let next = l.create_run_with(&run(self.talk), &self.attempt(Some(failed)));
                *self.replies.last_mut().unwrap() = next.unwrap();
                true
            }
            Op::Propose(t, named, title) => {
                let at = self.reply_at(&[Reply::Open, Reply::Last]);
                let Some(r) = &at.filter(|_| self.talking.is_some()) else {
                    return false;
                };
                if self.tasks[t].is_some() {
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
                let replaces = (0..TASKS).filter(|u| named & (1 << u) != 0);
                let orders = Orders {
                    replaces: replaces
                        .map(|u| self.tasks[u].unwrap_or(TaskId(99_999)))
                        .collect(),
                    ..Orders::default()
                };
                let new = NewTask {
                    // as a model may write it the second time
                    title: [format!("Offer {title}"), format!("  offer  {title}.")][t % 2].clone(),
                    serves: "world.md".into(),
                    status: TaskStatus::Proposed,
                    parent: Some(self.talk),
                    created_by: Some((call, 1)),
                };
                self.tasks[t] = l.create_task_with(&new, &orders).ok();
                self.tasks[t].is_some()
            }
            Op::ReplyEnd | Op::ReplyStop => {
                let at = self.reply_at(&[Reply::Open, Reply::Last]);
                let Some(r) = at.filter(|_| self.talking.is_some()) else {
                    return false;
                };
                let how = match op {
                    Op::ReplyStop => "aborted",
                    // no model is left to try
                    _ if self.reply(r) == Reply::Last => "error",
                    _ => "stop",
                };
                self.end(r, how).unwrap();
                self.talking = None;
                true
            }
            Op::Start(t) | Op::NotYet(t) => self.tasks[t]
                .is_some_and(|task| l.decide_offer(task, matches!(op, Op::Start(_))).is_ok()),
            Op::Order(t) => {
                if self.tasks[t].is_some() {
                    return false;
                }
                let task = l.order_task(
                    self.talk,
                    &format!("offer {}", TASKS + t),
                    "world.md",
                    "crew",
                );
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
                self.tasks[u] = l.try_again(task, false).ok();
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
                let status = match l.is_stopped(task).unwrap() {
                    true => TaskStatus::Failed,
                    false => TaskStatus::Done,
                };
                self.runs[t].is_none_or(|r| self.end(r, "stop").is_ok())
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
                    pick: None,
                    word: None,
                })
                .is_ok()
            }
            Op::Crash => {
                self.l = Ledger::open(&self.path).unwrap();
                self.order(None, Mode::Pilot);
                self.talking = self.talking.filter(|w| *w == Who::Other);
                true
            }
            Op::OtherDies => {
                let dies = self.talking == Some(Who::Other);
                self.talking = self.talking.filter(|_| !dies);
                dies
            }
        }
    }

    /// What the ledger holds. `since` is the spec's own: the ledger keeps it as Task ids.
    fn state(&self, spec: &Spec) -> Spec {
        let log = self.l.talk(self.talk).unwrap();
        let of = |t: TaskId| self.tasks.iter().position(|x| *x == Some(t)).unwrap() + 1;
        Spec {
            stopped: std::array::from_fn(|t| {
                self.tasks[t].is_some_and(|task| self.l.is_stopped(task).unwrap())
            }),
            again: std::array::from_fn(|t| {
                let of = |n: &Option<TaskId>| {
                    n.is_some_and(|n| self.l.tries(n).unwrap() == self.tasks[t])
                };
                self.tasks[t].and_then(|_| self.tasks.iter().position(of))
            }),
            newer: std::array::from_fn(|t| {
                let by = self.tasks[t].map(|task| {
                    let by = |u: &Option<TaskId>| {
                        u.is_some_and(|u| self.l.replaced_by(u).unwrap().contains(&task))
                    };
                    self.tasks.iter().position(by)
                });
                by.flatten()
            }),
            title: spec.title,
            reply: log
                .iter()
                .filter(|e| e.kind == TalkKind::Said)
                .map(|e| {
                    e.reply.map_or(Reply::None, |first| {
                        self.reply(self.l.last_attempt(first).unwrap())
                    })
                })
                .collect(),
            log: log
                .iter()
                .map(|e| match e.about {
                    Some(Ref::Task(t)) => (e.kind, of(t)),
                    _ => (e.kind, e.offer.map_or(0, of)),
                })
                .collect(),
            offer: std::array::from_fn(|t| match self.tasks[t] {
                None => Offer::None,
                Some(task) => match self.l.task(task).unwrap().status {
                    TaskStatus::Proposed => Offer::Offered,
                    TaskStatus::Replaced => Offer::Replaced,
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
            giver: spec.giver,
            talking: self.talking,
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
        Op::Say(about) => {
            n.log.push((TalkKind::Said, about.map_or(0, |t| t + 1)));
            n.reply.push(Reply::None);
        }
        Op::ReplyStart(i, who) => {
            if s.open().is_some() || s.waiting() != Some(i) {
                return None;
            }
            n.reply[i] = Reply::Open;
            n.talking = Some(who);
        }
        Op::ReplyResume(who) => {
            if s.open().is_none() || s.talking.is_some() {
                return None;
            }
            n.talking = Some(who);
        }
        Op::AttemptFails => {
            let i = s.answering().filter(|i| s.reply[*i] == Reply::Open)?;
            n.reply[i] = Reply::Between;
        }
        Op::Retry => {
            s.talking?;
            let i = s.open().filter(|i| s.reply[*i] == Reply::Between)?;
            n.reply[i] = Reply::Last;
        }
        Op::Propose(t, named, title) => {
            if s.answering().is_none() || s.offer[t] != Offer::None {
                return None;
            }
            for u in (0..TASKS).filter(|u| named & (1 << u) != 0) {
                if s.offer[u] != Offer::Offered {
                    return None;
                }
                n.offer[u] = Offer::Replaced;
                n.newer[u] = Some(t);
            }
            for u in s.twins(t, title) {
                match s.offer[u] {
                    Offer::Started | Offer::Sailing => return None,
                    Offer::Offered => {
                        n.offer[u] = Offer::Replaced;
                        n.newer[u] = Some(t);
                    }
                    _ => {}
                }
            }
            n.title[t] = title;
            n.offer[t] = Offer::Offered;
            n.from[t] = s.answering();
            n.giver[t] = s.talking;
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
        Op::ReplyEnd | Op::ReplyStop => {
            n.reply[s.answering()?] = match op {
                Op::ReplyStop => Reply::Stopped,
                _ => Reply::Settled,
            };
            n.talking = None;
        }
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
            n.title[t] = TASKS + t;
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
            n.title[u] = s.title[t];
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
            n.talking = s.talking.filter(|w| *w == Who::Other);
        }
        Op::OtherDies => {
            s.talking.filter(|w| *w == Who::Other)?;
            n.talking = None;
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
    let (mut taken, mut refused, mut by_order, mut anew) = (0, 0, 0, 0);
    for episode in 0..steps.div_ceil(STEPS_PER_EPISODE) {
        let dir = tempfile::tempdir().unwrap();
        let mut ship = Ship::new(&dir.path().join("ledger.db"));
        let mut spec = Spec {
            log: Vec::new(),
            reply: Vec::new(),
            offer: [Offer::None; TASKS],
            stopped: [false; TASKS],
            again: [None; TASKS],
            newer: [None; TASKS],
            title: [0; TASKS],
            mode: Mode::Pilot,
            order: 1,
            since: [0; TASKS],
            from: [None; TASKS],
            giver: [None; TASKS],
            talking: None,
            started_by: [0; TASKS],
        };
        ship.order(None, Mode::Pilot);
        for n in 0..STEPS_PER_EPISODE {
            let mut draw = || {
                let t = rng.below(TASKS);
                let i = rng.below(spec.reply.len() + 1);
                // mostly other work; else one or two offers changed, one named and one by its title
                let named = [0, 0, 0, 1 << rng.below(TASKS), rng.below(1 << TASKS)][rng.below(5)];
                let mut title = if rng.below(3) == 0 { 0 } else { t };
                // or the title of work that was stopped
                if let Some(u) = spec.stopped.iter().position(|s| *s)
                    && rng.below(4) == 0
                {
                    title = spec.title[u];
                }
                let propose = Op::Propose(t, named, title);
                // mostly this bridge answers, or little would be covered
                let who = [Who::Bridge, Who::Bridge, Who::Bridge, Who::Other][rng.below(4)];
                // now and then about work, mostly such as was stopped
                let there = |u: &usize| spec.offer[*u] != Offer::None;
                let about = match rng.below(4) {
                    0 => (0..TASKS).find(|u| spec.stopped[*u]),
                    1 => Some(rng.below(TASKS)).filter(there),
                    _ => None,
                };
                let at_work = |o: &Offer| matches!(o, Offer::Started | Offer::Sailing);
                // in some episodes work is stopped early, and offered again in yolo
                let bring = episode % 4 == 0 && rng.below(2) == 0;
                let stopped = spec.stopped.contains(&true);
                let roll = match rng.below(33) {
                    18.. if bring && stopped => 14 + rng.below(2),
                    roll => roll,
                };
                let op = match roll {
                    18.. if bring && !stopped => match spec.offer.iter().position(at_work) {
                        Some(t) => Op::Stop(t),
                        None => Op::Order(t),
                    },
                    0 => Op::Say(about),
                    // half the time the one the spec takes, or replies would hardly ever start
                    1 => Op::ReplyStart(i, who),
                    2 => Op::ReplyStart(spec.waiting().unwrap_or(i), who),
                    3 => propose,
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
                    // often one the order does not cover, though it was offered under it
                    15 | 28 => {
                        let near = |&t: &usize| {
                            spec.offer[t] == Offer::Offered
                                && spec.since[t] == spec.order
                                && !spec.covered(t)
                        };
                        Op::StartByOrder((0..TASKS).find(near).unwrap_or(t), spec.order)
                    }
                    // mostly one the order covers, or hardly any would start by itself
                    14 | 16 | 26 | 27 | 29 => {
                        match (0..TASKS)
                            .find(|&t| spec.offer[t] == Offer::Offered && spec.covered(t))
                        {
                            Some(t) => Op::StartByOrder(t, spec.order),
                            // or the next thing that has to come before one is
                            None if spec.mode != Mode::Yolo => Op::SetMode(Mode::Yolo),
                            None if spec.open().is_none() => match spec.waiting() {
                                Some(i) => Op::ReplyStart(i, who),
                                None => Op::Say(about),
                            },
                            None if spec.talking.is_none() => Op::ReplyResume(who),
                            None if spec.answering().is_none() => Op::Retry,
                            None if spec.offer.contains(&Offer::Offered) => Op::ReplyEnd,
                            None => propose,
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
                    18 => propose,
                    19 if rng.below(3) == 0 => Op::ReplyStop,
                    19 => propose,
                    20 | 21 => Op::ReplyResume(who),
                    22 => Op::AttemptFails,
                    23 => Op::Retry,
                    24 => Op::OtherDies,
                    // an offer changed, or the next thing that has to come before one can be
                    30.. => {
                        let at = |o| spec.offer.iter().position(|x| *x == o);
                        match (at(Offer::Offered), at(Offer::None), spec.answering()) {
                            (Some(old), Some(t), Some(_)) if title == 0 => {
                                Op::Propose(t, 0, spec.title[old])
                            }
                            (Some(old), Some(t), Some(_)) => Op::Propose(t, 1 << old, t),
                            (None, Some(t), Some(_)) => Op::Propose(t, 0, t),
                            (.., None) if spec.open().is_some() => Op::ReplyResume(who),
                            (.., None) if spec.waiting().is_none() => Op::Say(about),
                            _ => Op::ReplyStart(spec.waiting().unwrap_or(i), who),
                        }
                    }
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
                anew += usize::from(next.newer != spec.newer);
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
    assert!(anew > steps / 100, "{anew}");
}

/// Conversation.tla `BringsBack`: every way in which an offer may bring back stopped work, and work
/// that was stopped once and picked since is like any other.
#[test]
fn an_order_starts_nothing_that_was_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let mut ship = Ship::new(&dir.path().join("ledger.db"));
    ship.order(None, Mode::Yolo);
    let answers =
        |ship: &mut Ship, about: Option<usize>, (t, named, title): (usize, usize, usize)| {
            let n = ship.messages.len();
            assert!(ship.perform(Op::Say(about)));
            assert!(ship.perform(Op::ReplyStart(n, Who::Bridge)));
            assert!(ship.perform(Op::Propose(t, named, title)));
            assert!(ship.perform(Op::ReplyEnd));
        };
    // task 0 is ordered and stopped; its title is TASKS
    assert!(ship.perform(Op::Order(0)) && ship.perform(Op::Stop(0)));
    assert!(ship.perform(Op::End(0)));

    // an answer about it, with another title
    answers(&mut ship, Some(0), (1, 0, 1));
    assert!(!ship.perform(Op::StartByOrder(1, 1)));
    // what takes the place of that offer, in answer to something else
    answers(&mut ship, None, (2, 1 << 1, 2));
    assert!(!ship.perform(Op::StartByOrder(2, 1)));
    assert!(ship.perform(Op::Start(2)), "their own pick starts it");
    assert!(ship.perform(Op::Sail(2)) && ship.perform(Op::End(2)));

    // its title, in answer to something else
    ship.tasks[1] = None;
    answers(&mut ship, None, (1, 0, TASKS));
    assert!(!ship.perform(Op::StartByOrder(1, 1)));
    assert!(ship.perform(Op::Start(1)) && ship.perform(Op::Sail(1)));
    assert!(ship.perform(Op::End(1)));
    // the last one of that title was picked, and came to its end
    ship.tasks[2] = None;
    answers(&mut ship, None, (2, 0, TASKS));
    assert!(ship.perform(Op::StartByOrder(2, 1)));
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
        pick: None,
        word: None,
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

/// One answer given by `who` under an order of the bridge, with an offer in it.
fn offered(ship: &mut Ship, who: Who) -> TaskId {
    ship.order(None, Mode::Yolo);
    assert!(ship.perform(Op::Say(None)));
    assert!(ship.perform(Op::ReplyStart(0, who)));
    assert!(ship.perform(Op::Propose(0, 0, 0)));
    ship.tasks[0].unwrap()
}

#[test]
fn an_answer_between_two_attempts_is_not_over_and_its_offer_waits() {
    let dir = tempfile::tempdir().unwrap();
    let begin = |name: &str| {
        let mut ship = Ship::new(&dir.path().join(name));
        let task = offered(&mut ship, Who::Bridge);
        assert!(ship.perform(Op::AttemptFails));
        let order = ship.orders[0];
        assert_eq!(ship.l.covered_offers(order).unwrap(), []);
        let refused = ship.l.start_by_order(task, order).unwrap_err().to_string();
        assert!(refused.contains("is not over"), "{refused}");
        // nor is the next message taken up before it
        assert!(ship.perform(Op::Say(None)));
        assert!(!ship.perform(Op::ReplyStart(1, Who::Bridge)));
        (ship, task, order)
    };
    // the retry answers
    let (mut ship, task, order) = begin("answers");
    assert!(ship.perform(Op::Retry));
    assert_eq!(ship.l.covered_offers(order).unwrap(), [], "at it again");
    ship.end(ship.replies[0], "stop").unwrap();
    assert_eq!(ship.l.covered_offers(order).unwrap(), [task]);
    ship.l.start_by_order(task, order).unwrap();
    // the retry fails too, and no model is left
    let (mut ship, task, order) = begin("exhausted");
    assert!(ship.perform(Op::Retry));
    ship.end(ship.replies[0], "error").unwrap();
    assert_eq!(ship.l.covered_offers(order).unwrap(), [task]);
    assert!(ship.perform(Op::ReplyStart(1, Who::Bridge)));
    // the process died there: only the sovereign starts it, and they can
    let (ship, task, order) = begin("died");
    drop(ship);
    let l = Ledger::open(&dir.path().join("died")).unwrap();
    assert!(l.start_by_order(task, order).is_err());
    l.decide_offer(task, true).unwrap();
    assert_eq!(l.started(task).unwrap().unwrap().standing, None);
}

#[test]
fn a_standing_order_covers_only_what_its_own_bridge_offered() {
    let dir = tempfile::tempdir().unwrap();
    let mut ship = Ship::new(&dir.path().join("ledger.db"));
    let theirs = offered(&mut ship, Who::Other);
    let yolo = ship.orders[0];
    // whoever it was dies, and the bridge gives the rest of that answer
    assert!(ship.perform(Op::OtherDies) && ship.perform(Op::ReplyResume(Who::Bridge)));
    assert!(ship.perform(Op::Propose(1, 0, 1)) && ship.perform(Op::ReplyEnd));
    let ours = ship.tasks[1].unwrap();
    assert_eq!(ship.l.covered_offers(yolo).unwrap(), [ours]);
    let refused = ship.l.start_by_order(theirs, yolo).unwrap_err().to_string();
    assert!(refused.contains("not offered by an answer of"), "{refused}");
    // another bridge in yolo beside it covers neither, and an order of no bridge nothing at all
    ship.order(None, Mode::Yolo);
    let beside = ship.orders[1];
    let nobodys = NewModeChange {
        session: None,
        was: None,
        mode: Mode::Yolo,
        how: "Shift+Tab".into(),
        at: "2026-12-25T00:00:00.000Z".into(),
    };
    let nobodys = ship.l.record_mode(&nobodys).unwrap();
    for order in [beside, nobodys] {
        assert_eq!(ship.l.covered_offers(order).unwrap(), []);
        assert!(ship.l.start_by_order(ours, order).is_err());
    }
    ship.l.start_by_order(ours, yolo).unwrap();
    ship.l.decide_offer(theirs, true).unwrap();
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
    ship.end(first, "stop").unwrap();
    let retry = Attempt {
        chain: Vec::new(),
        retry_of: Some(first),
        goes_on: None,
    };
    let second = l.create_run_with(&run(ship.talk), &retry).unwrap();
    assert_eq!(l.message_of(second).unwrap().unwrap().id, said);
    assert_eq!(l.last_attempt(first).unwrap(), second);
    let all = l.last_attempts(l.message_of(first).unwrap().unwrap().conversation);
    assert_eq!(all.unwrap().get(&first), Some(&second));
    assert_eq!(l.waiting_message(ship.talk).unwrap(), None);
}

/// Work that a limit ended goes on in the Task that tries it again: from the last message of the run
/// before, and only from there. An answer in the talk is no such work.
#[test]
fn only_work_that_a_limit_ended_goes_on_in_another_task() {
    let dir = tempfile::tempdir().unwrap();
    let mut ship = Ship::new(&dir.path().join("ledger.db"));
    let task = offered(&mut ship, Who::Bridge);
    let l = &ship.l;
    ship.end(ship.replies[0], "budget").unwrap();
    assert_eq!(l.cut_short(ship.talk).unwrap(), None, "an answer");
    let going_on = |of| Attempt {
        goes_on: Some(of),
        ..Attempt::default()
    };
    let work = |task, how: &str, words: &[&str]| {
        let run = l.create_run(&run(task)).unwrap();
        for w in words {
            l.append_session(run, &[(EntryKind::Message, json!(w))])
                .unwrap();
        }
        ship.end(run, how).unwrap();
        l.set_task_status(task, TaskStatus::Failed).unwrap();
        run
    };
    l.decide_offer(task, true).unwrap();
    let first = work(task, "budget", &["the briefing", "half of it"]);
    assert_eq!(l.cut_short(task).unwrap(), Some(first));
    assert_eq!(l.goes_on(task).unwrap(), None, "it is the first itself");
    assert!(l.create_run_with(&run(task), &going_on(first)).is_err());

    let again = l.try_again(task, false).unwrap();
    assert_eq!(l.goes_on(again).unwrap(), Some(first));
    let answer = ship.replies[0];
    assert!(l.create_run_with(&run(again), &going_on(answer)).is_err());
    let second = l.create_run_with(&run(again), &going_on(first)).unwrap();
    let words = |run| -> Vec<String> {
        let all = l.session(run).unwrap().into_iter();
        all.map(|e| e.body.as_str().unwrap_or("end").to_owned())
            .collect()
    };
    assert_eq!(words(second), ["the briefing", "half of it"], "not its end");
    assert_eq!(l.run(second).unwrap().retry_of, None);
    assert_eq!(l.run_dir(second).unwrap(), l.run_dir(first).unwrap());
    l.append_session(second, &[(EntryKind::Message, json!("the rest"))])
        .unwrap();
    ship.end(second, "error").unwrap();
    l.set_task_status(again, TaskStatus::Failed).unwrap();
    assert_eq!(words(first), ["the briefing", "half of it", "end"]);

    // no limit ended that one: the next starts over
    assert_eq!(l.cut_short(again).unwrap(), None);
    let third = l.try_again(again, false).unwrap();
    assert_eq!(l.goes_on(third).unwrap(), None);
    assert!(l.create_run_with(&run(third), &going_on(second)).is_err());
    let over = l.create_run(&run(third)).unwrap();
    assert!(words(over).is_empty());
}

/// What waited for an offer waits for the one that took its place, nothing comes to wait for itself,
/// and nobody gets around it.
#[test]
fn an_offer_made_anew_keeps_its_place_in_the_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    let mut ship = Ship::new(&path);
    ship.order(None, Mode::Pilot);
    assert!(ship.perform(Op::Say(None)) && ship.perform(Op::ReplyStart(0, Who::Bridge)));
    let l = &ship.l;
    let mut n = 0;
    let mut offer = |title: &str, after: &[TaskId], replaces: &[TaskId]| {
        n += 1;
        let script = NewExecution {
            run_id: None,
            code: String::new(),
            origin: Origin::Waking,
            plank_set: PlankSet::default(),
            role: "theseus".into(),
            model: None,
        };
        let run = ship.replies[0];
        let call = l.create_call_execution(run, &format!("call {n}"), &script);
        let new = NewTask {
            title: title.into(),
            serves: "world.md".into(),
            status: TaskStatus::Proposed,
            parent: Some(ship.talk),
            created_by: Some((call.unwrap(), 1)),
        };
        let orders = Orders {
            after: after.to_vec(),
            replaces: replaces.to_vec(),
            ..Orders::default()
        };
        let made = l.create_task_with(&new, &orders);
        // the same call again, after a crash, makes nothing new
        if let Ok(id) = made {
            assert_eq!(l.create_task_with(&new, &orders).unwrap(), id);
        }
        made.map_err(|e| e.to_string())
    };
    let first = offer("Write the letter", &[], &[]).unwrap();
    let send = offer("Send the letter", &[first], &[]).unwrap();
    let other = offer("Write the letter to C++", &[], &[]).unwrap();
    // after itself in the line, so it is other work, whatever its title
    let proof = offer("Write the letter", &[send], &[]).unwrap();
    assert_eq!(l.task(first).unwrap().status, TaskStatus::Proposed);

    let why = offer("Write it shorter", &[send], &[first]).unwrap_err();
    assert!(why.contains("offer that work anew too"), "{why}");
    assert_eq!(l.task(first).unwrap().status, TaskStatus::Proposed);

    let shorter = offer("Write it shorter", &[], &[first, proof]).unwrap();
    assert_eq!(l.replaced_by(shorter).unwrap(), [first, proof]);
    assert_eq!(l.task(send).unwrap().after, [shorter]);
    assert_eq!(l.task(other).unwrap().status, TaskStatus::Proposed);
    let last = offer("write it shorter.", &[], &[]).unwrap();
    assert_eq!(l.newer_offer(first).unwrap(), Some(last));
    assert_eq!(l.task(send).unwrap().after, [last]);
    let waiting: Vec<TaskId> = (l.tasks(TaskStatus::Proposed).unwrap().iter())
        .map(|t| t.id)
        .collect();
    assert_eq!(waiting, [send, other, last]);
    assert_eq!(l.tasks(TaskStatus::Replaced).unwrap().len(), 3);

    let why = l.decide_offer(first, true).unwrap_err().to_string();
    assert!(why.contains("took the place of"), "{why}");
    let why = offer("Write it longer", &[], &[first]).unwrap_err();
    assert!(why.contains(&format!("{last} took its place")), "{why}");
    l.decide_offer(last, true).unwrap();
    let why = offer("Write it longer", &[], &[last]).unwrap_err();
    assert!(why.contains("they have started it"), "{why}");
    let why = offer("Write it shorter", &[], &[]).unwrap_err();
    assert!(why.contains("under way already"), "{why}");

    let conn = rusqlite::Connection::open(&path).unwrap();
    for sql in [
        "DELETE FROM replaced_offers",
        "UPDATE replaced_offers SET by = 99",
        "UPDATE tasks SET status = 'active' WHERE id = 2",
        "INSERT INTO talk (conversation, kind, offer) VALUES (1, 'started', 2)",
        "INSERT INTO talk (conversation, kind, offer) VALUES (1, 'not_yet', 2)",
        // no newer offer is being made
        "INSERT INTO replaced_offers (task_id, by) VALUES (4, 7)",
    ] {
        assert!(conn.execute_batch(sql).is_err(), "{sql}");
    }
}
