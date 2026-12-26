//! The swarm dispatcher (`spec/Dispatch.tla`). It takes up proposed Tasks once their dependencies
//! have finished, decides each under the autonomy level (and writes the decision down), and sails
//! the dispatched ones as independent crew runs, at most `max` at once: each on its own thread,
//! with its own loop, transcript and ledger connection. Task statuses roll up on this thread alone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use theseus_host::canon::{Bundle, Canon, ConceptId};
use theseus_host::ledger::{
    Autonomy, Dispatch, DispatchDecision, ExecutionId, Hold, Ledger, NewDispatch, Origin, PartPick,
    PetitionId, Run, RunStatus, Status, Task, TaskId, TaskStatus, VERDICTS, Verdict, held,
};
use theseus_host::{Completion, Engine, Grant, Launch, RunOutcome};
use theseus_lang::{Lang, Phrase};
use theseus_loop::Exit;
use tokio::task::JoinSet;

use crate::errand::{Errand, Sender};
use crate::fleet::{NoSeat, Seat};
use crate::model::canonical_spec;
use crate::role::{Crew, DEFAULT_ROLE, Rule};
use crate::sail::{
    Link, Plan, connected, end_execution, links, open_world, retry_due, role_chain, sail_aboard,
    unreachable, usable,
};
use crate::stop::clear_up;
use crate::{Berth, CrewEvent, Failure, Setup, Signal, fail, settle};

pub struct DispatchOptions {
    /// Crews at sea at once.
    pub max: usize,
    /// The level in force, asked anew for every decision (Dispatch.tla `SetLevel`): the
    /// sovereign may change it while crews are at sea.
    pub autonomy: Level,
    /// Who sends this dispatcher, which more may be asked of while it is out. Once the standing
    /// order that sent it is over, only what the sovereign picked is still decided; what sailed
    /// under it comes home.
    pub errand: Errand,
    /// The World the Tasks serve and whose `crew/` overrides the roles.
    pub world: PathBuf,
}

/// Says which autonomy level is in force now.
pub type Level = Arc<dyn Fn() -> Autonomy + Send + Sync>;

/// A level that stays as it was given.
pub fn fixed(level: Autonomy) -> Level {
    Arc::new(move || level)
}

/// What one `dispatch` did.
#[derive(Debug, Default)]
pub struct Tally {
    pub decided: Vec<(TaskId, DispatchDecision)>,
    /// Each crew that came back, with how its last run ended or why it waits.
    pub sailed: Vec<(TaskId, Exit)>,
    /// Crews that could not go on (the ledger or the World failed them), and gates that failed
    /// once their Task was dispatched.
    pub failures: Vec<(TaskId, Failure)>,
    /// Tasks whose crew the harbor kept in port, and why. They are left as they were, for the next
    /// dispatch.
    pub ashore: Vec<(TaskId, Phrase)>,
    /// Tasks cut off in the middle that no model could go on with now, and why. They stay as they
    /// are too.
    pub stuck: Vec<(TaskId, Phrase)>,
}

/// Dispatches until nothing is at sea and nothing more can be decided: every Task left is done
/// with, waiting on the sovereign, or waiting on a Task that is.
///
/// A Task is decided only once a crew can take it at once, so nobody is queued behind the crews at
/// sea: a changed level, a standing order that ends and a process that dies all find the others
/// undecided. Work that a process which died was cut off from goes on, and what the sovereign
/// stopped there is seen to its end. Asked for more while crews are out, it looks again at once.
pub async fn dispatch(setup: &Setup, options: &DispatchOptions) -> Result<Tally, Failure> {
    let halts = setup.fleet.halts();
    // everything was stopped before it set out
    if !options.errand.waits() {
        return Ok(Tally::default());
    }
    let tally = until_done(setup, options, halts).await;
    if tally.is_err() {
        // it would fail again: whoever asked hears why
        options.errand.forget();
    }
    tally
}

