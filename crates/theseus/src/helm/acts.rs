//! What Theseus offers to do on the bridge, once the sovereign picks it (`spec/ConversationActs.tla`).
//! A choice goes on record, is carried out as if its command had been typed, and what came of it
//! goes on record too. This is the only way an offered act takes effect, and only a key press of
//! the sovereign's comes here.

use std::sync::Arc;

use theseus_crew::Standing;
use theseus_dream::{Order as DreamOrder, Store};
use theseus_genesis::{Rules, Store as Goals};
use theseus_host::canon::Bundle;
use theseus_host::ledger::{Hold, Mode, OfferId, TaskId, TaskStatus};
use theseus_host::quote;
use theseus_host::shield::{Shield, State};
use theseus_improve::Store as Improvements;
use theseus_lang::Phrase;
use theseus_tui::{Bridge, Reply};

use super::crews::Ask;
use super::writing::Writing;
use super::{Context, Helm, Said, text};
use crate::proposals::no_step;

/// `Bridge::choose`. One that makes no sense any more is refused, and nothing is recorded.
pub(super) fn choose(helm: &mut Helm, offer: OfferId, option: Option<usize>) -> Reply {
    let ledger = helm.ctx.ledger()?;
    let Some(n) = option else {
        helm.heard();
        ledger.choose_act(offer, None).map_err(text)?;
        return Ok(Phrase::default());
    };
    let card = ledger.act_offer(offer).map_err(text)?;
    let picked = card.options.get(n);
    let picked = picked.ok_or_else(|| Phrase::of(|l| l.acts.not_on_card))?;
    let line = &picked.line;
    if let Some(why) = helm.moot(line) {
        return Err(why);
    }
    if picked.tells.is_some() {
        // The pick, the word and what came of it are one commit (`spec/PassedOn.tla`), and the
        // card shows what came of it.
        helm.heard();
        let told = Phrase::of(|l| l.helm.told);
        let _ = ledger.pass_on(offer, n, &told).map_err(text)?;
        return Ok(Phrase::default());
    }
    // Nothing is written before there is a World: a goal is then the first one, and talked over.
    let ready = helm.elsewhere().is_none()
        && !helm.is_blank()
        && helm.genesis().is_none_or(|g| g.is_over());
    let writing = match picked.keeps {
        Some(_) => Some(Writing::Keep(offer)),
        None => Writing::of(&Said::parse(line)),
    };
    if let Some(writing) = writing.filter(|_| ready) {
        // Whoever looks at the card sees by this that it is under way.
        let hold = Hold::take(&helm.ctx.setup.db, &offer)
            .map_err(text)?
            .map_err(|who| Phrase::of(|l| l.acts.at_it(&who)))?;
        ledger.choose_act(offer, Some(n)).map_err(text)?;
        helm.heard();
        helm.ctx.write(writing, Some((offer, hold)));
        return Ok(Phrase::default());
    }
    ledger.choose_act(offer, Some(n)).map_err(text)?;
    let mut came = match Said::parse(line) {
        Said::Begin(goal) => helm
            .begin(goal, Some(offer.0))
            .map(|_| Phrase::of(|l| l.acts.questions_next)),
        Said::Tell(task, words) => {
            let spoken = ledger.spoken(card.conversation).map_err(text)?;
            helm.heard();
            let pasted = quote::pasted_in(&spoken, words);
            helm.ctx.tell_by_line(task, words, &pasted)
        }
        _ => helm.submit(line),
    };
    let sends = matches!(
        Said::parse(line),
        Said::Decide(..) | Said::Parts(_) | Said::Goal(_) | Said::Crews(Ask::Again(_))
    );
    if came.as_ref().is_ok_and(Phrase::is_empty) && sends {
        came = Ok(Phrase::of(|l| l.acts.crew_on_it));
    }
    // The card shows what came of it, so it is not said a second time.
    ledger.act_came(offer, &came).map_err(text)?;
    Ok(Phrase::default())
}

impl Context {
    /// Whether Theseus dreams while the sovereign is away; `None` when that is not known.
    fn dreams(&self) -> Option<bool> {
        Store::open(&self.setup.db)
            .and_then(|s| s.off())
            .ok()
            .map(|off| !off)
    }

