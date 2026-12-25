//! Who really works now. The ledger says what was begun; whether somebody is still on it, in this
//! process or another, is what the locks beside it say (`theseus_ledger::Hold`): the system lets
//! go of them when a process ends, however it ends. So nothing rows on screen that does not work.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};

use theseus_ledger::{ExecutionId, Origin, Status, TaskId, TaskStatus, answering, held, kept};

use crate::app::{Choice, Tui};
use crate::reader::{Exec, Snapshot};
use crate::talk::What;

/// Work changes hands between a click and the crew that takes it up: only what nobody has for
/// this long has been left.
const BETWEEN: Duration = Duration::from_secs(1);
/// Work that ended undone and can be tried again from the conversation: the newest.
const UNDONE: usize = 2;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Sea {
    /// Work with somebody on it, and who that is.
    tasks: BTreeMap<TaskId, String>,
    /// Executions that belong to no run.
    scripts: BTreeSet<ExecutionId>,
    /// Somebody answers in a conversation.
    talking: bool,
    /// Somebody keeps the ship, and with it whatever is dreamt.
    dreaming: bool,
}

/// How a Task that was started and has not ended stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// The sovereign stopped it, and its crew is on its way back.
    Stopping,
    /// It waits for the sovereign's answer.
    Asks,
    Works,
    /// Its own work is done; it waits for the Tasks it was split into.
    Parts,
    /// Between the word to go on and the crew that does.
    Starting,
    /// Nobody works on it: whoever did is gone.
    Left,
}

fn working(e: &Exec) -> bool {
    e.status == Status::Running
}

impl Sea {
    /// Looks at the locks beside the ledger at `db` for what `snap` says was begun.
    pub(crate) fn look(db: &Path, snap: &Snapshot) -> Sea {
        let mut sea = Sea::default();
        for t in snap.tasks.iter().filter(|t| t.status == TaskStatus::Active) {
            if let Some(who) = held(db, &t.id).filter(|_| !snap.talks.contains(&t.id)) {
                sea.tasks.insert(t.id, who);
            }
        }
        for e in snap.execs.iter().filter(|e| working(e)) {
            match snap.exec_task.get(&e.id) {
                _ if e.origin != Origin::Waking => sea.dreaming = sea.dreaming || kept(db),
                Some(t) if snap.talks.contains(t) => sea.talking = sea.talking || answering(db),
                Some(_) => {}
                None if held(db, &e.id).is_some() => {
                    sea.scripts.insert(e.id);
                }
                None => {}
            }
        }
        sea
    }
}

impl Tui {
    /// Looks who works; whether the screen shows it differently now.
    pub(crate) fn look_out(&mut self) -> bool {
        let sea = Sea::look(self.reader.path(), &self.snap);
        let mut idle = BTreeMap::new();
        for t in &self.snap.tasks {
            // one that waits for an answer has not been left: its crew comes back for it
            if t.status != TaskStatus::Active || sea.tasks.contains_key(&t.id) || self.asks(t.id) {
                continue;
            }
            // Cut off before this bridge opened; what can start by itself is given its moment.
            let before = !self.opened && self.snap.open_runs.contains(&t.id);
            let since = match self.idle.get(&t.id) {
                Some(since) => *since,
                None if before => None,
                None => Some(Instant::now()),
            };
            idle.insert(t.id, since);
        }
        let left = |idle: &BTreeMap<TaskId, Option<Instant>>| -> BTreeSet<TaskId> {
            let past = |s: &Option<Instant>| s.is_none_or(|at| at.elapsed() >= BETWEEN);
            idle.iter()
                .filter(|(_, s)| past(s))
                .map(|(t, _)| *t)
                .collect()
        };
        let now = left(&idle);
        let changed = sea != self.sea || now != self.left;
        self.sea = sea;
        self.idle = idle;
        self.left = now;
        changed
    }

    /// Somebody runs `e` now.
    pub(crate) fn live(&self, e: &Exec) -> bool {
        working(e)
            && match self.snap.exec_task.get(&e.id) {
                _ if e.origin != Origin::Waking => self.sea.dreaming,
                Some(t) if self.snap.talks.contains(t) => self.sea.talking,
                Some(t) => self.sea.tasks.contains_key(t),
                None => self.sea.scripts.contains(&e.id),
            }
    }

    /// `e` was cut off: it had not ended, and nobody runs it.
    pub(crate) fn cut_off(&self, e: &Exec) -> bool {
        let task = self.snap.exec_task.get(&e.id);
        working(e) && !self.live(e) && task.is_none_or(|t| self.left.contains(t))
    }

    /// The sovereign stopped the work `e` is part of, and it has not come to rest yet.
    pub(crate) fn stopping(&self, e: &Exec) -> bool {
        let task = self.snap.exec_task.get(&e.id);
        self.live(e) && task.is_some_and(|t| self.snap.stops.contains(t))
    }