async fn until_done(
    setup: &Setup,
    options: &DispatchOptions,
    halts: u64,
) -> Result<Tally, Failure> {
    let world = std::fs::canonicalize(&options.world)
        .map_err(|e| Failure::new(Phrase::at(options.world.display(), e)))?;
    let mut d = Dispatcher::open(
        setup,
        &world,
        options.autonomy.clone(),
        options.errand.clone(),
    )?;
    d.max = options.max.max(1);
    clear_up(setup).await?;
    let at_sea = Arc::new(AtomicUsize::new(0));
    let mut crews: JoinSet<(TaskId, Result<Exit, Failure>)> = JoinSet::new();
    let mut sailing: BTreeMap<TaskId, Seat> = BTreeMap::new();
    // Crews that came back waiting on the sovereign, or failed: not sent again unless asked.
    let mut back: BTreeSet<TaskId> = BTreeSet::new();
    loop {
        d.waits = false;
        let asked = options.errand.asked();
        if options.errand.waits() {
            back.clear();
            d.left_be.clear();
        }
        // Once the sovereign stopped everything, the crews at sea come back and nobody follows.
        while setup.fleet.halts() == halts
            && let Some(sent) = d.next(&sailing, &back)?
        {
            let Sent {
                task,
                role,
                plan,
                place: Place { seat, port },
            } = sent;
            // another process, or a crew sent out on its own, is at it
            let Some(aboard) = setup.fleet.board_now(&setup.db, task, &setup.cancel)? else {
                back.insert(task);
                continue;
            };
            // stopped a moment ago: no crew sets out (`Dispatch.tla` `StoppedStaysAshore`)
            if d.ledger.is_stopped(task).map_err(fail)? {
                let exit = sail_aboard(setup, &aboard, plan.as_ref()).await?;
                d.tally.sailed.push((task, exit));
                drop(aboard);
                settle(setup, &d.ledger, task)?;
                continue;
            }
            sailing.insert(task, seat);
            let setup = setup.clone();
            let at_sea = at_sea.clone();
            crews.spawn(async move {
                let crew = tokio::task::spawn_blocking(move || {
                    let crews = at_sea.fetch_add(1, Ordering::SeqCst) + 1;
                    setup.emit(CrewEvent::CrewStart {
                        task,
                        role: role.clone(),
                        crews,
                    });
                    let result = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(fail)
                        .and_then(|rt| rt.block_on(sail_aboard(&setup, &aboard, plan.as_ref())));
                    let crews = at_sea.fetch_sub(1, Ordering::SeqCst) - 1;
                    if let Ok(exit) = &result {
                        setup.emit(CrewEvent::CrewEnd {
                            task,
                            role,
                            exit: exit.clone(),
                            crews,
                        });
                    }
                    drop(aboard);
                    drop(port);
                    result
                })
                .await;
                let result = crew
                    .unwrap_or_else(|e| Err(Failure::new(format!("the crew thread died: {e}"))));
                (task, result)
            });
        }
        if setup.fleet.halts() == halts {
            options.errand.saw(asked);
        }
        if crews.is_empty() && !d.waits {
            break;
        }
        let joined = tokio::select! {
            biased;
            Some(joined) = crews.join_next() => joined,
            // a crew somebody else sent out is back
            () = setup.fleet.free(d.max), if d.waits => continue,
            () = options.errand.more() => continue,
        };
        let (task, result) =
            joined.map_err(|e| Failure::new(format!("a crew could not be joined: {e}")))?;
        let seat = sailing.remove(&task);
        match result {
            Ok(exit) => {
                if matches!(exit, Exit::Suspended { .. }) {
                    back.insert(task);
                }
                d.tally.sailed.push((task, exit));
            }
            Err(e) => {
                back.insert(task);
                d.tally.failures.push((task, e));
            }
        }
        settle(setup, &d.ledger, task)?;
        drop(seat);
    }
    Ok(d.tally)
}

/// What a crew needs before its Task is decided: one of the seats, and leave to sail.
struct Place {
    seat: Seat,
    port: Berth,
}

/// A Task to send a crew to now, and its place. `plan`: of its first attempt.
struct Sent {
    task: TaskId,
    role: String,
    plan: Option<Plan>,
    place: Place,
}

struct Dispatcher<'a> {
    setup: &'a Setup,
    level: Level,
    /// The level the decision being made is made under.
    autonomy: Autonomy,
    errand: Errand,
    /// How often everything had been stopped when this dispatcher set out: a word from before the
    /// last time sends nobody.
    stops: i64,
    crew: Crew,
    canon: Rc<Canon>,
    world: PathBuf,
    ledger: Ledger,
    tally: Tally,
    /// Tasks no crew could take up, for a reason that asking again may have ended.
    left_be: BTreeSet<TaskId>,
    /// Crews at sea at once.
    max: usize,
    /// The place of the crew for the Task being decided.
    place: Option<Place>,
    /// A Task could go now and there was no seat for it.
    waits: bool,
}

/// Done, or past the point where it could become done.
pub(crate) fn finished(status: TaskStatus) -> bool {
    !matches!(status, TaskStatus::Proposed | TaskStatus::Active)
}

/// `task` was offered in a conversation (Conversation.tla `Propose`).
fn offered(ledger: &Ledger, task: &Task) -> Result<bool, Failure> {
    match task.parent {
        Some(parent) => ledger.is_conversation(parent).map_err(fail),
        None => Ok(false),
    }
}

/// The plan for `task`, which was offered in a conversation: the role it names, or
/// [`DEFAULT_ROLE`], on the models that role may use and that can be called now, or on `model`
/// alone.
pub(crate) fn plan_for(
    setup: &Setup,
    world: &Path,
    task: &Task,
    model: Option<&str>,
) -> Result<Plan, Failure> {
    let d = Dispatcher::open(
        setup,
        world,
        fixed(Autonomy::L1),
        Errand::new(Sender::Picks),
    )?;
    let role = task.role.clone().unwrap_or_else(|| DEFAULT_ROLE.into());
    if let Some(spec) = model {
        let spec = canonical_spec(spec, Path::new(".")).map_err(Failure::new)?;
        return Ok(Plan {
            role,
            chain: usable(setup, &[spec])?,
            world: world.to_path_buf(),
        });
    }
    // Asked first, because it says what helps where the sovereign is.
    usable(setup, &role_chain(d.crew.role(&role)?, world)?)?;
    let (mut plan, _) = d.plan(task, &role).map_err(Failure::new)?;
    plan.chain = usable(setup, &plan.chain)?;
    Ok(plan)
}

