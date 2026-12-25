//! Pages that say a rule the sovereign did not decide, and the cards that ask about them. Work is
//! held to what they picked, by the ledger (Canon.tla `HeldTo`); nothing here changes that before
//! they pick.

use theseus_genesis::{HeldRule, Loose, Rules, Stands};
use theseus_ledger::{ProposalId, RulePick, RuleWords, Seen};

use crate::app::{Choice, Tui};

#[derive(Default)]
pub(crate) struct Kept {
    pub rules: Rules,
    /// The rules nobody picked here that they were not asked about yet.
    pub loose: Vec<Loose>,
    /// Those whose page reads otherwise than they decided, and that they were not asked about.
    pub otherwise: Vec<HeldRule>,
    /// The branch that a pick about one is committed to.
    pub branch: Option<String>,
    /// Picked on this screen, and being carried out.
    sent: Vec<Seen>,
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
    /// Compares the pages with the ledger again: one of them has changed.
    pub(crate) fn weigh_rules(&mut self) {
        let Some(conn) = self.reader.conn() else {
            return;
        };
        let Ok(rules) = Rules::read(conn, &self.bundle) else {
            return;
        };
        let Ok((loose, otherwise)) = rules.unasked(conn) else {
            return;
        };
        let new = |seen: Seen| !self.kept.sent.contains(&seen);
        let loose = loose.into_iter().filter(|l| new(l.seen())).cloned();
        let otherwise = otherwise.into_iter().filter(|h| new(h.seen())).cloned();
        let (loose, otherwise): (Vec<_>, Vec<_>) = (loose.collect(), otherwise.collect());
        self.dirty |= loose != self.kept.loose || otherwise != self.kept.otherwise;
        (self.kept.loose, self.kept.otherwise) = (loose, otherwise);
        self.kept.rules = rules;
        self.kept.branch = self.git.branch();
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
        let reply = self.bridge.settle_rules(&picks);
        if reply.is_ok() {
            self.kept
                .sent
                .extend(picks.into_iter().map(|(seen, _)| seen));
        }
        self.hear(reply);
        self.weigh_rules();
        self.refresh();
    }

    /// The engine said something: what was sent has come to its end, or will not, and then the card
    /// is there again.
    pub(crate) fn rules_heard(&mut self) {
        if !std::mem::take(&mut self.kept.sent).is_empty() {
            self.weigh_rules();
        }
    }
}