    /// Why a command makes no sense now, in words for its card: it is so already, or what it is
    /// about is over. `None`: it can be done, or only trying tells.
    pub(super) fn moot(&self, said: &Said<'_>) -> Option<Phrase> {
        match said {
            Said::Dream(Some(DreamOrder::Off)) if self.dreams() == Some(false) => {
                Some(Phrase::of(|l| l.acts.off_already))
            }
            Said::Dream(Some(DreamOrder::On)) if self.dreams() == Some(true) => {
                Some(Phrase::of(|l| l.acts.on_already))
            }
            Said::Autonomy(Some(mode)) if self.orders.autonomy.mode() == *mode => {
                Some(Phrase::of(|l| l.crews.so_already))
            }
            Said::Panel(Some(shown)) if self.orders.panel.is_shown() == *shown => {
                Some(Phrase::of(|l| l.crews.so_already))
            }
            // one that is on and cannot be had is worth another try
            Said::Shield(Some(on)) => {
                let shield = Shield::ours();
                let same = match shield.wanted() {
                    true => *on && !matches!(shield.state(), State::Down(_)),
                    false => !on,
                };
                same.then(|| Phrase::of(|l| l.crews.so_already))
            }
            Said::Improve(Some(mode)) => {
                let now = Improvements::open(&self.setup.db).and_then(|s| s.hull_mode());
                (now.ok() == Some(*mode)).then(|| Phrase::of(|l| l.crews.so_already))
            }
            Said::Dispatch => {
                let ledger = self.ledger().ok()?;
                let offered = |t: Option<TaskId>| {
                    t.is_some_and(|p| ledger.is_conversation(p).unwrap_or(false))
                };
                let sent = |t: TaskId| ledger.dispatches(t).is_ok_and(|d| !d.is_empty());
                let proposed = ledger.tasks(TaskStatus::Proposed).ok()?;
                let active = ledger.tasks(TaskStatus::Active).ok()?;
                let some = proposed.iter().any(|t| !offered(t.parent))
                    // one that was cut off is taken up again
                    || active.iter().any(|t| sent(t.id));
                (!some).then(|| Phrase::of(|l| l.acts.none_ready))
            }
            Said::Parts(parts) => self.parts_moot(parts),
            Said::Tell(task, _) => {
                let takes = self.ledger().ok()?.takes_words(*task).ok()?;
                (!takes).then(|| Phrase::of(|l| l.acts.nobody_works))
            }
            Said::Decide(task, true) => {
                let ledger = self.ledger().ok()?;
                let task = ledger.task(*task).ok()?;
                match task.status {
                    TaskStatus::Proposed if self.is_part(task.id).ok()? => {
                        self.parts_moot(&[task.id])
                    }
                    TaskStatus::Proposed => {
                        let before = task.after.iter().filter_map(|t| ledger.task(*t).ok());
                        let mut before = before.filter(|t| t.status != TaskStatus::Done);
                        let first = before.next()?;
                        Some(Phrase::of(|l| l.acts.comes_after(&first.title)))
                    }
                    TaskStatus::Active => Some(Phrase::of(|l| l.acts.has_started)),
                    TaskStatus::Replaced => Some(Phrase::of(|l| l.crews.newer_card)),
                    _ => Some(Phrase::of(|l| l.crews.is_over)),
                }
            }
            Said::Step(step, id) => {
                let world = Bundle::load(&self.world).ok()?;
                no_step(&world, id, *step)
            }
            Said::Crews(ask) => self.crews_moot(ask),
            Said::Begin(_) => {
                let goal = Goals::open(&self.setup.db).and_then(|s| s.load());
                let begun = goal.is_ok_and(|g| g.is_some());
                (begun || !theseus_genesis::Ship::is_blank(&self.world))
                    .then(|| Phrase::of(|l| l.acts.has_first_goal))
                    .or_else(|| theseus_genesis::place::berth(&self.world).err())
            }
            Said::Answer(petition, _) => {
                let asked = self.ledger().ok()?.petition(*petition).ok()?;
                (asked.answer.is_some()).then(|| Phrase::of(|l| l.acts.is_answered))
            }
            Said::Forget(id) => {
                let world = Bundle::load(&self.world).ok()?;
                let rules = Rules::read(self.ledger().ok()?.reading(), &world).ok()?;
                rules
                    .get(id)
                    .is_none()
                    .then(|| Phrase::of(|l| l.acts.no_longer_holds))
            }
            Said::Back(Some(talk)) => (self.ledger().ok()?.conversation().ok()? == Some(*talk))
                .then(|| Phrase::of(|l| l.acts.in_it_now)),
            Said::Seal(None) => self
                .ledger()
                .ok()?
                .logbook(None)
                .ok()?
                .is_empty()
                .then(|| Phrase::of(|l| l.acts.empty_logbook)),
            _ => None,
        }
    }

    /// How the ship is set, for the brief of an answer.
    pub(super) fn standing(&self) -> Standing {
        let ctx = self.clone();
        Arc::new(move || {
            let mut out = vec![
                match ctx.orders.autonomy.mode() {
                    Mode::Ask => "work you offer waits for their pick, and so does each part of a plan; /dispatch asks before each ready task (mode ask)",
                    Mode::Pilot => {
                        "work you offer waits for their pick; the parts of a started plan for the same goal follow by themselves, other parts wait for a pick; /dispatch sends ready tasks, and asks about those outside an agreed goal (mode pilot)"
                    }
                    Mode::Auto => {
                        "work you offer waits for their pick; the parts of a started plan for the same goal follow by themselves, other parts wait for a pick; /dispatch sends all ready tasks without asking, and Theseus sets goals for them itself (mode auto)"
                    }
                    Mode::Yolo => {
                        "ready tasks go to a crew without asking, and a task Theseus offers now starts by itself (mode yolo), but not when it brings back work they stopped: that waits for their pick, and so does a card with an action"
                    }
                }
                .to_owned(),
            ];
            if let Some(on) = ctx.dreams() {
                out.push(format!(
                    "looking back over finished work while the user is away (dreaming) is {}",
                    if on { "on" } else { "off" }
                ));
            }
            match Shield::ours().settle() {
                State::Off => {}
                State::Down(why) => out.push(format!(
                    "the user has the shield on, which keeps crews from Theseus's own files, but it cannot be had here, so commands run without it: {}", why.said().en()
                )),
                State::Up | State::Trying => out.push(
                    "the commands of crews cannot change Theseus's own records, settings or program, nor read the sign-ins (the shield is on); all else they can do as the user can".into(),
                ),
            }
            out.extend(theseus_host::bridge::spoken(ctx.setup.speaks.now()));
            out
        })
    }

    /// `/back`: the conversation named, or the one before this.
    pub(super) fn back(&self, to: Option<TaskId>) -> Reply {
        let ledger = self.ledger()?;
        let earlier = ledger.earlier_conversations().map_err(text)?;
        let to = match to {
            Some(to) => to,
            None => {
                earlier
                    .first()
                    .ok_or_else(|| Phrase::of(|l| l.acts.no_earlier))?
                    .conversation
            }
        };
        ledger.reopen_conversation(to).map_err(text)?;
        Ok(Phrase::default())
    }
}
