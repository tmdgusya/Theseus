//! The parts that a crew splits its work into (`spec/Parts.tla`). What the sovereign picked goes out
//! as soon as that crew is back; the other parts wait on one card, which starts them with one pick.

use std::thread;

use theseus_crew::{Sender, talk};
use theseus_host::ledger::{Autonomy, Mode, TaskId, TaskStatus};
use theseus_tui::Reply;

use super::yolo::PASSING;
use super::{Context, Helm, Voyage, text};

impl Context {
    /// A crew came home: what it planned goes out as far as the sovereign picked it, and yolo looks
    /// for more.
    pub(super) fn crew_is_back(&self) {
        self.send_picked();
        self.yolo(true);
    }

    /// Sends crews to the parts that a pick covers, if there are any.
    pub(super) fn send_picked(&self) {
        match self.some_picked() {
            Ok(true) => {
                self.go(Voyage::Dispatch(Sender::Picks));
            }
            Ok(false) => {}
            Err(e) => self.tell(Err(e)),
        }
    }

    fn some_picked(&self) -> Result<bool, String> {
        let (ledger, level) = (self.ledger()?, self.orders.autonomy.level());
        for task in ledger.ready_tasks().map_err(text)? {
            if ledger.pick_for(task, level).map_err(text)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The mode was set. In ask mode the promise that work starts what it plans rests; once
    /// another mode has stood for a moment it holds again.
    pub(super) fn promises_hold(&self, mode: Mode) {
        if mode.level() == Autonomy::L0 || !self.setup.db.exists() {
            return;
        }
        let ctx = self.clone();
        thread::spawn(move || {
            thread::sleep(PASSING);
            if ctx.orders.autonomy.mode() == mode {
                ctx.send_picked();
            }
        });
    }

    /// As many crews are out as may be.
    pub(super) fn full(&self) -> bool {
        self.setup.fleet.full(self.seats())
    }

    /// `task` is a part of started work, not an offer.
    pub(super) fn is_part(&self, task: TaskId) -> Result<bool, String> {
        let ledger = self.ledger()?;
        let task = ledger.task(task).map_err(text)?;
        match task.parent.filter(|_| task.status == TaskStatus::Proposed) {
            Some(parent) => Ok(!ledger.is_conversation(parent).map_err(text)?),
            None => Ok(false),
        }
    }

    /// Why `parts` cannot be started now, for a card that offers it.
    pub(super) fn parts_moot(&self, parts: &[TaskId]) -> Option<String> {
        let waiting = self.ledger().ok()?.waiting_parts().ok()?;
        let some = waiting.iter().any(|w| parts.contains(&w.task));
        (!some).then(|| "they have started already, or do not wait".into())
    }
}

impl Helm {
    /// "Start its N parts": the ones the card named, with one pick.
    pub(super) fn start_parts(&mut self, parts: &[TaskId]) -> Reply {
        let ctx = &self.ctx;
        talk::start_parts(&ctx.setup, &ctx.world, parts).map_err(text)?;
        ctx.send_picked();
        Ok(match ctx.full() {
            true => "They start as soon as a crew is free.".into(),
            false => String::new(),
        })
    }
}
