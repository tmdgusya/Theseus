//! What yolo does by itself (`spec/Conversation.tla` `StartByOrder`): it starts the Tasks Theseus
//! offered since it was switched on, and sends crews to the Tasks that are ready. It looks when
//! something ended that could have left work: an answer, a crew's voyage, or the switch itself.
//! Its crews count against `--max` together with the dispatcher's.
//!
//! It starts Tasks and nothing else. A petition, an approval, a budget, the mode itself, and any
//! other choice put before the sovereign stay the sovereign's.

use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use theseus_crew::{NoSeat, Sender, talk};
use theseus_host::ledger::{Mode, ModeChangeId};
use theseus_lang::Phrase;

use super::{Aboard, Context, Flight, Voyage, block_on, text};
use crate::lock;
use crate::words::Wrong;

/// How long yolo stands before it acts on what was already there. Shift+Tab goes through yolo on
/// the way round to ask, and passing it sends nobody out.
pub(super) const PASSING: Duration = Duration::from_secs(2);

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
            self.tell(Err(e.with(|_, why| format!("yolo: {why}"))));
        }
    }

    /// Crews that may be out at once.
    pub(super) fn seats(&self) -> usize {
        self.orders.max.max(1)
    }

    /// Looks again when a crew is back, whoever sent it, for the offers that found no seat. By
    /// then yolo may be over.
    fn yolo_when_free(&self) {
        if self.offers_wait.swap(true, Ordering::SeqCst) {
            return;
        }
        let ctx = self.clone();
        thread::spawn(move || {
            let free = block_on(ctx.setup.fleet.free(ctx.seats()));
            ctx.offers_wait.store(false, Ordering::SeqCst);
            if free.is_ok() {
                ctx.yolo(false);
            }
        });
    }

    fn act_under(&self, order: ModeChangeId, crews: bool) -> Result<(), Wrong> {
        // It would start what no crew may take up yet.
        if self.shut() {
            self.keep_back(Voyage::Dispatch(Sender::Order(order)));
            return Ok(());
        }
        let ledger = self.ledger()?;
        if !ledger.in_force(order).map_err(text)? && self.orders.autonomy.order() == Some(order) {
            let how = Phrase::of(|l| l.mode.stopped_elsewhere);
            self.orders.autonomy.set(&self.setup.db, Mode::Pilot, how)?;
            self.tell(Ok::<_, Phrase>(Phrase::of(|l| l.helm.stopped_elsewhere)));
            return Ok(());
        }
        for task in ledger.covered_offers(order).map_err(text)? {
            // counted before it starts: this may be a thread that nothing else counts
            let _aboard = Aboard::new(&self.aboard);
            let seat = match self.setup.fleet.seat(task, self.seats()) {
                Ok(seat) => seat,
                Err(NoSeat::Taken) => continue,
                Err(NoSeat::Full) => {
                    self.yolo_when_free();
                    break;
                }
            };
            let model = self.orders.model.as_deref();
            match talk::start_by_order(&self.setup, &self.world, task, model, order) {
                Ok(_) => {
                    self.go_in(Voyage::Offer(task), Some(seat));
                }
                // started, put off, or the order ended, since the look above
                Err(_) if !ledger.covered_offers(order).map_err(text)?.contains(&task) => {}
                Err(e) if self.orders.autonomy.untold(task) => {
                    self.tell(Err(
                        Wrong::from(e).with(|lang, why| lang.helm.yolo_cannot(&task, &why))
                    ));
                }
                Err(_) => {}
            }
        }
        if crews && !ledger.ready_tasks().map_err(text)?.is_empty() {
            // a dispatcher that is out already goes on with them
            let out = matches!(*lock(&self.flight), Flight::Out(_));
            let said = self.go(Voyage::Dispatch(Sender::Order(order)));
            if !out {
                let said = Phrase::with(|lang| format!("yolo: {}", said.is(lang)));
                self.tell(Ok::<_, Wrong>(said));
            }
        }
        Ok(())
    }
}
