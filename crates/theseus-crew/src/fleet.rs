//! The crews of this process, and the switch that stops each. Across processes a [`Hold`] says who
//! works on a Task; the [`Fleet`] takes it for every crew that sets out. It also counts them:
//! whoever sends crews out by itself takes a [`Seat`] first, and there are only so many
//! (`spec/Dispatch.tla` `SeatsBounded`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use theseus_ai::CancellationToken;
use theseus_host::ledger::{Hold, TaskId};
use tokio::sync::watch;

use crate::{Failure, fail};

/// The crews of this process that are at sea or about to be.
#[derive(Clone, Default)]
pub struct Fleet(Arc<Inner>);

#[derive(Default)]
struct Inner {
    crews: Mutex<Crews>,
    /// Told whenever a crew is back or a seat is given up.
    freed: watch::Sender<()>,
    /// The Tasks a dispatcher of this process takes up again without being asked: those it sent
    /// out itself, and those the sovereign spoke of.
    ours: Mutex<BTreeSet<TaskId>>,
    /// How often everything was stopped at once.
    halts: Mutex<u64>,
    settling: Mutex<()>,
}

#[derive(Default)]
struct Crews {
    aboard: BTreeMap<TaskId, CancellationToken>,
    seats: BTreeSet<TaskId>,
}

impl Crews {
    fn out(&self) -> usize {
        let waiting = |t: &&TaskId| !self.aboard.contains_key(t);
        self.aboard.len() + self.seats.iter().filter(waiting).count()
    }
}

/// A place at sea for a crew on one Task, from before the Task is decided until its crew is back.
pub struct Seat {
    fleet: Fleet,
    task: TaskId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoSeat {
    /// As many crews as may are out: [`Fleet::free`] tells when one is back.
    Full,
    /// Somebody in this process sees to that Task already.
    Taken,
}

impl Drop for Seat {
    fn drop(&mut self) {
        lock(&self.fleet.0.crews).seats.remove(&self.task);
        self.fleet.0.freed.send_replace(());
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A crew on its Task: nobody else works on it while this lives.
pub(crate) struct Aboard {
    fleet: Fleet,
    pub task: TaskId,
    pub cancel: CancellationToken,
    _hold: Hold,
}

impl Drop for Aboard {
    fn drop(&mut self) {
        lock(&self.fleet.0.crews).aboard.remove(&self.task);
        self.fleet.0.freed.send_replace(());
    }
}

impl Fleet {
    /// Takes `task` for a crew of this process. `Err`: somebody else works on it.
    pub(crate) fn board(
        &self,
        db: &Path,
        task: TaskId,
        cancel: &CancellationToken,
    ) -> Result<Aboard, Failure> {
        let hold = Hold::take(db, &task)
            .map_err(fail)?
            .map_err(|who| Failure(format!("{task} is being worked on by {who}")))?;
        let cancel = cancel.child_token();
        lock(&self.0.crews).aboard.insert(task, cancel.clone());
        Ok(Aboard {
            fleet: self.clone(),
            task,
            cancel,
            _hold: hold,
        })
    }

    /// The Tasks this process has crews on.
    pub fn aboard(&self) -> Vec<TaskId> {
        lock(&self.0.crews).aboard.keys().copied().collect()
    }

    /// A place for a crew on `task`, while fewer than `max` crews are out, whoever sent them. A
    /// crew the sovereign sends needs none, and counts all the same.
    pub fn seat(&self, task: TaskId, max: usize) -> Result<Seat, NoSeat> {
        let mut crews = lock(&self.0.crews);
        if crews.seats.contains(&task) || crews.aboard.contains_key(&task) {
            return Err(NoSeat::Taken);
        }
        if crews.out() >= max {
            return Err(NoSeat::Full);
        }
        crews.seats.insert(task);
        Ok(Seat {
            fleet: self.clone(),
            task,
        })
    }

    /// Waits until fewer than `max` crews are out.
    pub async fn free(&self, max: usize) {
        let mut freed = self.0.freed.subscribe();
        while lock(&self.0.crews).out() >= max {
            // the sender is as old as the fleet
            let _ = freed.changed().await;
        }
    }

    /// From now on a dispatcher of this process may take `task` up again without being asked.
    pub fn claim(&self, task: TaskId) {
        lock(&self.0.ours).insert(task);
    }

    pub(crate) fn is_ours(&self, task: TaskId) -> bool {
        lock(&self.0.ours).contains(&task)
    }

    /// Aborts the crew on `task`; `false` if none of this process is on it.
    pub(crate) fn abort(&self, task: TaskId) -> bool {
        match lock(&self.0.crews).aboard.get(&task) {
            Some(cancel) => {
                cancel.cancel();
                true
            }
            None => false,
        }
    }

    /// Everything is being stopped: a dispatch under way sends nobody else out.
    pub fn halt(&self) {
        *lock(&self.0.halts) += 1;
    }

    /// How often [`Fleet::halt`] was called. Whoever has crews still to send looks at it first.
    pub fn halts(&self) -> u64 {
        *lock(&self.0.halts)
    }

    /// Statuses roll up one at a time.
    pub(crate) fn settling(&self) -> MutexGuard<'_, ()> {
        lock(&self.0.settling)
    }
}

#[cfg(test)]
mod tests {
    use theseus_host::ledger::{ExecutionId, held};