/// The plan of `task`, which was dispatched and whose process died before its crew began; `None`
/// for any other. The World is the one the work it is part of was done in.
pub(crate) fn dispatched_plan(setup: &Setup, task: TaskId) -> Result<Option<Plan>, Failure> {
    let ledger = Ledger::open(&setup.db).map_err(fail)?;
    if !not_begun(&ledger, task)? {
        return Ok(None);
    }
    let t = ledger.task(task).map_err(fail)?;
    let Some(world) = world_above(&ledger, &t)? else {
        return Ok(None);
    };
    let mut d = Dispatcher::open(
        setup,
        Path::new(&world),
        fixed(Autonomy::L1),
        Errand::new(Sender::Picks),
    )?;
    let Some(decided) = d.last_decision(task)? else {
        return Ok(None);
    };
    d.begun_late(&t, &decided)?.map(Some).map_err(Failure::new)
}

/// The World that the work `task` is part of was done in.
fn world_above(ledger: &Ledger, task: &Task) -> Result<Option<String>, Failure> {
    let mut above = task.parent;
    while let Some(id) = above {
        let last = ledger.runs_of(id).map_err(fail)?.pop();
        if let Some(world) = last.and_then(|r| r.world) {
            return Ok(Some(world));
        }
        above = ledger.task(id).map_err(fail)?.parent;
    }
    Ok(None)
}

/// Why no crew could begin `task`, which was dispatched, now: its role has no model that can be
/// called.
pub(crate) fn cannot_begin(
    setup: &Setup,
    ledger: &Ledger,
    task: &Task,
) -> Result<Option<Phrase>, Failure> {
    let decided = ledger.dispatches(task.id).map_err(fail)?.pop();
    let (Some(world), Some(decided)) = (world_above(ledger, task)?, decided) else {
        return Ok(None);
    };
    Ok(connected(setup, Path::new(&world), &decided.role, None)
        .err()
        .map(|e| e.why))
}

/// `task` was dispatched, and no crew has begun it.
pub(crate) fn not_begun(ledger: &Ledger, task: TaskId) -> Result<bool, Failure> {
    let last = ledger.dispatches(task).map_err(fail)?.pop();
    Ok(
        last.is_some_and(|d| d.decision == DispatchDecision::Dispatched)
            && ledger.runs_of(task).map_err(fail)?.is_empty()
            && !ledger.is_stopped(task).map_err(fail)?,
    )
}

/// The Voyage a concept sails in: itself, or the first voyage-horizon Goal on its thread.
fn voyage_of(bundle: &Bundle, serves: &str) -> Option<ConceptId> {
    let voyage = |id: &str| {
        bundle
            .read(id)
            .is_some_and(|c| c.is_type("Goal") && c.horizon.as_deref() == Some("voyage"))
    };
    if voyage(serves) {
        return bundle.read(serves).map(|c| c.id.clone());
    }
    let why = bundle.why(serves)?;
    why.hops
        .into_iter()
        .find(|hop| voyage(hop.to.as_str()))
        .map(|hop| hop.to)
}

/// The Voyage `task` sails in, if it and every other Task sailing in that Voyage are finished.
/// The World is the one its last run sailed in; a Task that never ran closes nothing.
pub(crate) fn closed_voyage(ledger: &Ledger, task: TaskId) -> Result<Option<String>, Failure> {
    let t = ledger.task(task).map_err(fail)?;
    if !finished(t.status) {
        return Ok(None);
    }
    let Some(world) = ledger
        .runs_of(task)
        .map_err(fail)?
        .pop()
        .and_then(|r| r.world)
    else {
        return Ok(None);
    };
    let canon = open_world(Path::new(&world))?;
    let bundle = canon.bundle();
    let Some(voyage) = voyage_of(bundle, &t.serves) else {
        return Ok(None);
    };
    for status in [TaskStatus::Proposed, TaskStatus::Active] {
        for other in ledger.tasks(status).map_err(fail)? {
            if voyage_of(bundle, &other.serves).as_ref() == Some(&voyage)
                && !(status == TaskStatus::Proposed && offered(ledger, &other)?)
            {
                return Ok(None);
            }
        }
    }
    Ok(Some(voyage.to_string()))
}

/// The provider a run used, from its `model` plank (`provider/id`).
fn provider_of(run: &Run) -> Option<&str> {
    run.plank_set
        .0
        .get("model")?
        .split_once('/')
        .map(|(p, _)| p)
}

/// Declines what is left to send of the parts of `task`, which the sovereign stopped
/// (`Dispatch.tla` `DeclinedWithParent`); returns them.
pub(crate) fn decline_parts(
    setup: &Setup,
    world: &Path,
    autonomy: Autonomy,
    task: TaskId,
) -> Result<Vec<TaskId>, Failure> {
    let mut d = Dispatcher::open(setup, world, fixed(autonomy), Errand::new(Sender::Picks))?;
    let mut above = vec![task];
    while let Some(parent) = above.pop() {
        for t in d.ledger.children(parent).map_err(fail)? {
            above.push(t.id);
            if t.status != TaskStatus::Proposed {
                continue;
            }
            match d.last_decision(t.id)? {
                Some(asked) => {
                    if let Some(gate) = asked.gate {
                        d.answered(&t, &asked.role, &asked.rule, gate)?;
                    }
                }
                None => {
                    d.fresh(&t)?;
                }
            }
        }
    }
    Ok(d.tally.decided.iter().map(|(t, _)| *t).collect())
}

impl<'a> Dispatcher<'a> {
    fn open(setup: &'a Setup, world: &Path, level: Level, errand: Errand) -> Result<Self, Failure> {
        let canon = Rc::new(open_world(world)?);
        let ledger = Ledger::open(&setup.db).map_err(fail)?;
        Ok(Dispatcher {
            setup,
            autonomy: level(),
            level,
            errand,
            stops: ledger.last_all_stop().map_err(fail)?,
            crew: Crew::load(Some(canon.bundle())),
            canon,
            world: world.to_path_buf(),
            ledger,
            tally: Tally::default(),
            left_be: BTreeSet::new(),
            max: 1,
            place: None,
            waits: false,
        })
    }

