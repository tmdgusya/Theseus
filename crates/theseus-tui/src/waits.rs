//! The parts that work was split into, each by name, and what one that has not started waits for
//! (`spec/Parts.tla`, `spec/Dispatch.tla` `MayDecide`).

use theseus_ledger::{TaskId, TaskStatus};

use crate::app::Tui;
use crate::reader::Task;
use crate::sea::Standing;

/// A part, and where it stands in a few words.
pub(crate) struct PartOf {
    pub task: TaskId,
    /// How deep: 1 is a part of the work, 2 a part of a part.
    pub depth: usize,
    pub glyph: &'static str,
    pub state: String,
}

impl Tui {
    /// Everything `work` was split into, in the order it was planned, parts of a part under it.
    pub(crate) fn parts_of(&self, work: TaskId) -> Vec<PartOf> {
        let mut out = Vec::new();
        let mut open = vec![(work, 0)];
        while let Some((task, depth)) = open.pop() {
            if depth > 0
                && let Some((glyph, state)) = self.part_stands(task)
            {
                out.push(PartOf {
                    task,
                    depth,
                    glyph,
                    state,
                });
            }
            // a part is younger than what it is a part of, so this ends
            let below = self.snap.tasks.iter().rev();
            let below = below.filter(|t| t.parent == Some(task) && t.id > task);
            // the new try stands for it
            let below = below.filter(|t| !self.snap.tried.contains(&t.id));
            open.extend(below.map(|t| (t.id, depth + 1)));
        }
        out
    }

    /// A part's glyph, and where it stands in a few words.
    pub(crate) fn part_stands(&self, task: TaskId) -> Option<(&'static str, String)> {
        let status = self.snap.task(task)?.status;
        let (glyph, state) = match status {
            TaskStatus::Proposed => return Some(("▒", self.waits_for(task)?)),
            TaskStatus::Active => match self.stands(task) {
                Standing::Works => ("█", self.lang.stand.working),
                Standing::Asks => ("▒", self.lang.stand.for_your_answer),
                Standing::Parts => ("▒", self.lang.stand.its_own_parts),
                Standing::Stopping => ("▒", self.lang.stand.stopping),
                Standing::Starting => ("▒", self.lang.stand.setting_out),
                Standing::Left => return Some(("▒", self.why_left(task))),
            },
            TaskStatus::Done => ("░", self.lang.stand.done),
            TaskStatus::Replaced => return None,
            _ if self.snap.stopped(task) => ("·", self.lang.stand.stopped),
            TaskStatus::Partial => ("░", self.lang.stand.in_part),
            TaskStatus::Blocked => ("✗", self.lang.stand.blocked),
            TaskStatus::Failed => ("✗", self.lang.stand.failed),
        };
        Some((glyph, state.to_owned()))
    }

    /// What `task`, which has not started, waits for, in plain words. `None` when it has.
    pub(crate) fn waits_for(&self, task: TaskId) -> Option<String> {
        let t = self.snap.task(task)?;
        if t.status != TaskStatus::Proposed {
            return None;
        }
        let after = self.after(task);
        let asks = self.parts_to_start();
        let offered = t.parent.is_some_and(|p| self.snap.talks.contains(&p));
        Some(if self.snap.asking.contains(&task) {
            self.lang.stand.for_your_answer.to_owned()
        } else if offered || asks.values().flatten().any(|p| p.task == task) {
            match after {
                Some(after) => self.lang.stand.yours_to_start_after(&after),
                None => self.lang.stand.yours_to_start.to_owned(),
            }
        } else if let Some(after) = after {
            after
        } else if t.parent.is_some_and(|p| self.plans_still(p)) {
            self.lang.stand.plan_first.to_owned()
        } else if let Some(why) = self.engine_says(task) {
            why.to_owned()
        } else if !self.of_a_talk(task) {
            self.lang.stand.until_dispatch.to_owned()
        } else if self.at_work().next().is_some() {
            self.lang.stand.no_crew_free.to_owned()
        } else {
            self.lang.stand.setting_out.to_owned()
        })
    }

    /// The work `task` comes after and that is not done: what ended undone first, for that is
    /// what holds it up.
    pub(crate) fn after(&self, task: TaskId) -> Option<String> {
        let before = self.snap.after.get(&task)?;
        let undone = before
            .iter()
            .find_map(|b| Some((self.snap.task(*b)?, self.undone_how(*b)?)));
        if let Some((first, how)) = undone {
            return Some(self.lang.stand.after_undone(&first.title, &how));
        }
        let open = |t: &&Task| matches!(t.status, TaskStatus::Proposed | TaskStatus::Active);
        let mut left = before
            .iter()
            .filter_map(|b| self.snap.task(*b))
            .filter(open);
        let first = left.next()?;
        Some(match left.count() {
            0 => self.lang.stand.after(&first.title),
            n => self.lang.stand.after_more(&first.title, n),
        })
    }

    /// The crew of `work` is still at it, so it may split off more.
    fn plans_still(&self, work: TaskId) -> bool {
        self.snap.open_runs.contains(&work)
    }

    /// `task` comes from something said in a talk, so a pick starts it and no `/dispatch`.
    fn of_a_talk(&self, task: TaskId) -> bool {
        let up = |t: &TaskId| self.snap.task(*t)?.parent;
        std::iter::successors(Some(task), up).any(|t| self.snap.talks.contains(&t))
    }
}