    use super::*;

    #[test]
    fn work_is_held_by_one_at_a_time_and_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.db");
        let (fleet, cancel) = (Fleet::default(), CancellationToken::new());
        assert_eq!(held(&db, &TaskId(4)), None);
        let aboard = fleet.board(&db, TaskId(4), &cancel).unwrap();
        assert_eq!(held(&db, &TaskId(4)).as_deref(), Some("this theseus"));
        assert_eq!(held(&db, &TaskId(5)), None);
        assert_eq!(fleet.aboard(), [TaskId(4)]);
        let second = fleet.board(&db, TaskId(4), &cancel).err().unwrap();
        assert_eq!(second.0, "task/4 is being worked on by this theseus");
        assert!(fleet.abort(TaskId(4)) && aboard.cancel.is_cancelled());
        assert!(!cancel.is_cancelled(), "only that crew");
        assert!(!fleet.abort(TaskId(5)));
        drop(aboard);
        assert_eq!(held(&db, &TaskId(4)), None);
        assert_eq!(fleet.aboard(), []);
        drop(fleet.board(&db, TaskId(4), &cancel).unwrap());
        drop(Hold::execution(&db, ExecutionId(4)).unwrap());
        let left = std::fs::read_dir(dir.path().join("ledger.db.sailing")).unwrap();
        assert_eq!(left.count(), 0, "nothing is left lying about");
    }

    #[tokio::test]
    async fn seats_are_counted_with_the_crews_nobody_asked_a_seat_for() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.db");
        let (fleet, cancel) = (Fleet::default(), CancellationToken::new());
        let one = fleet.seat(TaskId(1), 2).unwrap();
        assert!(fleet.seat(TaskId(1), 2).is_err(), "once for each Task");
        let crew = fleet.board(&db, TaskId(1), &cancel).unwrap();
        fleet.free(2).await;
        let picked = fleet.board(&db, TaskId(2), &cancel).unwrap();
        assert!(fleet.seat(TaskId(3), 2).is_err());
        drop(crew);
        assert!(
            fleet.seat(TaskId(3), 2).is_err(),
            "its seat is not given up"
        );
        let waits = tokio::spawn({
            let fleet = fleet.clone();
            async move { fleet.free(2).await }
        });
        tokio::task::yield_now().await;
        assert!(!waits.is_finished());
        drop(one);
        waits.await.unwrap();
        assert!(fleet.seat(TaskId(3), 2).is_ok());
        drop(picked);
    }
}