    /// Takes a place for a crew on `task`. `false`: none can sail now, so `task` is not decided.
    fn takes_place(&mut self, task: TaskId) -> bool {
        self.place = None;
        let seat = match self.setup.fleet.seat(task, self.max) {
            Ok(seat) => seat,
            Err(why) => {
                self.waits |= why == NoSeat::Full;
                return false;
            }
        };
        match self.setup.depart() {
            Ok(port) => self.place = Some(Place { seat, port }),
            Err(why) => {
                self.left_be.insert(task);
                self.tally.ashore.retain(|(kept, _)| *kept != task);
                self.tally.ashore.push((task, why.why));
            }
        }
        self.place.is_some()
    }

    /// The Task `t` is part of that the sovereign stopped, if there is one.
    fn stopped_above(&self, t: &Task) -> Result<Option<TaskId>, Failure> {
        let mut at = t.parent;
        while let Some(id) = at {
            if self.ledger.is_stopped(id).map_err(fail)? {
                return Ok(Some(id));
            }
            at = self.ledger.task(id).map_err(fail)?.parent;
        }
        Ok(None)
    }

    /// `t` is part of `above`, which the sovereign stopped: it is not sent.
    fn decline_part(
        &mut self,
        t: &Task,
        role: &str,
        rule: &str,
        above: TaskId,
        gate: Option<ExecutionId>,
    ) -> Result<(), Failure> {
        let reason = Phrase::of(|l| l.sent.stopped_above(&above));
        self.record(t, role, rule, DispatchDecision::Declined, reason, gate)
    }

    /// Ends a gate nobody waits for any more; its question is answered by the stop.
    fn close_gate(&self, gate: ExecutionId) -> Result<(), Failure> {
        let _hold = Hold::execution(&self.setup.db, gate).map_err(Failure::new)?;
        end_execution(&mut self.gate_engine()?, gate)
    }

    /// The next Task to send a crew to. Decides what can be decided on the way, until a pass
    /// decides nothing new: a held Task can hold those that wait for it.
    fn next(
        &mut self,
        sailing: &BTreeMap<TaskId, Seat>,
        back: &BTreeSet<TaskId>,
    ) -> Result<Option<Sent>, Failure> {
        let taken = |d: &Self, t: &Task| {
            sailing.contains_key(&t.id) || back.contains(&t.id) || d.left_be.contains(&t.id)
        };
        loop {
            let decided = self.tally.decided.len();
            for t in self.ledger.tasks(TaskStatus::Active).map_err(fail)? {
                if taken(self, &t) || held(&self.setup.db, &t.id).is_some() || self.lapsed()? {
                    continue;
                }
                if let Some((role, plan)) = self.left(&t)? {
                    return Ok(self.sent(t.id, role, plan));
                }
            }
            for t in self.ledger.tasks(TaskStatus::Proposed).map_err(fail)? {
                // an offer made in a conversation is the sovereign's to start
                if taken(self, &t) || offered(&self.ledger, &t)? {
                    continue;
                }
                self.place = None;
                self.autonomy = (self.level)();
                let sail = match self.last_decision(t.id)? {
                    Some(d) if d.decision == DispatchDecision::Asked => {
                        let gate = d.gate.ok_or_else(|| {
                            Failure::new(format!("{}: an asked decision without a gate", t.id))
                        })?;
                        match self.answered(&t, &d.role, &d.rule, gate) {
                            // everything was stopped while this was being decided
                            Err(_) if self.lapsed()? => None,
                            decided => self.unless_stopped(&t, decided)?,
                        }
                    }
                    Some(_) => None,
                    None if !self.may_decide(&t)? => None,
                    None => match self.fresh(&t) {
                        // the order ended while this was being decided: the ledger took nothing
                        Err(_) if !self.may_decide(&t)? => None,
                        decided => self.unless_stopped(&t, decided)?,
                    },
                };
                if let Some((role, plan)) = sail {
                    return Ok(self.sent(t.id, role, Some(plan)));
                }
            }
            self.place = None;
            if self.tally.decided.len() == decided {
                return Ok(None);
            }
        }
    }

    fn sent(&mut self, task: TaskId, role: String, plan: Option<Plan>) -> Option<Sent> {
        let place = self.place.take()?;
        Some(Sent {
            task,
            role,
            plan,
            place,
        })
    }

    /// A dispatched Task with work left, and a place for its crew: no run yet (the process stopped after
    /// deciding), an open run, or a provider failure with models left in the chain.
    fn left(&mut self, t: &Task) -> Result<Option<(String, Option<Plan>)>, Failure> {
        let Some(d) = self.last_decision(t.id)? else {
            return Ok(None);
        };
        if d.decision != DispatchDecision::Dispatched {
            return Ok(None);
        }
        if self.ledger.is_stopped(t.id).map_err(fail)? {
            return Ok(None);
        }
        let last = self.ledger.runs_of(t.id).map_err(fail)?.pop();
        let begun = match &last {
            None => false,
            Some(r) if r.status == RunStatus::Running || retry_due(&self.ledger, r)? => true,
            Some(_) => return Ok(None),
        };
        let why = match &last {
            None => cannot_begin(self.setup, &self.ledger, t)?,
            Some(r) => unreachable(self.setup, &self.ledger, r)?,
        };
        if let Some(why) = why {
            self.left_be.insert(t.id);
            self.tally.stuck.retain(|(kept, _)| *kept != t.id);
            self.tally.stuck.push((t.id, why));
            return Ok(None);
        }
        if !self.takes_place(t.id) {
            return Ok(None);
        }
        if begun {
            return Ok(Some((d.role, None)));
        }
        match self.begun_late(t, &d)? {
            Ok(plan) => Ok(Some((d.role, Some(plan)))),
            Err(reason) => {
                self.record(t, &d.role, &d.rule, DispatchDecision::Held, reason, None)?;
                Ok(None)
            }
        }
    }

