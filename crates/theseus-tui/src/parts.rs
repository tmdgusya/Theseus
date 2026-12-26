//! Work that its crew split into parts (`spec/Parts.tla`): what the card of an offer promises, and
//! the card that names the parts no pick covers yet.

use std::collections::BTreeMap;

use theseus_ledger::{Mode, Part, TaskId, TaskStatus, picked_with};

use crate::acts::State;
use crate::app::Tui;
use crate::reader;

/// The command that starts all of `parts` that can start, with what starts again before them.
/// `None`: none of them can.
fn start(parts: &[&Part]) -> Option<String> {
    let named = picked_with(parts.iter().copied());
    let named: Vec<String> = named.iter().map(ToString::to_string).collect();
    (!named.is_empty()).then(|| format!("/start {}", named.join(" ")))
}

impl Tui {
    /// The card of `offer`, or of work to be tried again, says that it starts what it plans
    /// (Parts.tla `Says`).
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

    /// Those of [`Tui::parts_to_start`] with a card of their own near the box: not those whose
    /// start the newest answer already has on its card.
    pub(crate) fn parts_cards(&self) -> BTreeMap<TaskId, Vec<&Part>> {
        let acts = self.snap.talk.newest().map_or(&[][..], |(_, _, acts)| acts);
        let live = acts.iter().filter(|a| a.state == State::Open);
        let lines: Vec<&str> = live
            .flat_map(|a| a.options.iter().map(|o| o.line.as_str()))
            .collect();
        let mut out = self.parts_to_start();
        out.retain(|_, parts| start(parts).is_none_or(|line| !lines.contains(&line.as_str())));
        out
    }

    /// The command that starts the parts the card of `work` names: those and no others, whatever
    /// its crews plan meanwhile.
    pub(crate) fn start_parts(&self, work: TaskId) -> Option<String> {
        start(&self.parts_to_start().remove(&work)?)
    }

    /// The words on the button that starts the parts the card of `work` names. `None`: none of
    /// them can start now, so there is no button (Dispatch.tla `PickedCanStart`).
    pub(crate) fn start_parts_word(&self, parts: &[&Part]) -> Option<String> {
        let all = picked_with(parts.iter().copied());
        let again: Vec<TaskId> = parts.iter().flat_map(|p| p.again.clone()).collect();
        // the ones that nothing else here has to come before
        let waits = |t: &TaskId| {
            let before = self.snap.after.get(t);
            before.is_some_and(|b| b.iter().any(|b| again.contains(b)))
        };
        let mut first = all.iter().filter(|t| again.contains(t) && !waits(t));
        Some(match (first.next(), first.next()) {
            (Some(one), None) => {
                let title = self.snap.task(*one).map_or("", |t| t.title.as_str());
                self.lang.parts.again_from(&reader::short(title, 24))
            }
            (Some(_), Some(_)) => self.lang.parts.start_all(all.len()),
            (None, _) => match all.len() {
                0 => return None,
                1 => self.lang.parts.start_this.to_owned(),
                n => self.lang.parts.start(n),
            },
        })
    }

    /// What ended undone among the parts of `work` and starts again with the pick on its card.
    pub(crate) fn starts_again(&self, parts: &[&Part]) -> Vec<TaskId> {
        let mut again = picked_with(parts.iter().copied());
        again.retain(|t| !parts.iter().any(|p| p.task == *t));
        again
    }

    /// How work that is over and not done came to its end: `was stopped`, `did not work out`.
    pub(crate) fn undone_how(&self, task: TaskId) -> Option<&'static str> {
        let t = self.snap.task(task)?;
        Some(match t.status {
            TaskStatus::Active if t.stopped => self.lang.stand.being_stopped,
            TaskStatus::Failed | TaskStatus::Blocked if t.stopped => self.lang.stand.was_stopped,
            TaskStatus::Failed => self.lang.stand.failed,
            TaskStatus::Blocked => self.lang.stand.is_blocked,
            TaskStatus::Partial => self.lang.stand.is_in_part,
            _ => return None,
        })
    }

    /// Where the parts of `work` stand, whose own crew is back.
    pub(crate) fn parts_so_far(&self, work: TaskId) -> String {
        let count = |is: fn(TaskStatus) -> bool| {
            let parts = self.snap.tasks.iter().filter(|t| t.parent == Some(work));
            let now = parts.filter(|t| !self.snap.tried.contains(&t.id));
            now.filter(|t| is(t.status)).count()
        };
        let all = count(|_| true);
        // what is picked already waits for a crew or for another part, and for nobody's word
        let asked = self.parts_to_start();
        let asks = |t: TaskId| asked.values().flatten().any(|p| p.task == t);
        let open = self.snap.tasks.iter();
        let open = open.filter(|t| t.parent == Some(work) && t.status == TaskStatus::Proposed);
        let (yours, picked): (Vec<_>, Vec<_>) = open.partition(|t| asks(t.id));
        let states = [
            (count(|s| s == TaskStatus::Done), self.lang.stand.done),
            (
                count(|s| s == TaskStatus::Active),
                self.lang.stand.under_way,
            ),
            (picked.len(), self.lang.stand.in_line),
            (yours.len(), self.lang.stand.yours_to_start),
            (
                count(|s| {
                    matches!(
                        s,
                        TaskStatus::Failed | TaskStatus::Blocked | TaskStatus::Partial
                    )
                }),
                self.lang.stand.unfinished,
            ),
        ];
        let some = states.iter().filter(|(n, _)| *n > 0);
        let some: Vec<String> = some
            .map(|(n, what)| self.lang.parts.count(*n, what))
            .collect();
        self.lang.parts.so_far(all, &some.join(", "))
    }

    /// Asks the bridge once which of the open offers, and of the work that can be tried again, are
    /// for a crew that only plans.
    pub(crate) fn find_planners(&mut self) {
        let offers = self.snap.offered.iter().map(|o| o.task);
        let offers = offers.chain(self.undone());
        let new: Vec<TaskId> = offers.filter(|t| !self.planners.contains_key(t)).collect();
        for task in new {
            let Some(plans) = self.bridge.plans(task) else {
                continue;
            };
            self.planners.insert(task, plans);
            self.dirty = true;
        }
    }
}
