//! What the bridge writes into the World: a change the sovereign decided, a goal, a sealed day.
//! Each ends in a commit, and a commit runs the hooks of the user's repository, which may take
//! minutes. So it happens on a thread of its own, and its end comes back as news.

use std::thread;
use std::time::Duration;

use theseus_host::GoalStep;
use theseus_host::canon::History;
use theseus_host::ledger::{Hold, OfferId, PickedPage};
use theseus_tui::Reply;

use super::{Aboard, Context, Said, text};
use crate::logbook;
use crate::proposals::Decided;

/// How long one of these waits for another to be done writing: longer than one commit may take.
pub(super) const WRITING: Duration = Duration::from_secs(660);

/// Something that is not about a proposal.
pub(super) enum Writing {
    Goal(String),
    /// A goal's page, and what was decided about it.
    Step(String, GoalStep),
    /// The rule the sovereign picked on this card holds from now on.
    Keep(OfferId),
    /// What the sovereign picked about pages that say a rule they did not decide.
    Pages(Vec<PickedPage>),
    /// The rule of this page holds no more.
    Forget(String),
    /// `None`: the newest day in the logbook.
    Seal(Option<String>),
}

impl Writing {
    /// The writing `said` asks for, once there is a World to write in.
    pub(super) fn of(said: &Said<'_>) -> Option<Writing> {
        match said {
            Said::SetGoal(words) => Some(Writing::Goal((*words).to_owned())),
            Said::Step(step, id) => Some(Writing::Step((*id).to_owned(), *step)),
            Said::Forget(id) => Some(Writing::Forget((*id).to_owned())),
            Said::Seal(date) => Some(Writing::Seal(date.map(str::to_owned))),
            _ => None,
        }
    }
}

impl Context {
    /// Runs `work` on a thread that quitting counts among what is still under way.
    fn apart(&self, work: impl FnOnce(&Context) + Send + 'static) {
        let ctx = self.clone();
        let aboard = Aboard::new(&self.aboard);
        thread::spawn(move || {
            let _aboard = aboard;
            work(&ctx);
        });
    }

    /// Does what follows from a decision about a change. Says where that stands now.
    pub(super) fn carry_out(&self, decided: Decided) -> String {
        let now = decided.stands();
        let said = now.clone();
        self.apart(move |ctx| {
            let end = ctx.scribe().end(decided);
            // what is said already is not said twice
            if end.as_ref() != Ok(&said) {
                ctx.tell(end);
            }
        });
        now
    }

    fn settle_page(&self, picked: &PickedPage) -> Reply {
        let _hold = Hold::take(&self.setup.db, &picked.id)
            .map_err(text)?
            .map_err(|who| format!("{who} is at it already"))?;
        self.scribe().settle_page(picked)
    }

    /// Writes `writing`. What comes of it is told on the card it was picked on, or in the talk.
    pub(super) fn write(&self, writing: Writing, card: Option<(OfferId, Hold)>) -> String {
        self.apart(move |ctx| {
            let came = match writing {
                Writing::Goal(words) => ctx.scribe().goal(&words),
                Writing::Step(id, step) => ctx.scribe().step(&id, step),
                Writing::Keep(offer) => ctx.scribe().keep(offer),
                Writing::Forget(id) => ctx.scribe().forget(&id),
                Writing::Pages(picked) => {
                    let mut came: Vec<_> = picked.iter().map(|p| ctx.settle_page(p)).collect();
                    // the same is said once
                    came.dedup();
                    return came.into_iter().for_each(|c| ctx.tell(c));
                }
                Writing::Seal(date) => ctx.seal(date),
            };
            let Some((offer, hold)) = card else {
                return ctx.tell(came);
            };
            let told = ctx
                .ledger()
                .and_then(|l| l.act_came(offer, &came).map_err(text));
            if let Err(e) = told {
                ctx.tell(came);
                ctx.tell(Err(format!("{offer} does not say so: {e}")));
            }
            drop(hold);
        });
        "I am writing it into the World.".into()
    }

    /// The day `/log seal` is about: `date`, or the newest in the logbook.
    pub(super) fn day(&self, date: Option<String>) -> Result<String, String> {
        let entries = self.ledger()?.logbook(None).map_err(text)?;
        let day = date
            .or_else(|| Some(entries.last()?.at.get(..10)?.to_owned()))
            .ok_or("nothing is written down yet, so there is no day to close")?;
        if History::new(&self.world).head().is_none() {
            return Err("a closed day is kept in git, and this project is not in git yet; `git init` in its folder starts that".into());
        }
        Ok(day)
    }

    fn seal(&self, date: Option<String>) -> Reply {
        logbook::seal(&self.ledger()?, &self.world, &self.day(date)?).map_err(text)
    }
}
