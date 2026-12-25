//! Who really works now. The ledger says what was begun; whether somebody is still on it, in this
//! process or another, is what the locks beside it say (`theseus_ledger::Hold`): the system lets
//! go of them when a process ends, however it ends. So nothing rows on screen that does not work.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};

use theseus_ledger::{
    ExecutionId, OfferId, Origin, Proposal, ProposalId, Status, TaskId, TaskStatus, answering,
    held, kept,
};

use crate::Ashore;
use crate::acts::{Act, State};
use crate::app::{DeckKey, Tui};
use crate::reader::{Exec, Snapshot};
use crate::story;
use crate::talk::{Offer, What};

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
    /// Changes that are being written into the World.
    changes: BTreeSet<ProposalId>,
    /// Cards whose pick is being carried out.
    cards: BTreeSet<OfferId>,
    /// Somebody answers in a conversation.
    talking: bool,
    /// Somebody keeps the ship, and with it whatever is dreamt.
    dreaming: bool,
    /// What the engine knows of work nobody is on.
    ashore: BTreeMap<TaskId, Ashore>,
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
    /// It starts by itself when a dream is over.
    Waits,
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
        let approved = snap.proposals.iter().filter(|p| p.unfinished());
        sea.changes = (approved.map(|p| p.id))
            .filter(|p| held(db, p).is_some())
            .collect();
        for line in &snap.talk.lines {
            let What::Said { acts, .. } = &line.what else {
                continue;
            };
            let untold = |a: &&Act| matches!(a.state, State::Chosen(_, None));
            let cards = acts.iter().filter(untold).map(|a| a.id);
            sea.cards.extend(cards.filter(|a| held(db, a).is_some()));
        }
        sea
    }
}