    /// The plan of a Task decided by a process that died before its crew began. It may have died
    /// before the gate proposed the Voyage, too: the gate runs to its end first.
    fn begun_late(&mut self, t: &Task, d: &Dispatch) -> Result<Result<Plan, Phrase>, Failure> {
        if let Some(gate) = d.gate
            && let Some(outcome) = self.gate_outcome(gate)?
        {
            self.after_gate(t.id, gate, &outcome);
        }
        Ok(self.plan(t, &d.role).map(|(plan, _)| plan))
    }

    /// `decided`, unless it failed because what `t` is part of was stopped while it was being
    /// decided: the ledger took nothing then, and `t` is declined.
    fn unless_stopped(
        &mut self,
        t: &Task,
        decided: Result<Option<(String, Plan)>, Failure>,
    ) -> Result<Option<(String, Plan)>, Failure> {
        if decided.is_ok() {
            return decided;
        }
        let Some(above) = self.stopped_above(t)? else {
            return decided;
        };
        let (role, rule, gate) = match self.last_decision(t.id)? {
            Some(d) => (d.role, d.rule, d.gate),
            None => {
                let (role, rule) = self.crew.assign(t);
                (role, rule.as_record(), None)
            }
        };
        self.decline_part(t, &role, &rule, above, gate)?;
        Ok(None)
    }

    /// This dispatcher was sent under a standing order that is over, or by a word from before the
    /// sovereign stopped everything, in whatever process.
    fn lapsed(&self) -> Result<bool, Failure> {
        match self.errand.sender() {
            Sender::Order(order) => Ok(!self.ledger.in_force(order).map_err(fail)?),
            Sender::Word => Ok(self.ledger.last_all_stop().map_err(fail)? != self.stops),
            Sender::Picks => Ok(false),
        }
    }

    /// The sovereign's pick that covers `t` at the level in force (`Dispatch.tla` `Covered`).
    fn picked(&self, t: &Task) -> Result<Option<PartPick>, Failure> {
        self.ledger.pick_for(t.id, self.autonomy).map_err(fail)
    }

    /// `Dispatch.tla` `MayDecide`.
    fn may_decide(&self, t: &Task) -> Result<bool, Failure> {
        let sent = match self.errand.sender() {
            Sender::Word | Sender::Order(_) => !self.lapsed()?,
            Sender::Picks => false,
        };
        Ok(sent || self.picked(t)?.is_some())
    }

    fn last_decision(&self, task: TaskId) -> Result<Option<Dispatch>, Failure> {
        Ok(self.ledger.dispatches(task).map_err(fail)?.pop())
    }

