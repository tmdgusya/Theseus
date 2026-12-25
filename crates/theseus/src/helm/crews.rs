//! The crews from the bridge: `/stop task/N` and `/stop all`, `/resume`, `/again`, and the two
//! that only read, `/budget` and `/crew`. What each does is `theseus-crew`'s and the CLI's; here
//! it is put in words for the box.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::thread;

use theseus_crew::{Crew, NoSeat, Sender, talk};
use theseus_host::bridge;
use theseus_host::canon::Canon;
use theseus_host::ledger::{Autonomy, ExecutionId, Hold, Ledger, Mode, TaskId, TaskStatus, held};
use theseus_tui::Reply;

use super::{Aboard, Context, Flight, Helm, Voyage, block_on, text};
use crate::resume::Left;
use crate::words::{self, named};
use crate::{budget, lock, print};

/// What a line asks of the crews.
#[derive(Debug, PartialEq)]
pub(super) enum Ask<'a> {
    Stop(TaskId),
    StopAll,
    /// `None`: everything that was cut off.
    Resume(Option<TaskId>),
    Again(TaskId),
    Budget,
    /// What a day may cost, in dollars; `None`: as much as it takes.
    Day(Option<f64>),
    /// `None`: every role.
    Crew(Option<&'a str>),
}

impl<'a> Ask<'a> {
    pub(super) fn parse(words: &[&'a str]) -> Option<Ask<'a>> {
        let task = |s: &str| {
            let n = s.strip_prefix("task/").unwrap_or(s);
            n.parse().ok().map(TaskId)
        };
        Some(match words {
            ["stop", "all"] => Ask::StopAll,
            ["stop", t] => Ask::Stop(task(t)?),
            ["resume"] => Ask::Resume(None),
            ["resume", t] => Ask::Resume(Some(task(t)?)),
            ["again", t] => Ask::Again(task(t)?),
            ["budget"] => Ask::Budget,
            ["budget", "day", "none"] => Ask::Day(None),
            ["budget", "day", dollars] => Ask::Day(Some(bridge::dollars(dollars).ok()?)),
            ["crew"] => Ask::Crew(None),
            ["crew", role] => Ask::Crew(Some(role)),
            _ => return None,
        })
    }

    /// It makes sense where nothing was started, and writes nothing.
    pub(super) fn only_reads(&self) -> bool {
        matches!(self, Ask::Budget | Ask::Crew(_))
    }
}

/// `“A”, “B” and “C”`; past four, how many more there are.
fn names(ledger: &Ledger, tasks: &[TaskId]) -> String {
    let mut all: Vec<String> = tasks.iter().take(4).map(|t| named(ledger, *t)).collect();
    if tasks.len() > all.len() {
        all.push(format!("{} more", tasks.len() - all.len()));
    }
    listed(&all)
}

fn listed(all: &[String]) -> String {
    match all {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// `task` waits, and nobody has decided to send it.
fn undecided(ledger: &Ledger, task: TaskId) -> Result<bool, String> {
    Ok(
        ledger.task(task).map_err(text)?.status == TaskStatus::Proposed
            && ledger.dispatches(task).map_err(text)?.is_empty(),
    )
}

/// Work that waits for a seat, while it does.
struct Queued<'a>(&'a Context, TaskId);

impl Drop for Queued<'_> {
    fn drop(&mut self) {
        lock(&self.0.queued).remove(&self.1);
    }
}

impl Voyage {
    /// The Task it is a crew for.
    pub(super) fn task(&self) -> Option<TaskId> {
        match self {
            Voyage::Offer(task) | Voyage::Sail(task) => Some(*task),
            Voyage::Rerun(_) | Voyage::Dispatch(_) | Voyage::FirstGoal => None,
        }
    }
}

impl Helm {
    pub(super) fn crews(&mut self, ask: Ask<'_>) -> Reply {
        match ask {
            Ask::Stop(task) => self.stop(task),
            Ask::StopAll => self.stop_all(),
            Ask::Resume(only) => self.resume(only),
            Ask::Again(task) => self.again(task, false),
            Ask::Budget => self.budget(),
            Ask::Day(cost) => budget::pick_day(&self.ctx.ledger()?, cost),
            Ask::Crew(role) => self.crew(role),
        }
    }

    fn stop(&self, task: TaskId) -> Reply {
        let ctx = &self.ctx;
        let done = block_on(theseus_crew::stop(
            &ctx.setup,
            &ctx.world,
            ctx.orders.autonomy.level(),
            task,
        ))?
        .map_err(text)?;
        let ledger = ctx.ledger()?;
        let what = named(&ledger, task);
        let mut said = match done.returning.is_empty() {
            true => format!("{what} is stopped."),
            false => format!("Stopping {what}. What it did so far stays."),
        };
        let parts: Vec<TaskId> = done
            .returning
            .iter()
            .chain(&done.ended)
            .chain(&done.declined)
            .copied()
            .filter(|t| *t != task)
            .collect();
        if !parts.is_empty() {
            said.push_str(&format!(" With it: {}.", names(&ledger, &parts)));
        }
        Ok(said)
    }

    /// Nothing goes on until the sovereign says so (`spec/Dispatch.tla` `StopAll`): what is under
    /// way is stopped, wherever, and what would have been sent next waits to be started anew.
    fn stop_all(&self) -> Reply {
        let ctx = &self.ctx;
        // Looked at first, for with this it all loses what it would have been sent for.
        let next = ctx.would_go();
        // Yolo would start what I offer next.
        let standing = &ctx.orders.autonomy;
        let mut also = "";
        if standing.mode() == Mode::Yolo {
            standing.set(&ctx.setup.db, Mode::Pilot, "/stop all")?;
            also = " This is pilot mode now, so that nothing I offer starts by itself.";
        }
        if let Flight::Out(errand) = &*lock(&ctx.flight) {
            errand.forget();
        }
        ctx.setup.fleet.halt();
        lock(&ctx.held).clear();
        lock(&ctx.queued).clear();
        if !ctx.setup.db.exists() {
            return Ok(format!("No work is under way.{also}"));
        }
        let level = standing.level();
        let stopped = block_on(theseus_crew::stop_all(&ctx.setup, &ctx.world, level))?;
        let stopped = stopped.map_err(text)?;
        let ledger = ctx.ledger()?;
        let mut waits = Vec::new();
        for task in next? {
            if undecided(&ledger, task)? {
                waits.push(task);
            }
        }
        let mut said = match stopped.is_empty() {
            true => "No work is under way.".to_owned(),
            false => format!(
                "Stopping {}. What was done so far stays.",
                names(&ledger, &stopped)
            ),
        };
        match waits.len() {
            0 => {}
            1 => said.push_str(&format!(
                " {} had not started: it waits until you start it.",
                names(&ledger, &waits)
            )),
            _ => said.push_str(&format!(
                " {} had not started: they wait until you start them.",
                names(&ledger, &waits)
            )),
        }
        Ok(said + also)
    }

    /// Goes on with what was cut off, a few at a time, as a dispatch would.
    fn resume(&self, only: Option<TaskId>) -> Reply {
        let ctx = &self.ctx;
        let ledger = ctx.ledger()?;
        let left = Left::read(&ctx.setup, &ledger)?;
        // Offers no crew took up, or due a retry, need their plan made anew.
        let ashore: Vec<TaskId> = talk::left_ashore(&ctx.setup)
            .map_err(text)?
            .into_iter()
            .filter(|t| !self.seen_to(*t))
            .collect();
        if let Some(task) = only {
            let what = named(&ledger, task);
            if lock(&ctx.queued).contains(&task) {
                return Err(format!("{what} goes on when another crew is back"));
            }
            if ashore.contains(&task) {
                self.send(vec![Voyage::Offer(task)]);
                return Ok(format!("Going on with {what}."));
            }
            if left.waiting.contains(&task) {
                return Err(format!("{what} waits for your answer, not for /resume"));
            }
            if let Some((_, why)) = left.stuck.iter().find(|(t, _)| *t == task) {
                return Err(words::stuck(&what, why));
            }
            if !left.tasks.contains(&task) {
                return Err(match held(&ctx.setup.db, &task) {
                    Some(who) => format!("{what} is under way already, in {who}"),
                    None => match ledger.task(task) {
                        Err(_) => format!("there is no {task}"),
                        Ok(t) if t.status == TaskStatus::Proposed => {
                            format!("{what} has not started yet; /start {task} starts it")
                        }
                        Ok(t) if t.status == TaskStatus::Replaced => {
                            format!("{what} never started: a newer card took its place")
                        }
                        Ok(t) if t.status == TaskStatus::Active => {
                            format!("{what} was not cut off; it waits for other work")
                        }
                        Ok(t) => format!("{what} has ended: {}", t.status),
                    },
                });
            }
            self.send(vec![Voyage::Sail(task)]);
            return Ok(format!("Going on with {what}."));
        }
        let mut on = ashore.clone();
        on.extend((left.tasks.iter()).filter(|t| !ashore.contains(t) && !self.seen_to(**t)));
        let mut jobs: Vec<Voyage> = ashore.iter().map(|t| Voyage::Offer(*t)).collect();
        jobs.extend(on[ashore.len()..].iter().map(|t| Voyage::Sail(*t)));
        // A question asked before work is sent out is the dispatcher's to end.
        for id in &left.scripts {
            if ledger.dispatch_by_gate(*id).map_err(text)?.is_none() {
                jobs.push(Voyage::Rerun(*id));
            }
        }
        let scripts = jobs.len() - on.len();
        self.send(jobs);
        let mut said = Vec::new();
        if !on.is_empty() || scripts > 0 {
            let mut what = Vec::new();
            if !on.is_empty() {
                what.push(names(&ledger, &on));
            }
            match scripts {
                0 => {}
                1 => what.push("a script".into()),
                n => what.push(format!("{n} scripts")),
            }
            said.push(format!("Going on with {}.", listed(&what)));
        }
        if !left.talks.is_empty() && !lock(&ctx.voice).answering {
            talk::ready(&ctx.setup, &ctx.world, ctx.orders.model.as_deref())
                .map_err(|e| format!("I cannot answer yet: {e}"))?;
            self.answer_waiting();
            said.push("Answering what waited.".into());
        }
        for (task, why) in &left.stuck {
            said.push(format!("{}.", words::stuck(&named(&ledger, *task), why)));
        }
        if !left.waiting.is_empty() {
            let verb = if left.waiting.len() == 1 {
                "waits"
            } else {
                "wait"
            };
            said.push(format!(
                "{} {verb} for your answer.",
                names(&ledger, &left.waiting)
            ));
        }
        if said.is_empty() {
            said.push("Nothing was cut off, so there is nothing to go on with.".into());
        }
        Ok(said.join(" "))
    }

    /// `task` waits for a seat here, or somebody is at it.
    fn seen_to(&self, task: TaskId) -> bool {
        lock(&self.ctx.queued).contains(&task) || held(&self.ctx.setup.db, &task).is_some()
    }

    /// Sends `jobs` out, at most as many at once as a dispatch may, until everything is stopped.
    fn send(&self, jobs: Vec<Voyage>) {
        let crews = jobs.len().min(self.ctx.seats());
        let halts = self.ctx.setup.fleet.halts();
        lock(&self.ctx.queued).extend(jobs.iter().filter_map(Voyage::task));
        let queue = Arc::new(Mutex::new(VecDeque::from(jobs)));
        for _ in 0..crews {
            let (ctx, queue) = (self.ctx.clone(), queue.clone());
            let aboard = Aboard::new(&self.ctx.aboard);
            thread::spawn(move || {
                let _aboard = aboard;
                loop {
                    let next = lock(&queue).pop_front();
                    let Some(voyage) = next else {
                        return ctx.crew_is_back();
                    };
                    let waits = voyage.task().map(|task| Queued(&ctx, task));
                    let fleet = &ctx.setup.fleet;
                    let mut seat = None;
                    if let Some(task) = voyage.task() {
                        let found = loop {
                            match fleet.seat(task, ctx.seats()) {
                                Err(NoSeat::Full) => {}
                                found => break found.ok(),
                            }
                            if let Err(e) = block_on(fleet.free(ctx.seats())) {
                                return ctx.tell(Err(e));
                            }
                        };
                        if found.is_none() {
                            // somebody else here has gone on with it meanwhile
                            continue;
                        }
                        seat = found;
                    }
                    if fleet.halts() != halts {
                        return;
                    }
                    // somebody saw to it, or stopped it, while it waited here
                    if !ctx.due(&voyage) {
                        continue;
                    }
                    drop(waits);
                    ctx.tell(voyage.sail(&ctx));
                    drop(seat);
                }
            });
        }
    }

    /// `plans`: the card said that the new try starts what it plans.
    pub(super) fn again(&self, task: TaskId, plans: bool) -> Reply {
        let ctx = &self.ctx;
        let model = ctx.orders.model.as_deref();
        let new = talk::try_again(&ctx.setup, &ctx.world, task, model, plans).map_err(text)?;
        self.ctx.go(Voyage::Offer(new));
        Ok(match plans {
            true => String::new(),
            false => ctx.parts_will_wait(new),
        })
    }

    fn budget(&self) -> Reply {
        let limits = self.limits.as_ref().map_err(Clone::clone)?;
        let ledger = Ledger::open_existing(&self.ctx.setup.db).map_err(text)?;
        budget::today(ledger.as_ref(), limits)
    }

    fn crew(&self, role: Option<&str>) -> Reply {
        let world = &self.ctx.world;
        let crew = if world.is_dir() {
            let canon = Canon::open(world).map_err(|e| format!("{}: {e}", world.display()))?;
            Crew::load(Some(canon.bundle()))
        } else {
            Crew::builtin()
        };
        let said = match role {
            Some(role) => print::crew_member(crew.role(role).map_err(text)?),
            None => print::crew_brief(&crew),
        };
        Ok(said.trim_end().to_owned())
    }

    /// Goes on with the work a process left in the middle that `mine` holds for, in every mode, and
    /// says which; what was stopped there is seen to its end and does not go on. Work that somebody
    /// is at, here or in another window, stays with them. `then`: when it was cut off.
    pub(super) fn go_on(&self, mine: impl Fn(TaskId) -> bool, then: &str) -> Result<(), String> {
        let ctx = &self.ctx;
        block_on(theseus_crew::clear_up(&ctx.setup))?.map_err(text)?;
        let ledger = ctx.ledger()?;
        let free = |t: &TaskId| mine(*t) && !self.seen_to(*t);
        let ashore = talk::left_ashore(&ctx.setup).map_err(text)?;
        let ashore: Vec<TaskId> = ashore.into_iter().filter(free).collect();
        let left = Left::read(&ctx.setup, &ledger)?;
        for (task, why) in left.stuck.iter().filter(|(t, _)| mine(*t)) {
            if ctx.stuck(*task, why) {
                ctx.tell(Err(words::stuck(&named(&ledger, *task), why)));
            }
        }
        let on: Vec<TaskId> = left.tasks.into_iter().filter(|t| free(t)).collect();
        if !on.is_empty() {
            let (was, goes) = match on.len() {
                1 => ("was", "It goes on from where it stopped."),
                _ => ("were", "They go on from where they stopped."),
            };
            ctx.tell(Ok(format!(
                "{} {was} cut off {then}. {goes}",
                names(&ledger, &on)
            )));
        }
        // A dispatch the sovereign asked for goes on as one: with what it sent out, and with what
        // waited for that. A crew that was out for a pick, an answer or an order goes on alone.
        let mut dispatch = false;
        let mut jobs: Vec<Voyage> = ashore.iter().map(|t| Voyage::Offer(*t)).collect();
        for task in on {
            lock(&ctx.refused).remove(&task);
            match ledger.dispatches(task).map_err(text)?.pop() {
                Some(d) if ledger.word_holds(&d).map_err(text)? => dispatch = true,
                _ => jobs.push(Voyage::Sail(task)),
            }
        }
        // it was about to ask whether something may start
        for id in &left.scripts {
            if let Some(d) = ledger.dispatch_by_gate(*id).map_err(text)?
                && mine(d.task)
            {
                dispatch |= ledger.word_holds(&d).map_err(text)?;
            }
        }
        if dispatch {
            ctx.go(Voyage::Dispatch(Sender::Word));
        }
        self.send(jobs);
        ctx.send_picked();
        let model = ctx.orders.model.as_deref();
        if !left.talks.is_empty() && talk::ready(&ctx.setup, &ctx.world, model).is_ok() {
            self.answer_waiting();
        }
        Ok(())
    }

    /// A model was connected: what waited for one goes on.
    pub(super) fn connected(&self) {
        if !self.ctx.setup.db.exists() {
            return;
        }
        let waits: Vec<TaskId> = lock(&self.ctx.refused).keys().copied().collect();
        if let Err(e) = self.go_on(|task| waits.contains(&task), "when Theseus last closed") {
            self.ctx.tell(Err(e));
        }
    }

    /// Says what is at work, to a `/stop` that names nothing while Theseus gives no answer.
    pub(super) fn nothing_to_hush(&self) -> Result<String, String> {
        let ledger = self.ctx.ledger()?;
        let mut said = "I am not answering anything now.".to_owned();
        for t in ledger.tasks(TaskStatus::Active).map_err(text)? {
            if held(&self.ctx.setup.db, &t.id).is_some()
                && !ledger.is_conversation(t.id).map_err(text)?
            {
                said.push_str(&format!(
                    " /stop {} stops {}.",
                    t.id,
                    words::quoted(&t.title)
                ));
            }
        }
        Ok(said)
    }
}

impl Context {
    /// Work that nobody has decided yet and that goes out by itself when its turn comes: a pick
    /// covers it, or a dispatcher is out, or about to go, for whatever is ready.
    fn would_go(&self) -> Result<Vec<TaskId>, String> {
        if !self.setup.db.exists() {
            return Ok(Vec::new());
        }
        let ledger = self.ledger()?;
        let any = |sender: Sender| sender != Sender::Picks;
        let ready = self.orders.autonomy.mode() == Mode::Yolo
            || matches!(&*lock(&self.flight), Flight::Out(errand) if any(errand.sender()))
            || (lock(&self.held).iter()).any(|v| matches!(v, Voyage::Dispatch(s) if any(*s)));
        let mut out = Vec::new();
        for t in ledger.tasks(TaskStatus::Proposed).map_err(text)? {
            // the level at which a promise holds, for it may be set again
            let picked = ledger.pick_for(t.id, Autonomy::L1).map_err(text)?.is_some();
            let offer = match t.parent {
                Some(parent) => ledger.is_conversation(parent).map_err(text)?,
                None => false,
            };
            if (picked || (ready && !offer)) && undecided(&ledger, t.id)? {
                out.push(t.id);
            }
        }
        Ok(out)
    }

    /// Why what `ask` asks for makes no sense now, for a card that offers it.
    pub(super) fn crews_moot(&self, ask: &Ask<'_>) -> Option<String> {
        let ledger = self.ledger().ok()?;
        let status = |t: &TaskId| ledger.task(*t).ok().map(|t| t.status);
        let why = match ask {
            Ask::Stop(t) if ledger.is_stopped(*t).ok()? => "it is stopped already",
            Ask::Stop(t) => match status(t)? {
                TaskStatus::Active => return None,
                TaskStatus::Proposed => "it has not started",
                TaskStatus::Replaced => "a newer card took its place",
                _ => "it is over already",
            },
            Ask::Day(cost) if ledger.budgets().ok()?.daily.cost == *cost => "it is so already",
            Ask::StopAll
                if self.orders.autonomy.mode() != Mode::Yolo
                    && theseus_crew::everything(&ledger).ok()?.is_empty()
                    && self.would_go().ok()?.is_empty() =>
            {
                "no work is under way"
            }
            Ask::Resume(None) => {
                let left = Left::read(&self.setup, &ledger).ok()?;
                let ashore = ledger.started_idle().ok()?;
                let some = |t: &TaskId| held(&self.setup.db, t).is_none();
                let nothing = left.tasks.is_empty()
                    && left.talks.is_empty()
                    && left.scripts.is_empty()
                    && !ashore.iter().any(some);
                return nothing.then(|| "nothing was cut off".into());
            }
            Ask::Again(t) if ledger.tried(*t).ok()? => "it was tried again already",
            Ask::Again(t) => match status(t)? {
                TaskStatus::Active => "it is under way",
                TaskStatus::Proposed => "it has not started",
                TaskStatus::Replaced => "a newer card took its place",
                TaskStatus::Done => "it is done",
                _ => return None,
            },
            _ => return None,
        };
        Some(why.into())
    }

    /// Nothing can go on with `task`, and why: kept for its card. `false`: that is known already.
    pub(super) fn stuck(&self, task: TaskId, why: &str) -> bool {
        let why = format!("it was cut off and cannot go on yet: {why}");
        lock(&self.refused).insert(task, why.clone()) != Some(why)
    }

    /// `voyage` is still to be made.
    fn due(&self, voyage: &Voyage) -> bool {
        match voyage {
            Voyage::Offer(task) => self.unmanned(*task),
            Voyage::Sail(task) => self.ledger().is_ok_and(|l| {
                l.task(*task).is_ok_and(|t| t.status == TaskStatus::Active)
                    && !l.is_stopped(*task).unwrap_or(false)
            }),
            _ => true,
        }
    }

    /// Takes an execution of no run, so that no other process runs it meanwhile.
    pub(super) fn hold(&self, id: ExecutionId) -> Result<Hold, String> {
        Hold::execution(&self.setup.db, id)
    }
}
