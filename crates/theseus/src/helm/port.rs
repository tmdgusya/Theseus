//! Work that a dream keeps in port (`spec/Dreaming.tla` `Pick`). What the sovereign started is
//! not refused: it waits, the dream begins at once, and the work starts by itself when that is
//! over. Yolo decides nothing meanwhile, so that leaving it leaves plain offers behind.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::thread;

use theseus_crew::{DispatchOptions, Tally, port_opens};
use theseus_host::ledger::{Ledger, ModeChangeId, TaskId, TaskStatus};
use theseus_tui::{Ashore, Reply};

use super::{Context, Helm, Keeping, Sender, block_on, crews::names, text};
use crate::{lock, words};

/// When work starts that a dream keeps in port.
pub(super) const AFTER: &str = "after I look back over the finished work";

impl Context {
    /// No crew may leave now: a dream is due first.
    pub(super) fn shut(&self) -> bool {
        self.setup.harbor.as_ref().is_some_and(|h| h.shut())
    }

    pub(super) fn waiting(&self) -> Vec<TaskId> {
        let harbor = self.setup.harbor.as_ref();
        harbor.map_or_else(Vec::new, |h| h.waiting())
    }

    /// See [`theseus_tui::Bridge::ashore`].
    pub(super) fn ashore(&self) -> BTreeMap<TaskId, Ashore> {
        let refused = lock(&self.refused);
        let refused = refused
            .iter()
            .map(|(t, why)| (*t, Ashore::Refused(why.clone())));
        let waiting = self.waiting().into_iter().map(|t| (t, Ashore::Dream));
        refused.chain(waiting).collect()
    }

    /// `task` could not `go`, and why: said, and kept for its card.
    pub(super) fn refuse(&self, task: TaskId, go: &str, why: impl std::fmt::Display) -> String {
        lock(&self.refused).insert(task, format!("it could not {go}: {why}"));
        format!("{} could not {go}: {why}", self.named(task))
    }

    /// Waits with `work` until the port opens. `false`: everything was stopped, or the standing
    /// order it goes out under ended.
    fn opens(&self, work: &[TaskId], order: Option<ModeChangeId>) -> Result<bool, String> {
        let fleet = &self.setup.fleet;
        let halts = fleet.halts();
        let still = || {
            fleet.halts() == halts && order.is_none_or(|o| self.orders.autonomy.order() == Some(o))
        };
        block_on(port_opens(&self.setup, work, still))
    }

    /// Sends crews to the ready work; what a dream keeps in port goes out when it is over.
    pub(super) fn dispatch(&self, sender: Sender, options: &DispatchOptions) -> Reply {
        let mut tried = false;
        loop {
            let mut tally = match sender {
                Sender::Word => block_on(theseus_crew::dispatch(&self.setup, options)),
                _ => block_on(theseus_crew::dispatch_ours(&self.setup, options)),
            }?
            .map_err(text)?;
            let ashore: BTreeSet<TaskId> = tally.ashore.iter().map(|(t, _)| *t).collect();
            // A dream may have ended since: then once more, and no waiting.
            let shut = self.shut();
            let again = !ashore.is_empty() && (shut || !tried);
            tried = !shut;
            if !again {
                return self.told(sender, &tally);
            }
            tally.ashore.clear();
            let ashore: Vec<TaskId> = ashore.into_iter().collect();
            if !quiet(&tally) {
                self.tell(words::dispatched(&self.ledger()?, &tally));
            }
            if shut {
                self.tell(Ok(self.later(&ashore)?));
            }
            if !self.opens(&ashore, options.standing)? {
                return Ok(String::new());
            }
        }
    }

    fn told(&self, sender: Sender, tally: &Tally) -> Reply {
        // nobody asked, so there is nothing to say
        if quiet(tally) && matches!(sender, Sender::Order(_)) {
            return Ok(String::new());
        }
        words::dispatched(&self.ledger()?, tally)
    }

    /// When `work` starts.
    pub(super) fn later(&self, work: &[TaskId]) -> Result<String, String> {
        let starts = if work.len() == 1 { "starts" } else { "start" };
        Ok(format!(
            "{} {starts} {AFTER}.",
            names(&self.ledger()?, work)
        ))
    }

    /// Yolo while no crew may leave: it calls the dream, and looks again when that is over. By
    /// then yolo may be over too.
    pub(super) fn yolo_after_the_dream(&self, order: ModeChangeId) -> Result<(), String> {
        let ledger = self.ledger()?;
        let ready = ledger.ready_tasks().map_err(text)?;
        let mut work = ledger.covered_offers(order).map_err(text)?;
        work.extend(&ready);
        if work.is_empty() || self.yolo_waits.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        // an offer says so on its card
        if !ready.is_empty() {
            self.tell(Ok(format!("yolo: {}", self.later(&ready)?)));
        }
        let ctx = self.clone();
        thread::spawn(move || {
            let open = ctx.opens(&work, Some(order));
            ctx.yolo_waits.store(false, Ordering::SeqCst);
            match open {
                Ok(true) => ctx.yolo(true),
                Ok(false) => {}
                Err(e) => ctx.tell(Err(format!("yolo: {e}"))),
            }
        });
        Ok(())
    }
}

fn quiet(tally: &Tally) -> bool {
    tally.decided.is_empty()
        && tally.sailed.is_empty()
        && tally.ashore.is_empty()
        && tally.failures.is_empty()
}

/// Yolo started `task`, not the sovereign.
fn by_order(ledger: &Ledger, task: TaskId) -> Result<bool, String> {
    let sent = ledger.dispatches(task).map_err(text)?;
    let started = ledger.started(task).map_err(text)?;
    Ok(started.is_some_and(|s| s.standing.is_some())
        || sent.last().is_some_and(|d| d.standing.is_some()))
}

impl Helm {
    /// The Tasks that were started and wait in port.
    pub(super) fn started_waiting(&self) -> Result<Vec<TaskId>, String> {
        let waiting = self.ctx.waiting();
        if waiting.is_empty() {
            return Ok(waiting);
        }
        let ledger = self.ctx.ledger()?;
        let active = |t: &TaskId| {
            ledger
                .task(*t)
                .is_ok_and(|t| t.status == TaskStatus::Active)
        };
        Ok(waiting.into_iter().filter(active).collect())
    }

    /// Yolo is left: what it started and still waits in port does not start. Says so.
    pub(super) fn call_back(&self) -> Result<String, String> {
        let mut back = Vec::new();
        for task in self.started_waiting()? {
            if by_order(&self.ctx.ledger()?, task)? && self.stop(task).is_ok() {
                back.push(task);
            }
        }
        if back.is_empty() {
            return Ok(String::new());
        }
        let does = if back.len() == 1 { "does" } else { "do" };
        let names = names(&self.ctx.ledger()?, &back);
        Ok(format!(" · {names} {does} not start"))
    }

    /// The sovereign is at the helm again: the dream their work waited for is over, or nothing
    /// waits for it any more, and they were here meanwhile.
    pub(super) fn helm_back(&self) {
        if let Some((_, Keeping::Here(kept))) = &self.keeper
            && kept.handle.helm_back()
            && self.presence.last.elapsed() < super::AWAY
        {
            kept.handle.user_arrived();
        }
    }
}