    /// A proposed Task no one has decided yet, decided once every Task it waits for has finished
    /// (`Dispatch.tla` TaskDecided): held if one of them ended undone, sent or asked about if all
    /// are done, left alone until then.
    fn fresh(&mut self, t: &Task) -> Result<Option<(String, Plan)>, Failure> {
        let (role, rule) = self.crew.assign(t);
        let rule = rule.as_record();
        if let Some(above) = self.stopped_above(t)? {
            self.decline_part(t, &role, &rule, above, None)?;
            return Ok(None);
        }
        let mut deps = Vec::new();
        for &dep in &t.after {
            deps.push(self.ledger.task(dep).map_err(fail)?);
        }
        if !deps.iter().all(|d| finished(d.status)) {
            return Ok(None);
        }
        let mut undone = Vec::new();
        for d in deps.iter().filter(|d| d.status != TaskStatus::Done) {
            let stopped = self.ledger.is_stopped(d.id).map_err(fail)?;
            undone.push(Phrase::with(|lang| match stopped {
                true => lang.sent.was_stopped(&d.id, &d.title),
                false => lang.sent.ended_as(&d.id, &d.title, &d.status.said(lang)),
            }));
        }
        if !undone.is_empty() {
            let reason = Phrase::with(|lang| {
                let those: Vec<_> = undone.iter().map(|u| u.is(lang)).collect();
                let and = if lang == Lang::En { ", and for " } else { ", " };
                lang.sent.waits_undone(&those.join(and))
            });
            self.record(t, &role, &rule, DispatchDecision::Held, reason, None)?;
            return Ok(None);
        }
        let (plan, independence) = match self.plan(t, &role) {
            Ok(planned) => planned,
            Err(reason) => {
                self.record(t, &role, &rule, DispatchDecision::Held, reason, None)?;
                return Ok(None);
            }
        };
        let autonomy = self.autonomy;
        // a Voyage that is over lets nothing go out by itself (Goals.tla `SendAlone`)
        let bundle = self.canon.bundle();
        let over = |id: &str| bundle.read(id).is_some_and(|c| c.is_over());
        let voyage = voyage_of(bundle, &t.serves).filter(|v| !over(v.as_str()) && !over(&t.serves));
        let ask =
            |why: Phrase| Phrase::with(|lang| lang.ask.shall_start(&role, &t.title, &why.is(lang)));
        if let Some(pick) = self.picked(t)? {
            if !self.takes_place(t.id) {
                return Ok(None);
            }
            let work = self.ledger.task(pick.work).map_err(fail)?;
            let reason = Phrase::with(|lang| {
                let more = independence.is(lang);
                match pick.named {
                    true => lang.sent.by_name(&work.id, &work.title, &more),
                    false => lang.sent.with_plans(&work.id, &work.title, &more),
                }
            });
            let d = NewDispatch {
                standing: None,
                pick: Some(pick.id),
                ..self.decision(t, &role, &rule, DispatchDecision::Dispatched, reason, None)
            };
            self.ledger.record_dispatch(&d).map_err(fail)?;
            self.tell(d, &t.title, None)?;
            return Ok(Some((role, plan)));
        }
        match (autonomy, voyage) {
            (Autonomy::L1 | Autonomy::L2, Some(voyage)) => {
                if !self.takes_place(t.id) {
                    return Ok(None);
                }
                let reason = Phrase::with(|lang| {
                    let more = independence.is(lang);
                    (lang.sent).in_voyage(&t.serves, &voyage, &autonomy, &more)
                });
                self.record(t, &role, &rule, DispatchDecision::Dispatched, reason, None)?;
                Ok(Some((role, plan)))
            }
            (Autonomy::L0, _) => {
                let question = ask(Phrase::of(|l| l.ask.asked_to_check));
                self.ask(t, &role, &rule, &question)
            }
            (Autonomy::L1, None) => {
                let goal = self.canon.bundle().read(&t.serves);
                let goal = goal.and_then(|c| c.title.as_deref()).unwrap_or(&t.serves);
                let question = ask(Phrase::of(|l| match over(&t.serves) {
                    true => l.ask.goal_is_over(&goal),
                    false => l.ask.goal_not_agreed(&goal),
                }));
                self.ask(t, &role, &rule, &question)
            }
            (Autonomy::L2, None) if !self.takes_place(t.id) => Ok(None),
            (Autonomy::L2, None) => self.propose_voyage(t, role, &rule, plan, &independence),
        }
    }

    /// The models a Task's role may use, and, for an independent role, which runs it must not
    /// share a provider with. `Err`: why it cannot sail.
    fn plan(&self, t: &Task, role: &str) -> Result<(Plan, Phrase), Phrase> {
        let role = self.crew.role(role).map_err(|e| e.why)?;
        let chain = role_chain(role, &self.world).map_err(|e| e.why)?;
        let mut usable = links(&chain, self.setup.catalog.as_deref()).map_err(|e| e.why)?;
        let mut note = Phrase::default();
        if role.independent {
            let reviewed = self.reviewed(t).map_err(|e| e.why)?;
            let taken: BTreeSet<&str> = reviewed.iter().map(|(_, p)| p.as_str()).collect();
            let work = Phrase::of(|l| {
                let each = reviewed.iter().map(|(run, p)| l.sent.run_on(run, p));
                each.collect::<Vec<_>>().join(", ")
            });
            let all = describe(&usable);
            usable.retain(|l| !taken.contains(l.provider.as_str()));
            if usable.is_empty() {
                return Err(Phrase::with(|lang| {
                    lang.sent.not_independent(&role.name, &work.is(lang), &all)
                }));
            }
            if !reviewed.is_empty() {
                let on = describe(&usable);
                note = Phrase::with(|lang| lang.sent.independent(&work.is(lang), &on));
            }
        }
        Ok((
            Plan {
                role: role.name.clone(),
                chain: usable.into_iter().map(|l| l.spec).collect(),
                world: self.world.clone(),
            },
            note,
        ))
    }

    /// The runs whose work a Task reviews: the last run of each Task it waits for, or else its
    /// parent's last run.
    fn reviewed(&self, t: &Task) -> Result<Vec<(String, String)>, Failure> {
        let sources: Vec<TaskId> = if t.after.is_empty() {
            // a conversation is no work to review
            let talks = self.ledger.conversations().map_err(fail)?;
            t.parent
                .into_iter()
                .filter(|p| !talks.contains(p))
                .collect()
        } else {
            t.after.clone()
        };
        let mut out = Vec::new();
        for task in sources {
            if let Some(run) = self.ledger.runs_of(task).map_err(fail)?.pop()
                && let Some(provider) = provider_of(&run)
            {
                out.push((run.id.to_string(), provider.to_owned()));
            }
        }
        Ok(out)
    }

    fn decision(
        &self,
        t: &Task,
        role: &str,
        rule: &str,
        decision: DispatchDecision,
        reason: Phrase,
        gate: Option<ExecutionId>,
    ) -> NewDispatch {
        NewDispatch {
            task: t.id,
            autonomy: self.autonomy,
            role: role.to_owned(),
            rule: rule.to_owned(),
            decision,
            reason,
            gate,
            // an answered gate is the sovereign's own word
            standing: match self.errand.sender() {
                Sender::Order(order) if gate.is_none() => {
                    (decision == DispatchDecision::Dispatched).then_some(order)
                }
                _ => None,
            },
            pick: None,
            word: (self.errand.sender() == Sender::Word).then_some(self.stops),
        }
    }

