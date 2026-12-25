//! The crews from the bridge: `/stop task/N` and `/stop all`, `/resume`, `/again`, and the two
//! that only read, `/budget` and `/crew`. What each does is `theseus-crew`'s and the CLI's; here
//! it is put in words for the box.

use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::thread;

use theseus_crew::{Crew, NoSeat, talk};
use theseus_host::canon::Canon;
use theseus_host::ledger::{ExecutionId, Hold, Ledger, Mode, TaskId, TaskStatus, held};
use theseus_tui::Reply;

use super::{Aboard, Context, Flight, Helm, Voyage, block_on, text};
use crate::resume::Left;
use crate::words::named;
use crate::{budget, lock, print};

/// What a line asks of the crews.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Ask<'a> {
    Stop(TaskId),
    StopAll,
    /// `None`: everything that was cut off.
    Resume(Option<TaskId>),
    Again(TaskId),
    Budget,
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
pub(super) fn names(ledger: &Ledger, tasks: &[TaskId]) -> String {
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

impl Helm {
    pub(super) fn crews(&mut self, ask: Ask<'_>) -> Reply {
        match ask {
            Ask::Stop(task) => self.stop(task),
            Ask::StopAll => self.stop_all(),
            Ask::Resume(only) => self.resume(only),
            Ask::Again(task) => self.again(task),
            Ask::Budget => self.budget(),
            Ask::Crew(role) => self.crew(role),
        }
    }

    pub(super) fn stop(&self, task: TaskId) -> Reply {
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

    fn stop_all(&self) -> Reply {
        // Yolo would send the next ready work out as soon as this has stopped.
        let standing = &self.ctx.orders.autonomy;
        let mut also = "";
        if standing.mode() == Mode::Yolo {
            standing.set(&self.ctx.setup.db, Mode::Pilot, "/stop all")?;
            also = " This is pilot mode now, so that nothing I offer starts by itself.";
        }
        let fleet = &self.ctx.setup.fleet;
        // before the halt, which ends their waiting
        let waiting = self.started_waiting()?;
        fleet.halt();
        {
            let mut flight = lock(&self.ctx.flight);
            if matches!(*flight, Flight::Again(_)) {
                *flight = Flight::Out;
            }
        }
        let mut stopping = Vec::new();
        let mut refused = Vec::new();
        let mut out: BTreeSet<TaskId> = fleet.aboard().into_iter().collect();
        out.extend(waiting);
        for task in out {
            match self.stop(task) {
                Ok(_) => stopping.push(task),
                // it went with the work it is part of, or came home by itself meanwhile
                Err(_) if !fleet.aboard().contains(&task) => {}
                Err(_) if self.ctx.ledger()?.stopped(task).map_err(text)?.is_some() => {}
                Err(e) => refused.push(e),
            }
        }
        if !refused.is_empty() {
            return Err(refused.join("; "));
        }
        if stopping.is_empty() {
            return Ok(format!("No work is under way here.{also}"));
        }
        Ok(format!(
            "Stopping {}. What was done so far stays.{also}",
            names(&self.ctx.ledger()?, &stopping)
        ))
    }

    /// Goes on with what was cut off, a few at a time, as a dispatch would.
    fn resume(&self, only: Option<TaskId>) -> Reply {
        let ctx = &self.ctx;
        let ledger = ctx.ledger()?;
        let left = Left::read(&ctx.setup.db, &ledger)?;
        // Offers no crew took up, or due a retry, need their plan made anew.
        let ashore: Vec<TaskId> = talk::left_ashore(&ctx.setup)
            .map_err(text)?
            .into_iter()
            .filter(|t| held(&ctx.setup.db, t).is_none())
            .collect();
        if let Some(task) = only {
            let what = named(&ledger, task);
            if ashore.contains(&task) {
                self.send(vec![Voyage::Offer(task)]);
                return Ok(format!("Going on with {what}."));
            }
            if left.waiting.contains(&task) {
                return Err(format!("{what} waits for your answer, not for /resume"));
            }
            if !left.tasks.contains(&task) {
                return Err(match held(&ctx.setup.db, &task) {
                    Some(who) => format!("{what} is under way already, in {who}"),
                    None => match ledger.task(task) {
                        Err(_) => format!("there is no {task}"),
                        Ok(t) if t.status == TaskStatus::Proposed => {
                            format!("{what} has not started yet; /start {task} starts it")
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
        on.extend(left.tasks.iter().filter(|t| !ashore.contains(t)));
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

    /// Sends `jobs` out, at most as many at once as a dispatch may, until everything is stopped.
    fn send(&self, jobs: Vec<Voyage>) {
        let crews = jobs.len().min(self.ctx.seats());
        let halts = self.ctx.setup.fleet.halts();
        let queue = Arc::new(Mutex::new(VecDeque::from(jobs)));
        for _ in 0..crews {
            let (ctx, queue) = (self.ctx.clone(), queue.clone());
            let aboard = Aboard::new(&self.ctx.aboard);
            thread::spawn(move || {
                let _aboard = aboard;
                loop {
                    let next = lock(&queue).pop_front();
                    let Some(voyage) = next else {
                        return ctx.yolo(true);
                    };
                    let fleet = &ctx.setup.fleet;
                    let mut seat = None;
                    if let Voyage::Offer(task) | Voyage::Sail(task) = &voyage {
                        let found = loop {
                            match fleet.seat(*task, ctx.seats()) {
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
                    ctx.tell(voyage.sail(&ctx));
                    drop(seat);
                }
            });
        }
    }

    fn again(&self, task: TaskId) -> Reply {
        let ctx = &self.ctx;
        let model = ctx.orders.model.as_deref();
        let new = talk::try_again(&ctx.setup, &ctx.world, task, model).map_err(text)?;
        self.ctx.go(Voyage::Offer(new));
        Ok(String::new())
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

    /// What was cut off when Theseus last closed, said once when the bridge opens; nothing of it
    /// is started. It reads only.
    pub(super) fn cut_off(&self) -> Option<String> {
        let db = &self.ctx.setup.db;
        let ledger = Ledger::open_existing(db).ok()??;
        let left = Left::read(db, &ledger).ok()?;
        // offers whose crew only has to be sent again are, without being asked
        let idle = ledger.started_idle().ok()?;
        let tasks: Vec<TaskId> = left
            .tasks
            .into_iter()
            .filter(|t| !idle.contains(t))
            .collect();
        let scripts: Vec<String> = left
            .scripts
            .iter()
            .filter(|id| matches!(ledger.dispatch_by_gate(**id), Ok(None)))
            .map(ExecutionId::to_string)
            .collect();
        let many = tasks.len() + scripts.len() > 1;
        let mut what = Vec::new();
        if !tasks.is_empty() {
            what.push(names(&ledger, &tasks));
        }
        what.extend(scripts);
        if what.is_empty() {
            return None;
        }
        let (was, it) = if many {
            ("were", "them")
        } else {
            ("was", "it")
        };
        Some(format!(
            "{} {was} cut off when Theseus last closed. /resume goes on with {it}.",
            listed(&what)
        ))
    }
}

impl Context {
    /// Why what `ask` asks for makes no sense now, for a card that offers it.
    pub(super) fn crews_moot(&self, ask: &Ask<'_>) -> Option<String> {
        let ledger = self.ledger().ok()?;
        let status = |t: &TaskId| ledger.task(*t).ok().map(|t| t.status);
        let why = match ask {
            Ask::Stop(t) if ledger.stopped(*t).ok()?.is_some() => "it is stopped already",
            Ask::Stop(t) => match status(t)? {
                TaskStatus::Active => return None,
                TaskStatus::Proposed => "it has not started",
                _ => "it is over already",
            },
            Ask::StopAll if self.setup.fleet.aboard().is_empty() => "no work is under way",
            Ask::Resume(None) => {
                let left = Left::read(&self.setup.db, &ledger).ok()?;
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
                TaskStatus::Done => "it is done",
                _ => return None,
            },
            _ => return None,
        };
        Some(why.into())
    }

    /// Takes an execution of no run, so that no other process runs it meanwhile.
    pub(super) fn hold(&self, id: ExecutionId) -> Result<Hold, String> {
        Hold::execution(&self.setup.db, id)
    }
}
