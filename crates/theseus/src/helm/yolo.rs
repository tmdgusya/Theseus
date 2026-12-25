//! What yolo does by itself (`spec/Conversation.tla` `StartByOrder`): it starts the Tasks Theseus
//! offered since it was switched on, and sends crews to the Tasks that are ready. It looks when
//! something ended that could have left work: an answer, a crew's voyage, or the switch itself.
//!
//! It starts Tasks and nothing else. A petition, an approval, a budget, the mode itself, and any
//! other choice put before the sovereign stay the sovereign's.

use std::thread;
use std::time::Duration;

use theseus_crew::talk;
use theseus_host::ledger::ModeChangeId;

use super::{Context, Voyage, text};

/// How long yolo stands before it acts on what was already there. Shift+Tab goes through yolo on
/// the way round to ask, and passing it sends nobody out.
const PASSING: Duration = Duration::from_secs(2);

impl Context {
    /// The sovereign has just switched to yolo, or opened the bridge in it.
    pub(super) fn yolo_begins(&self) {
        let Some(order) = self.orders.autonomy.order() else {
            return;
        };
        let ctx = self.clone();
        thread::spawn(move || {
            thread::sleep(PASSING);
            if ctx.orders.autonomy.order() == Some(order) {
                ctx.yolo(true);
            }
        });
    }

    /// Starts what the standing order in force covers, if there is one. `crews`: also sends crews
    /// to ready Tasks.
    pub(super) fn yolo(&self, crews: bool) {
        if let Some(order) = self.orders.autonomy.order()
            && let Err(e) = self.act_under(order, crews)
        {
            self.tell(Err(format!("yolo: {e}")));
        }
    }

    fn act_under(&self, order: ModeChangeId, crews: bool) -> Result<(), String> {
        let ledger = self.ledger()?;
        for task in ledger.covered_offers(order).map_err(text)? {
            let model = self.orders.model.as_deref();
            match talk::start_by_order(&self.setup, &self.world, task, model, order) {
                Ok(_) => {
                    self.go(Voyage::Offer(task));
                }
                // started, put off, or the order ended, since the look above
                Err(_) if !ledger.covered_offers(order).map_err(text)?.contains(&task) => {}
                Err(e) if self.orders.autonomy.untold(task) => {
                    self.tell(Err(format!("yolo cannot start {task}: {e}")));
                }
                Err(_) => {}
            }
        }
        if crews && !ledger.ready_tasks().map_err(text)?.is_empty() {
            let said = self.go(Voyage::Dispatch(Some(order)));
            self.tell(Ok(format!("yolo: {said}")));
        }
        Ok(())
    }
}