    /// Writes a decision down and tells it.
    fn record(
        &mut self,
        t: &Task,
        role: &str,
        rule: &str,
        decision: DispatchDecision,
        reason: Phrase,
        gate: Option<ExecutionId>,
    ) -> Result<(), Failure> {
        let d = self.decision(t, role, rule, decision, reason, gate);
        self.ledger.record_dispatch(&d).map_err(fail)?;
        self.tell(d, &t.title, None)
    }

    /// Tells a decision already written down, and settles the Task if it blocked it.
    fn tell(
        &mut self,
        d: NewDispatch,
        title: &str,
        petition: Option<PetitionId>,
    ) -> Result<(), Failure> {
        let blocks = matches!(
            d.decision,
            DispatchDecision::Held | DispatchDecision::Declined
        );
        self.setup.emit(CrewEvent::TaskDecided {
            task: d.task,
            title: title.to_owned(),
            rule: Rule::describe(&d.rule),
            role: d.role,
            autonomy: d.autonomy,
            decision: d.decision,
            reason: d.reason.en().to_owned(),
            gate: d.gate,
            petition,
        });
        self.tally.decided.push((d.task, d.decision));
        if blocks {
            settle(self.setup, &self.ledger, d.task)?;
        }
        Ok(())
    }

    /// Writes a decision down together with the gate that carries it out, in one transaction,
    /// then runs the gate: a script of the dispatcher's own, journaled like any other, that may
    /// only ask the sovereign or propose to the Canon. A dispatcher that dies after the decision
    /// is written leaves the next one this gate to run on, never a second gate.
    fn gated(&self, d: &NewDispatch, code: String) -> Result<(ExecutionId, RunOutcome), Failure> {
        let mut engine = self.gate_engine()?;
        let launch = Launch {
            code,
            origin: Origin::Waking,
            role: "dispatcher".into(),
            model: None,
            run_id: None,
        };
        let gate = self
            .ledger
            .record_gated_dispatch(&engine.new_execution(launch), d)
            .map_err(fail)?;
        // Nobody else runs it on meanwhile, as a resume would.
        let _hold = Hold::execution(&self.setup.db, gate).map_err(Failure::new)?;
        let outcome = engine.run(gate).map_err(fail)?;
        Ok((gate, outcome))
    }

    /// How a gate ended, run on to its end first if it can: it never ran (the dispatcher that
    /// wrote its decision down died first), or its petition has been answered. `None`: it waits
    /// for the sovereign.
    fn gate_outcome(&self, gate: ExecutionId) -> Result<Option<RunOutcome>, Failure> {
        let _hold = Hold::execution(&self.setup.db, gate).map_err(Failure::new)?;
        let execution = self.ledger.execution(gate).map_err(fail)?;
        let outcome: RunOutcome = match execution.status {
            Status::Parked => return Ok(None),
            Status::Running => self.gate_engine()?.run(gate).map_err(fail)?,
            Status::Done | Status::Failed | Status::Diverged => {
                serde_json::from_value(execution.outcome.unwrap_or(Value::Null))
                    .map_err(|e| Failure::new(format!("{gate}: unreadable outcome: {e}")))?
            }
        };
        Ok(match outcome {
            RunOutcome::Parked { .. } => None,
            ended => Some(ended),
        })
    }

    /// A gate that failed after its Task was dispatched (an L2 Voyage proposal) does not hold the
    /// Task, which does not wait for it; the dispatch reports it.
    fn after_gate(&mut self, task: TaskId, gate: ExecutionId, outcome: &RunOutcome) {
        if matches!(
            outcome,
            RunOutcome::Failed { .. } | RunOutcome::Diverged { .. }
        ) {
            let failure = Failure::new(format!("{gate} failed: {outcome:?}"));
            self.tally.failures.push((task, failure));
        }
    }

    fn gate_engine(&self) -> Result<Engine, Failure> {
        let mut engine = Engine::new(Ledger::open(&self.setup.db).map_err(fail)?);
        engine.grant = Grant::only(["petition.ask", "canon.propose"]);
        engine.canon = Some(self.canon.clone());
        engine.planks = self.setup.planks.clone();
        engine.planks.0.insert("role".into(), "dispatcher".into());
        engine
            .planks
            .0
            .insert("theseus".into(), env!("CARGO_PKG_VERSION").into());
        let observer = self.setup.observer.clone();
        engine.subscribe(move |event| observer(Signal::Host { run: None, event }));
        Ok(engine)
    }

    /// Asks the sovereign: the decision and the gate that asks are written down together, then
    /// the gate parks on its petition, which the decision's event names. The sovereign is asked
    /// once, wherever the process dies.
    fn ask(
        &mut self,
        t: &Task,
        role: &str,
        rule: &str,
        question: &Phrase,
    ) -> Result<Option<(String, Plan)>, Failure> {
        let code = format!(
            "// The dispatcher asks before it sends {} to the {role}.\nreturn await petition.ask({{ question: {}, options: {} }});\n",
            t.id,
            json!(question),
            json!(VERDICTS)
        );
        let reason = Phrase::with(|lang| lang.sent.asks(&question.is(lang)));
        let d = self.decision(t, role, rule, DispatchDecision::Asked, reason, None);
        let (gate, outcome) = self.gated(&d, code)?;
        let petition = match outcome {
            RunOutcome::Parked { petition, .. } => Some(petition),
            _ => None,
        };
        let d = NewDispatch {
            gate: Some(gate),
            ..d
        };
        self.tell(d, &t.title, petition)?;
        match petition {
            Some(_) => Ok(None),
            // A gate that did not wait for the sovereign: how it ended stands for the answer.
            None => self.answered(t, role, rule, gate),
        }
    }

