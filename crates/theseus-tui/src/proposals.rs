//! The changes to the World that wait for the sovereign, as the Deck lets them be read and
//! decided: which choices a proposal has, what each does, and where the diff is scrolled to.

use std::cell::Cell;

use ratatui::crossterm::event::KeyCode;
use theseus_canon::Change;
use theseus_ledger::{Base, Inscription, Proposal, ProposalId, Ref};

use crate::Reply;
use crate::app::{DeckKey, Prompt, Tui, View};
use crate::reader::Cite;

#[derive(Default)]
pub(crate) struct ProposalSel {
    /// The proposal read on a page of its own, on a screen too narrow for a pane beside the cards.
    pub read: Option<ProposalId>,
    /// The first row of its pane on screen.
    pub scroll: usize,
    /// How many rows the last frame had of it, and how many it had room for.
    pub rows: Cell<(usize, usize)>,
    /// The last frame had no room beside the cards, so what is read takes the whole view.
    pub page: Cell<bool>,
    /// Decided from this Deck: they stay as receipts until the Deck is left.
    pub decided: Vec<ProposalId>,
}

/// What can be done with `p`. The first only shows why it was proposed, so a stray Enter decides
/// nothing.
pub(crate) fn choices(p: &Proposal) -> &'static [&'static str] {
    if p.decision.is_some() {
        &["why", "try again", "talk it over"]
    } else if p.baseless() {
        &["why", "reject", "talk it over"]
    } else {
        &["why", "approve", "reject", "talk it over"]
    }
}

pub(crate) fn change(p: &Proposal) -> Option<Change> {
    Change::from_fields(|name| p.change[name].as_str()).ok()
}

impl Tui {
    pub(crate) fn proposal(&self, id: ProposalId) -> Option<&Proposal> {
        self.snap.proposals.iter().find(|p| p.id == id)
    }

    /// The target no longer reads as it did when the change was made: approving it is refused.
    pub(crate) fn is_stale(&self, p: &Proposal) -> bool {
        let now = self.bundle.markdown(&p.target);
        match &p.base {
            Base::Text(text) => now != Some(text),
            Base::Unknown if p.op() != "create" => false,
            Base::Absent | Base::Unknown => now.is_some(),
        }
    }

    pub(crate) fn proposal_key(&mut self, id: ProposalId, code: KeyCode) {
        let Some(p) = self.proposal(id) else { return };
        let choices = choices(p);
        match code {
            KeyCode::Left => self.answer = self.answer.saturating_sub(1),
            KeyCode::Right => self.answer = (self.answer + 1).min(choices.len() - 1),
            KeyCode::Enter => match choices[self.answer.min(choices.len() - 1)] {
                "why" => self.read_why(Cite::Ref(Ref::Proposal(id))),
                "talk it over" => self.ask(Prompt::TalkOver(id), None),
                word => {
                    // The box says what was picked, whatever was set aside before. Only a reason
                    // for the same rejection comes back.
                    let prompt = Prompt::Decide(id);
                    let reason = word == "reject"
                        && (self.drafts.get(&prompt)).is_some_and(|d| d.starts_with("reject "));
                    let start = if word == "reject" { "reject " } else { word };
                    self.ask(prompt, (!reason).then_some(start));
                }
            },
            KeyCode::PageDown if self.proposals.page.get() && self.proposals.read != Some(id) => {
                self.proposals.read = Some(id);
                self.proposals.scroll = 0;
            }
            code => self.scroll_proposal(code),
        }
    }

    /// Back from a change read on a page of its own to the cards. `false`: none was.
    pub(crate) fn close_proposal(&mut self) -> bool {
        self.proposals.read.take().is_some() && self.proposals.page.get()
    }

    pub(crate) fn scroll_proposal(&mut self, code: KeyCode) {
        let (rows, height) = self.proposals.rows.get();
        let last = rows.saturating_sub(height);
        let page = height.saturating_sub(2).max(1);
        let at = self.proposals.scroll.min(last);
        self.proposals.scroll = match code {
            KeyCode::PageUp => at.saturating_sub(page),
            KeyCode::PageDown => (at + page).min(last),
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => at,
        };
    }

    /// Where `id` stands, to tell whether an answer the engine complained about changed that.
    pub(crate) fn standing(&self, id: ProposalId) -> Option<(bool, Option<Inscription>)> {
        let p = self.proposal(id)?;
        let on_its_way = p.inscription.as_ref().map(|(i, _)| i.clone());
        Some((p.decision.is_some(), on_its_way))
    }

    /// After a decision went out: a proposal that has ended leaves a receipt, one that did not
    /// reach the World stays under the cursor.
    pub(crate) fn decided(&mut self, id: ProposalId) {
        self.answer = 0;
        self.proposals.scroll = 0;
        self.proposals.read = None;
        if self.proposal(id).is_none() {
            self.proposals.decided.push(id);
            self.deck = None;
        }
    }

    /// `/proposals`: the first change that waits.
    pub(crate) fn first_proposal(&mut self) -> Reply {
        self.refresh();
        let Some(id) = self.snap.proposals.first().map(|p| p.id) else {
            return Ok("No changes to the World are waiting for you.".into());
        };
        self.view = View::Deck;
        self.deck_to(DeckKey::Proposal(id));
        Ok(String::new())
    }

    /// `/why proposal/N`: one that waits, its why over its card on the Deck; one that is
    /// decided, at the line of the logbook that says so.
    pub(crate) fn why_proposal(&mut self, id: ProposalId) -> Result<(), String> {
        if self.proposal(id).is_some() {
            self.view = View::Deck;
            self.deck_to(DeckKey::Proposal(id));
            self.read_why(Cite::Ref(Ref::Proposal(id)));
            return Ok(());
        }
        let known = |conn| theseus_ledger::proposal(conn, id).ok().flatten();
        if self.reader.conn().and_then(known).is_none() {
            return Err(format!("{id} is not in the ledger"));
        }
        let cite = Cite::Ref(Ref::Proposal(id));
        let line = self.snap.log.iter().rev().find_map(|e| {
            let k = e.cites.iter().position(|c| *c == cite)?;
            Some((e.id, k))
        });
        let (entry, k) =
            line.ok_or_else(|| format!("{id} is decided, but no line of the log says so yet"))?;
        self.show_entry(entry, k);
        Ok(())
    }
}