    /// Another process works on `task`, and only there can it be stopped.
    pub(crate) fn away(&self, task: TaskId) -> Option<&str> {
        let who = self.sea.tasks.get(&task)?;
        (who != "this theseus").then_some(who)
    }

    fn asks(&self, task: TaskId) -> bool {
        let mut open = self.snap.open_petitions();
        open.any(|p| self.snap.exec_task.get(&p.execution) == Some(&task))
    }

    /// `e` ended because the sovereign stopped its work: no failure to act on.
    pub(crate) fn was_stopped(&self, e: &Exec) -> bool {
        let task = self.snap.exec_task.get(&e.id);
        let aborted = || Some(e.outcome.as_ref()?.pointer("/error/name")? == "Aborted");
        e.status == Status::Failed
            && task.is_some_and(|t| self.snap.stops.contains(t))
            && aborted() == Some(true)
    }

    /// Where `task`, which is under way as far as the ledger knows, stands.
    pub(crate) fn standing(&self, task: TaskId) -> Standing {
        let aboard = self.sea.tasks.contains_key(&task);
        if self.snap.stops.contains(&task) && aboard {
            Standing::Stopping
        } else if self.asks(task) {
            Standing::Asks
        } else if aboard {
            Standing::Works
        } else if self.snap.split.contains(&task) {
            Standing::Parts
        } else if self.left.contains(&task) {
            Standing::Left
        } else {
            Standing::Starting
        }
    }

    /// Work that was cut off and that the conversation on screen does not show by itself.
    pub(crate) fn left_elsewhere(&self) -> Vec<TaskId> {
        let shown: BTreeSet<TaskId> = self.snap.talk.offers().map(|o| o.task).collect();
        self.snap
            .open_runs
            .iter()
            .copied()
            .filter(|t| !shown.contains(t) && self.standing(*t) == Standing::Left)
            .collect()
    }

    /// What can be chosen about work that is not going on: go on with it, or try again.
    pub(crate) fn sea_choices(&self) -> Vec<Choice> {
        let talk = &self.snap.talk;
        let mut out: Vec<Choice> = talk
            .offers()
            .filter(|o| o.status == TaskStatus::Active && self.standing(o.task) == Standing::Left)
            .map(|o| Choice::Continue(o.task))
            .collect();
        let undone = talk.lines.iter().rev().filter_map(|l| match &l.what {
            What::Ended {
                task,
                status,
                again: false,
                ..
            } if *status != TaskStatus::Done => Some(*task),
            _ => None,
        });
        let mut undone: Vec<TaskId> = undone.take(UNDONE).collect();
        undone.reverse();
        for t in undone {
            out.extend([Choice::Again(t), Choice::TalkOver(t)]);
        }
        out.extend(self.left_elsewhere().into_iter().map(Choice::Continue));
        out
    }

    /// The first of two steps to stop what the Deck's cursor is on: it says what Enter does now.
    pub(crate) fn arm(&mut self, id: ExecutionId) {
        let Some(e) = self.snap.execs.iter().find(|e| e.id == id) else {
            return;
        };
        let task = self.snap.exec_task.get(&id).copied();
        let title = task
            .and_then(|t| self.snap.task(t))
            .map(|t| t.title.clone());
        let (say, act) = match (task, title) {
            _ if self.stopping(e) => ("it is stopping already".into(), false),
            _ if self.cut_off(e) => ("nothing runs here: it was cut off".into(), false),
            _ if !matches!(e.status, Status::Running | Status::Parked) => {
                ("it has ended: there is nothing to stop".into(), false)
            }
            _ if e.origin != Origin::Waking => {
                ("Theseus is dreaming; /dream off stops it".into(), false)
            }
            (Some(t), _) if self.snap.talks.contains(&t) => (
                "Enter stops Theseus's answer · any other key lets it go on".into(),
                true,
            ),
            (Some(t), _) if self.away(t).is_some() => (
                format!(
                    "{} works on it; stop it there",
                    self.away(t).unwrap_or_default()
                ),
                false,
            ),
            (Some(_), Some(title)) => (
                format!("Enter stops “{title}” · any other key lets it go on"),
                true,
            ),
            _ => ("it belongs to no task and ends by itself".into(), false),
        };
        self.armed = act.then_some(id);
        self.notice = Some((say, act));
    }

    /// The second step.
    pub(crate) fn stop_exec(&mut self, id: ExecutionId) {
        let Some(task) = self.snap.exec_task.get(&id).copied() else {
            return;
        };
        let reply = if self.snap.talks.contains(&task) {
            self.hush();
            Ok("Stopping the answer.".to_owned())
        } else {
            self.bridge.submit(&format!("/stop {task}"))
        };
        self.notice = Some(match reply {
            Ok(said) => (said, false),
            Err(why) => (format!("✗ {why}"), true),
        });
        self.refresh();
    }

    /// Stops the answer being given; the screen says so at once.
    pub(crate) fn hush(&mut self) {
        self.hushed = self.bridge.hush();
        self.touch();
    }
}
