//! The changes to the World that wait for the sovereign, as the Deck lets them be read and
//! decided: which choices a proposal has, what each does, and where the diff is scrolled to.

use std::cell::Cell;

use ratatui::crossterm::event::KeyCode;
use theseus_canon::Change;
use theseus_ledger::{Base, Inscription, Proposal, ProposalId, Ref};

use crate::Reply;
use crate::app::{Choice, DeckKey, Prompt, Tui, View};
use crate::connect::Typed;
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
    /// The rejection that waits to be read once more, with its reason if there is one: it is
    /// final, so nothing is sent before it is picked again.
    pub no: Option<(ProposalId, String)>,
    /// Decided from this Deck: they stay as receipts until the Deck is left.
    pub decided: Vec<ProposalId>,
}

/// What can be done with a change to the World.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Pick {
    /// Going to where it is read, on the Deck.
    Open,
    Why,
    Approve,
    /// An approved one that did not reach the World.
    Again,
    Reject,
    /// The same, with the reason typed first.
    Because,
    /// The rejection as it was read back, and leaving the change as it is instead.
    Final,
    Keep,
    Talk,
}

pub(crate) fn change(p: &Proposal) -> Option<Change> {
    Change::from_fields(|name| p.change[name].as_str()).ok()
}

/// The words on a choice's button.
fn pick_word(pick: Pick) -> &'static str {
    match pick {
        Pick::Open => "Read it",
        Pick::Why => "Why",
        Pick::Approve => "Approve",
        Pick::Again => "Try again",
        Pick::Reject => "Reject",
        Pick::Because => "Say why not…",
        Pick::Final => "Reject it",
        Pick::Keep => "Keep it waiting",
        Pick::Talk => "Talk it over",
    }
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

    /// The rejection of `id` that was read back, and its reason.
    pub(crate) fn rejecting(&self, id: ProposalId) -> Option<&str> {
        let (of, why) = self.proposals.no.as_ref()?;
        (*of == id).then_some(why.as_str())
    }

    /// What can be picked about `p` where its card is. Nothing is decided before the change itself is on screen, so on a narrow one
    /// it is opened first.
    pub(crate) fn change_choices(&self, p: &Proposal) -> Vec<(Choice, String)> {
        let paged = self.proposals.page.get();
        if let Some(why) = self.rejecting(p.id) {
            let other = if why.is_empty() {
                "Say why not…"
            } else {
                "Change it"
            };
            return [
                (Pick::Final, pick_word(Pick::Final)),
                (Pick::Because, other),
                (Pick::Keep, pick_word(Pick::Keep)),
            ]
            .map(|(pick, word)| (Choice::Change(p.id, pick), word.to_owned()))
            .into();
        }
        let picks: &[Pick] = if self.writing(p.id) {
            &[Pick::Why, Pick::Talk]
        } else if paged && self.proposals.read != Some(p.id) {
            &[Pick::Open, Pick::Why, Pick::Talk]
        } else if p.decision.is_some() {
            &[Pick::Why, Pick::Again, Pick::Talk]
        } else {
            let all = &[
                Pick::Why,
                Pick::Approve,
                Pick::Reject,
                Pick::Because,
                Pick::Talk,
            ];
            // a page keeps its rows for the change; the card behind it has the talk
            &all[..if paged { 4 } else { 5 }]
        };
        (picks.iter())
            .filter(|pick| **pick != Pick::Approve || !p.baseless())
            .map(|pick| (Choice::Change(p.id, *pick), pick_word(*pick).to_owned()))
            .collect()
    }

    pub(crate) fn pick_change(&mut self, id: ProposalId, pick: Pick) {
        let word = match pick {
            Pick::Open => return self.show_change(id),
            Pick::Why => return self.read_why(Cite::Ref(Ref::Proposal(id))),
            Pick::Talk => return self.ask(Prompt::DiscussChange(id), None),
            Pick::Because => {
                self.keep_waiting();
                return self.ask(Prompt::Reject(id), None);
            }
            Pick::Reject => return self.read_back(id, String::new()),
            Pick::Keep => {
                self.keep_waiting();
                return;
            }
            Pick::Final => {
                let why = self.rejecting(id).unwrap_or_default();
                format!("reject {why}").trim_end().to_owned()
            }
            Pick::Approve => "approve".to_owned(),
            Pick::Again => "try again".to_owned(),
        };
        self.decide_change(id, &word);
    }

    /// The change itself: beside its card, or on a page where there is no room for that.
    fn show_change(&mut self, id: ProposalId) {
        self.go(View::Deck);
        self.deck_to(DeckKey::Proposal(id));
        self.proposals.read = Some(id);
        self.answer = None;
    }

    /// The reason typed for a rejection goes on the change's card, to be read once more. It stays
    /// a draft until the rejection is sent, so it is never lost.
    pub(crate) fn reject_because(&mut self, id: ProposalId, why: &str) {
        self.console.line = Typed::default();
        self.talk_again();
        self.drafts.insert(Prompt::Reject(id), why.to_owned());
        if self.view != View::Deck {
            self.go(View::Deck);
        }
        self.deck_to(DeckKey::Proposal(id));
        self.read_back(id, why.to_owned());
    }

    fn read_back(&mut self, id: ProposalId, why: String) {
        self.proposals.no = Some((id, why));
        self.answer = None;
    }

    /// The rejection that was read back is not sent, and its reason stays a draft. `false`: there
    /// was none.
    pub(crate) fn keep_waiting(&mut self) -> bool {
        self.answer = self.answer.filter(|_| self.proposals.no.is_none());
        self.proposals.no.take().is_some()
    }

    /// Sends the sovereign's decision.
    fn decide_change(&mut self, id: ProposalId, words: &str) {
        let stood = self.decision_of(id);
        // what goes out now is no draft that comes back to the box
        let reason = self.drafts.remove(&Prompt::Reject(id));
        let reply = self.bridge.decide_proposal(id, words);
        self.notice = match &reply {
            Ok(said) if said.is_empty() => None,
            Ok(said) => Some((said.clone(), false)),
            Err(why) => Some((format!("✗ {why}"), true)),
        };
        let ok = reply.is_ok();
        self.hear(reply);
        self.refresh();
        // an approval may stand although the change did not reach the World
        let sent = ok || self.decision_of(id) != stood;
        if sent {
            self.decided(id);
        } else if let Some(reason) = reason {
            self.drafts.insert(Prompt::Reject(id), reason);
        }
    }

    /// A key on a change while none of its choices is picked.
    pub(crate) fn proposal_key(&mut self, id: ProposalId, code: KeyCode) {
        let open = self.proposals.read == Some(id);
        match code {
            KeyCode::Enter if self.rejecting(id).is_some() => {
                self.notice = Some(("pick with ← → first".into(), false));
            }
            KeyCode::Enter if open => self.read_why(Cite::Ref(Ref::Proposal(id))),
            KeyCode::Enter => self.show_change(id),
            KeyCode::PageDown if self.proposals.page.get() && !open => self.show_change(id),
            code => self.scroll_proposal(code),
        }
    }

    /// Back from a change that is read to the cards. `false`: none was, or there is nothing else
    /// to go to on a screen that has it beside them.
    pub(crate) fn close_proposal(&mut self) -> bool {
        self.proposals.scroll = 0;
        self.proposals.read.take().is_some()
            && (self.proposals.page.get() || self.deck_rows().len() > 1)
    }

    pub(crate) fn scroll_proposal(&mut self, code: KeyCode) {
        let (rows, height) = self.proposals.rows.get();
        let last = rows.saturating_sub(height);
        let page = height.saturating_sub(2).max(1);
        let at = self.proposals.scroll.min(last);
        self.proposals.scroll = match code {
            KeyCode::Up => at.saturating_sub(1),
            KeyCode::Down => (at + 1).min(last),
            KeyCode::PageUp => at.saturating_sub(page),
            KeyCode::PageDown => (at + page).min(last),
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => at,
        };
    }

    /// Where `id` stands, to tell whether an answer the engine complained about changed that.
    pub(crate) fn decision_of(&self, id: ProposalId) -> Option<(bool, Option<Inscription>)> {
        let p = self.proposal(id)?;
        let on_its_way = p.inscription.as_ref().map(|(i, _)| i.clone());
        Some((p.decision.is_some(), on_its_way))
    }

    /// After a decision went out: a proposal that has ended leaves a receipt, one that is not in
    /// the World yet stays under the cursor.
    pub(crate) fn decided(&mut self, id: ProposalId) {
        self.answer = None;
        self.proposals.scroll = 0;
        self.proposals.read = None;
        self.proposals.no = None;
        // one that is being written gets its receipt when it is there
        self.proposals.decided.retain(|d| *d != id);
        self.proposals.decided.push(id);
        if self.proposal(id).is_none() {
            self.deck = None;
        }
    }

    /// `/proposals`: the first change that waits, or the one named; one that is decided, where the
    /// logbook tells of it.
    pub(crate) fn open_proposal(&mut self, which: &str) -> Reply {
        self.refresh();
        let id = match which.strip_prefix("proposal/").map(str::parse) {
            Some(Ok(n)) => ProposalId(n),
            _ if !which.is_empty() => {
                return Err("/proposals opens the first; name another as proposal/3".into());
            }
            _ => match self.change_shown() {
                Some(p) => p.id,
                None => return Ok("No changes are waiting for you.".into()),
            },
        };
        if self.proposal(id).is_some() {
            self.show_change(id);
        } else {
            self.why_proposal(id)?;
        }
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
            return Err(format!("there is no {id}"));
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