    /// The sovereign answered (or the gate ran on since): dispatch on `approve`, decline on
    /// `reject`. `None` while the gate waits.
    fn answered(
        &mut self,
        t: &Task,
        role: &str,
        rule: &str,
        gate: ExecutionId,
    ) -> Result<Option<(String, Plan)>, Failure> {
        if let Some(above) = self.stopped_above(t)? {
            self.close_gate(gate)?;
            self.decline_part(t, role, rule, above, Some(gate))?;
            return Ok(None);
        }
        let Some(outcome) = self.gate_outcome(gate)? else {
            return Ok(None);
        };
        let asked = self.ledger.petition_at(gate, 1).map_err(fail)?;
        let words = (asked
            .as_ref()
            .and_then(|p| Verdict::said(p.answer.as_deref()?)))
        .and_then(|(_, words)| words)
        .map_or_else(Phrase::default, |w| {
            let w = format!("{w:?}");
            Phrase::of(|l| l.sent.and_said(&w))
        });
        let petition = asked.map_or_else(
            || Phrase::of(|l| l.sent.the_petition),
            |p| p.id.to_string().into(),
        );
        let answer = match &outcome {
            RunOutcome::Done {
                completion: Completion::Return(Value::String(a)),
                ..
            } => a.clone(),
            other => {
                let how = format!("{other:?}");
                let reason = Phrase::of(|l| l.sent.no_answer(&gate, &how));
                self.record(t, role, rule, DispatchDecision::Held, reason, Some(gate))?;
                return Ok(None);
            }
        };
        if !matches!(Verdict::said(&answer), Some((Verdict::Approved, _))) {
            let answer = format!("{answer:?}");
            let reason = Phrase::with(|lang| {
                (lang.sent).answered(&answer, &petition.is(lang), &words.is(lang))
            });
            self.record(
                t,
                role,
                rule,
                DispatchDecision::Declined,
                reason,
                Some(gate),
            )?;
            return Ok(None);
        }
        match self.plan(t, role) {
            Ok(_) if !self.takes_place(t.id) => Ok(None),
            Ok((plan, independence)) => {
                let reason = Phrase::with(|lang| {
                    let more = independence.is(lang);
                    (lang.sent).approved(&petition.is(lang), &words.is(lang), &more)
                });
                self.record(
                    t,
                    role,
                    rule,
                    DispatchDecision::Dispatched,
                    reason,
                    Some(gate),
                )?;
                Ok(Some((role.to_owned(), plan)))
            }
            Err(reason) => {
                self.record(t, role, rule, DispatchDecision::Held, reason, Some(gate))?;
                Ok(None)
            }
        }
    }

    /// L2, a Task outside any Voyage: dispatch it, and propose a Voyage for it to the Canon
    /// through a gate written down with the decision. The proposal waits for Inscribe like any
    /// other; the Task does not wait for the proposal.
    fn propose_voyage(
        &mut self,
        t: &Task,
        role: String,
        rule: &str,
        plan: Plan,
        independence: &Phrase,
    ) -> Result<Option<(String, Plan)>, Failure> {
        let id = format!("goals/voyage-task-{}.md", t.id.0);
        let at = ConceptId::new(&id).map_err(|e| Failure::new(format!("{id}: {e:?}")))?;
        let serves = ConceptId::new(&t.serves)
            .map_err(|e| Failure::new(format!("{}: {e:?}", t.serves)))?
            .relative_from(&at);
        let text = format!(
            "---\ntype: Goal\ntitle: {}\nstatus: draft\ntheseus:\n  horizon: voyage\n  relations:\n    - {{rel: serves, to: {}}}\n---\n\nTheseus added this goal for the work of the same name.\n",
            Value::from(t.title.as_str()),
            Value::from(serves)
        );
        let goal = self.canon.bundle().read(&t.serves);
        let goal = goal.and_then(|c| c.title.as_deref()).unwrap_or(&t.serves);
        let rationale = format!(
            "“{}” has started. It is work on “{goal}”, and no nearer goal covers it yet. This would be one.",
            t.title
        );
        let code = format!(
            "// The dispatcher proposes a Voyage for {}.\nreturn await canon.propose({{ op: \"create\", id: {}, text: {} }}, {});\n",
            t.id,
            Value::from(id.as_str()),
            Value::from(text),
            Value::from(rationale)
        );
        let reason =
            Phrase::with(|lang| (lang.sent).no_voyage(&t.serves, &id, &independence.is(lang)));
        let d = self.decision(t, &role, rule, DispatchDecision::Dispatched, reason, None);
        let (gate, outcome) = self.gated(&d, code)?;
        let d = NewDispatch {
            gate: Some(gate),
            ..d
        };
        self.tell(d, &t.title, None)?;
        self.after_gate(t.id, gate, &outcome);
        Ok(Some((role, plan)))
    }
}

fn describe(links: &[Link]) -> String {
    links
        .iter()
        .map(|l| format!("{} ({})", short(&l.spec), l.provider))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A model spec for people: a mock file by its name alone.
fn short(spec: &str) -> &str {
    match spec.strip_prefix("mock:") {
        Some(file) => Path::new(file)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(spec),
        None => spec,
    }
}
