//! The crews of this process, and the switch that stops each. Across processes a [`Hold`] says who
//! works on a Task; the [`Fleet`] takes it for every crew that sets out.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use theseus_ai::CancellationToken;
use theseus_host::ledger::{Hold, TaskId};

use crate::{Failure, fail};

/// The crews of this process that are at sea or about to be.
#[derive(Clone, Default)]
pub struct Fleet(Arc<Inner>);

#[derive(Default)]
struct Inner {
    aboard: Mutex<BTreeMap<TaskId, CancellationToken>>,
    /// How often everything was stopped at once.
    halts: Mutex<u64>,
    settling: Mutex<()>,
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
        lock(&self.fleet.0.aboard).remove(&self.task);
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
        lock(&self.0.aboard).insert(task, cancel.clone());
        Ok(Aboard {
            fleet: self.clone(),
            task,
            cancel,
            _hold: hold,
        })
    }

    /// The Tasks this process has crews on.
    pub fn aboard(&self) -> Vec<TaskId> {
        lock(&self.0.aboard).keys().copied().collect()
    }

    /// Aborts the crew on `task`; `false` if none of this process is on it.
    pub(crate) fn abort(&self, task: TaskId) -> bool {
        match lock(&self.0.aboard).get(&task) {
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

    pub(crate) fn halts(&self) -> u64 {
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
}
