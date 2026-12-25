//! Pages that say a rule the sovereign did not decide, and the cards that ask about them. Work is
//! held to what they picked, by the ledger (Canon.tla `HeldTo`); nothing here changes that before
//! they pick.

use theseus_genesis::{HeldRule, Loose, Rules, Stands};
use theseus_ledger::{ProposalId, RulePick, RuleWords, Seen};

use crate::app::{Choice, Tui};
use rusqlite::Connection;
use theseus_canon::Bundle;

/// How the pages stand to the ledger.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Weighed {
    pub rules: Rules,
    /// Those they were not asked about yet, or not since the page changed ([`Rules::unasked`]).
    loose: Vec<Loose>,
    otherwise: Vec<HeldRule>,
}

impl Weighed {
    /// Compares the pages with the ledger. `None`: it cannot be read now.
    pub fn read(conn: &Connection, world: &Bundle) -> Option<Weighed> {
        let rules = Rules::read(conn, world).ok()?;
        let (loose, otherwise) = rules.unasked(conn).ok()?;
        let (loose, otherwise) = (loose.into_iter().cloned(), otherwise.into_iter().cloned());
        Some(Weighed {
            loose: loose.collect(),
            otherwise: otherwise.collect(),
            rules,
        })
    }
}

#[derive(Default)]
pub(crate) struct Kept {
    pub weighed: Weighed,
    /// The rules nobody picked here that they were not asked about yet.
    pub loose: Vec<Loose>,
    /// Those whose page reads otherwise than they decided, and that they were not asked about.
    pub otherwise: Vec<HeldRule>,
    /// The branch that a pick about one is committed to.
    pub branch: Option<String>,
    /// Picked on this screen, and being carried out.
    sent: Vec<Seen>,
    /// The look that shows what became of those.
    told: Option<u64>,
}

/// What can be picked on such a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnPage {
    Hold,
    Restore,
    Drop,
    Leave,
}

/// The buttons of the card about one rule whose page was changed.
pub(crate) fn choices_of(rule: &HeldRule) -> Vec<(Choice, &'static str)> {
    let picks: &[(OnPage, &str)] = match &rule.page {
        Stands::Otherwise(Some(_)) => &[
            (OnPage::Restore, "Put mine back"),
            (OnPage::Hold, "Take the new words"),
            (OnPage::Leave, "Leave the page"),
        ],
        _ => &[
            (OnPage::Restore, "Put it back"),
            (OnPage::Drop, "Drop the rule"),
            (OnPage::Leave, "Leave the page"),
        ],
    };
    let of = Some(rule.decided);
    (picks.iter())
        .map(|(pick, word)| (Choice::Rule(of, *pick), *word))
        .collect()
}

/// The one that changes nothing stands first: the arrows go there, and somebody else wrote these.
pub(crate) const LOOSE: [(Choice, &str); 2] = [
    (Choice::Rule(None, OnPage::Leave), "Leave it out"),
    (Choice::Rule(None, OnPage::Hold), "Hold work to it"),
];

impl Tui {
    /// The pages were compared with the ledger again, or what was picked came to its end.
    pub(crate) fn weigh_rules(&mut self, weighed: Option<Weighed>) {
        if self.kept.told.is_some_and(|look| look <= self.came) {
            self.kept.told = None;
            self.kept.sent.clear();
        }
        if let Some(weighed) = weighed {
            self.dirty |= weighed != self.kept.weighed;
            self.kept.weighed = weighed;
        }
        let new = |seen: Seen| !self.kept.sent.contains(&seen);
        let all = &self.kept.weighed;
        let loose = all.loose.iter().filter(|l| new(l.seen())).cloned();
        let otherwise = all.otherwise.iter().filter(|h| new(h.seen())).cloned();
        let (loose, otherwise): (Vec<_>, Vec<_>) = (loose.collect(), otherwise.collect());
        let branch = self.git.branch();
        self.dirty |= loose != self.kept.loose
            || otherwise != self.kept.otherwise
            || branch != self.kept.branch;
        (self.kept.loose, self.kept.otherwise) = (loose, otherwise);
        self.kept.branch = branch;
    }

    pub(crate) fn rule_choices(&self) -> Vec<Choice> {
        let mut out = Vec::new();
        if !self.kept.loose.is_empty() {
            out.extend(LOOSE.map(|(c, _)| c));
        }
        let rules = self.kept.otherwise.iter();
        out.extend(rules.flat_map(choices_of).map(|(c, _)| c));
        out
    }

    pub(crate) fn pick_rule(&mut self, of: Option<ProposalId>, pick: OnPage) {
        let as_said = |way: &theseus_canon::Way| {
            RulePick::Hold(RuleWords {
                said: way.said.clone(),
                means: way.means.clone(),
                when: way.when.clone(),
            })
        };
        let word = |way: Option<&theseus_canon::Way>| match (pick, way) {
            (OnPage::Hold, Some(way)) => as_said(way),
            (OnPage::Restore, _) => RulePick::Restore,
            (OnPage::Drop, _) => RulePick::Drop,
            _ => RulePick::Leave,
        };
        let picks: Vec<(Seen, RulePick)> = match of {
            None => (self.kept.loose.iter())
                .map(|l| (l.seen(), word(Some(&l.way))))
                .collect(),
            Some(id) => (self.kept.otherwise.iter())
                .filter(|h| h.decided == id)
                .map(|h| match &h.page {
                    Stands::Otherwise(way) => (h.seen(), word(way.as_ref())),
                    _ => (h.seen(), word(None)),
                })
                .collect(),
        };
        let sent: Vec<Seen> = picks.iter().map(|(seen, _)| seen.clone()).collect();
        let reply = self.has_engine(move |b| b.settle_rules(&picks));
        if reply.is_ok() {
            self.kept.sent.extend(sent);
        }
        self.hear(reply);
        self.weigh_rules(None);
        self.refresh();
    }

    /// The engine said something: what was sent has come to its end, or will not, and then the card
    /// is there again.
    pub(crate) fn rules_heard(&mut self) {
        if self.kept.sent.is_empty() {
            return;
        }
        let look = self.look_again();
        self.kept.told = Some(look);
        if look <= self.came {
            self.weigh_rules(None);
        }
    }
}