impl Tui {
    /// Looks who works; whether the screen shows it differently now.
    pub(crate) fn look_out(&mut self) -> bool {
        let mut sea = Sea::look(self.reader.path(), &self.snap);
        sea.ashore = self.bridge.ashore();
        sea.dreaming &= self.bridge.dreaming().unwrap_or(true);
        for (t, why) in &sea.ashore {
            // its crew is chosen, and does nothing yet; one that is stopped is on its way back
            if *why == Ashore::Dream && !self.snap.stops.contains(t) {
                sea.tasks.remove(t);
            }
        }
        if let Some(DeckKey::Proposal(p)) = self.deck
            && sea.changes.contains(&p) != self.writing(p)
        {
            // its choices are others now, and an Enter was meant for what was there
            self.answer = None;
        }
        let mut idle = BTreeMap::new();
        for t in self.snap.tasks.iter() {
            // one that waits for an answer has not been left: its crew comes back for it
            let seen_to =
                sea.tasks.contains_key(&t.id) || sea.ashore.get(&t.id) == Some(&Ashore::Dream);
            if t.status != TaskStatus::Active || seen_to || self.asks(t.id) {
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

    /// `p` is approved, and somebody is writing it into the World now.
    pub(crate) fn writing(&self, p: ProposalId) -> bool {
        self.sea.changes.contains(&p)
    }

    /// What was picked on `card` is being carried out.
    pub(crate) fn carrying(&self, card: OfferId) -> bool {
        self.sea.cards.contains(&card)
    }

    /// How many things wait for the sovereign: questions, and changes to the World.
    pub(crate) fn needs_you(&self) -> usize {
        self.snap.needs_you() - self.sea.changes.len().min(self.snap.proposals.len())
    }

    /// The change the conversation has a card for: one the newest message brought up, else the
    /// first that waits, else one under way.
    pub(crate) fn change_shown(&self) -> Option<&Proposal> {
        let all = &self.snap.proposals;
        let find = |id: &ProposalId| all.iter().find(|p| p.id == *id);
        if let Some(p) = self.snap.talk.changes().iter().find_map(find) {
            return Some(p);
        }
        all.iter().find(|p| !self.writing(p.id)).or(all.first())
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
        self.snap.asking.contains(&task)
    }

    /// `e` ended because the sovereign stopped its work: no failure to act on.
    pub(crate) fn was_stopped(&self, e: &Exec) -> bool {
        let task = self.snap.exec_task.get(&e.id);
        e.status == Status::Failed
            && task.is_some_and(|t| self.snap.stops.contains(t))
            && story::aborted(e)
    }

    /// Where `task`, which is under way as far as the ledger knows, stands.
    pub(crate) fn stands(&self, task: TaskId) -> Standing {
        let aboard = self.sea.tasks.contains_key(&task);
        if self.snap.stops.contains(&task) && aboard {
            Standing::Stopping
        } else if self.waits(task) {
            Standing::Waits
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

    /// `task` starts by itself when a dream is over.
    pub(crate) fn waits(&self, task: TaskId) -> bool {
        self.sea.ashore.get(&task) == Some(&Ashore::Dream)
    }

    /// The work that starts by itself when a dream is over.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = TaskId> + '_ {
        let ashore = self.sea.ashore.iter();
        ashore
            .filter(|(_, why)| **why == Ashore::Dream)
            .map(|(t, _)| *t)
    }

    /// Why nobody works on `task`, which is [`Standing::Left`].
    pub(crate) fn why_left(&self, task: TaskId) -> String {
        match (self.sea.ashore.get(&task), self.idle.get(&task)) {
            (Some(Ashore::Refused(why)), _) => format!("nothing runs now: {why}"),
            // the only time it is known that Theseus closed on it
            (_, Some(None)) => "stopped when Theseus closed; nothing runs now".into(),
            _ => "nobody works on it now".into(),
        }
    }

    /// Work that was cut off and that the conversation on screen does not show by itself.
    pub(crate) fn left_elsewhere(&self) -> Vec<TaskId> {
        let shown: BTreeSet<TaskId> = self.snap.talk.offers().map(|o| o.task).collect();
        self.snap
            .open_runs
            .iter()
            .copied()
            .filter(|t| !shown.contains(t) && self.stands(*t) == Standing::Left)
            .collect()
    }

    /// Offered work that was cut off: it can be gone on with.
    pub(crate) fn is_left(&self, o: &Offer) -> bool {
        o.status == TaskStatus::Active && self.stands(o.task) == Standing::Left
    }

    /// The newest work that ended undone and was not tried again since.
    pub(crate) fn undone(&self) -> Vec<TaskId> {
        let undone = self
            .snap
            .talk
            .lines
            .iter()
            .rev()
            .filter_map(|l| match &l.what {
                What::Ended {
                    task,
                    status,
                    again: false,
                    ..
                } if *status != TaskStatus::Done => Some(*task),
                _ => None,
            });
        undone.take(UNDONE).collect()
    }

    /// The work somebody is on now.
    pub(crate) fn at_work(&self) -> impl Iterator<Item = TaskId> + '_ {
        self.sea.tasks.keys().copied()
    }

    /// How many are at work: crews, scripts of their own, and the dreams. Theseus looking
    /// something up for its answer is not one.
    pub(crate) fn working(&self) -> usize {
        self.sea.tasks.len() + self.sea.scripts.len() + usize::from(self.sea.dreaming)
    }

    /// Whether `row` of Work can be stopped: somebody is on it, or it waits for an answer.
    pub(crate) fn can_stop(&self, row: DeckKey) -> bool {
        match row {
            DeckKey::Work(t) => {
                (self.snap.task(t)).is_some_and(|t| t.status == TaskStatus::Active)
                    && matches!(
                        self.stands(t),
                        Standing::Works | Standing::Asks | Standing::Waits
                    )
            }
            DeckKey::Talk => self.sea.talking,
            _ => false,
        }
    }

    /// The first of two steps to stop what the cursor of Work is on: it says what Enter does now.
    pub(crate) fn arm(&mut self, row: DeckKey) {
        let live = |e: &Exec| self.row_of(e) == row && self.live(e);
        let (say, act) = match row {
            DeckKey::Work(t) => {
                let title = (self.snap.task(t)).map_or_else(String::new, |t| t.title.clone());
                let active = |t: &crate::reader::Task| t.status == TaskStatus::Active;
                match self.stands(t) {
                    _ if !self.snap.task(t).is_some_and(active) => {
                        ("it has ended: there is nothing to stop".into(), false)
                    }
                    Standing::Stopping => ("it is stopping already".into(), false),
                    Standing::Left => (self.why_left(t), false),
                    Standing::Starting => ("it is only setting out: try again".into(), false),
                    Standing::Parts => (
                        "its own part is done; its other parts stop on rows of their own".into(),
                        false,
                    ),
                    Standing::Works | Standing::Asks | Standing::Waits => match self.away(t) {
                        Some(who) => (format!("{who} works on it; stop it there"), false),
                        None => (
                            format!("Enter stops “{title}” · any other key lets it go on"),
                            true,
                        ),
                    },
                }
            }
            DeckKey::Talk if self.sea.talking => (
                "Enter stops Theseus's answer · any other key lets it go on".into(),
                true,
            ),
            DeckKey::Dreams if self.sea.dreaming => {
                ("Theseus is dreaming; /dream off stops it".into(), false)
            }
            DeckKey::Exec(_) if self.snap.execs.iter().any(live) => {
                ("it belongs to no work and ends by itself".into(), false)
            }
            _ => ("it has ended: there is nothing to stop".into(), false),
        };
        self.armed = act.then_some(row);
        self.notice = Some((say, act));
    }

    /// The second step.
    pub(crate) fn stop_row(&mut self, row: DeckKey) {
        let reply = match row {
            DeckKey::Talk => {
                self.hush();
                Ok("Stopping the answer.".to_owned())
            }
            DeckKey::Work(task) => self.bridge.submit(&format!("/stop {task}")),
            _ => return,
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
