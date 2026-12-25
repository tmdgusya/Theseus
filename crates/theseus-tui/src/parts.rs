//! Work that its crew split into parts (`spec/Parts.tla`): what the card of an offer promises, and
//! the card that names the parts no pick covers yet.

use std::collections::BTreeMap;

use theseus_ledger::{Mode, Part, TaskId, TaskStatus};

use crate::app::Tui;

impl Tui {
    /// The card of `offer` says that it starts what it plans (Parts.tla `Says`).
    pub(crate) fn promises(&self, offer: TaskId) -> bool {
        self.planners.get(&offer) == Some(&true)
            && matches!(self.bridge.mode(), Some(Mode::Pilot | Mode::Auto))
    }

    /// The parts that wait for the sovereign to start them, under the work they are part of
    /// (Parts.tla `ToAsk`). Yolo starts them by itself.
    pub(crate) fn parts_to_start(&self) -> BTreeMap<TaskId, Vec<&Part>> {
        let mode = self.bridge.mode();
        let mut out: BTreeMap<TaskId, Vec<&Part>> = BTreeMap::new();
        if mode == Some(Mode::Yolo) {
            return out;
        }
        for part in &self.snap.parts {
            if !part.promised || mode == Some(Mode::Ask) {
                out.entry(part.work).or_default().push(part);
            }
        }
        out
    }

    /// The command that starts the parts the card of `work` names: those and no others, whatever
    /// its crews plan meanwhile.
    pub(crate) fn start_parts(&self, work: TaskId) -> Option<String> {
        let parts = self.parts_to_start().remove(&work)?;
        let named: Vec<String> = parts.iter().map(|p| p.task.to_string()).collect();
        Some(format!("/start {}", named.join(" ")))
    }

    /// Where the parts of `work` stand, whose own crew is back.
    pub(crate) fn parts_so_far(&self, work: TaskId) -> String {
        let count = |is: fn(TaskStatus) -> bool| {
            let parts = self.snap.tasks.iter().filter(|t| t.parent == Some(work));
            parts.filter(|t| is(t.status)).count()
        };
        let all = count(|_| true);
        // what is picked already waits for a crew or for another part, and for nobody's word
        let asked = self.parts_to_start();
        let asks = |t: TaskId| asked.values().flatten().any(|p| p.task == t);
        let open = self.snap.tasks.iter();
        let open = open.filter(|t| t.parent == Some(work) && t.status == TaskStatus::Proposed);
        let (yours, picked): (Vec<_>, Vec<_>) = open.partition(|t| asks(t.id));
        let states = [
            (count(|s| s == TaskStatus::Done), "done"),
            (count(|s| s == TaskStatus::Active), "under way"),
            (picked.len(), "in line"),
            (yours.len(), "for you to start"),
            (
                count(|s| {
                    matches!(
                        s,
                        TaskStatus::Failed | TaskStatus::Blocked | TaskStatus::Partial
                    )
                }),
                "not finished",
            ),
        ];
        let some = states.iter().filter(|(n, _)| *n > 0);
        let some: Vec<String> = some.map(|(n, what)| format!("{n} {what}")).collect();
        let parts = if all == 1 { "part" } else { "parts" };
        format!("it has {all} {parts}: {}", some.join(", "))
    }

    /// Asks the bridge once which of the open offers are for a crew that only plans.
    pub(crate) fn find_planners(&mut self) {
        let offers = self.snap.talk.open_offers().map(|o| o.task);
        let new: Vec<TaskId> = offers.filter(|t| !self.planners.contains_key(t)).collect();
        for task in new {
            self.planners.insert(task, self.bridge.plans(task));
            self.dirty = true;
        }
    }
}
