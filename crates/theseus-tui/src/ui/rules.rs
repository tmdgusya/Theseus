//! The cards about pages that say a rule nobody picked, or not in these words.

use theseus_canon::{Concept, Way};
use theseus_genesis::{HeldRule, Stands};

use super::chat::{Said, bare};
use super::*;
use crate::rules::{LOOSE, choices_of};

fn says(way: &Way) -> String {
    match way.for_all_work() {
        true => format!("in all work: {}", way.line()),
        false => format!("when {}: {}", way.when, way.line()),
    }
}

impl Tui {
    /// Some keep the history of their repository themselves.
    fn commits(&self) -> String {
        if theseus_canon::own_repository(&self.world_root) {
            return "A change to its page is kept in git, so it can be undone.".into();
        }
        let to = (self.kept.branch.as_ref()).map_or_else(
            || "what you have checked out".to_owned(),
            |branch| format!("the branch you are on, {branch}"),
        );
        format!("A change to its page is committed to {to}.")
    }

    pub(super) fn rule_cards(&self, out: &mut Vec<Said>, w: usize, s: Sty) {
        let loose = &self.kept.loose;
        if !loose.is_empty() {
            let head = match loose.len() {
                1 => "This project has a rule that you did not pick here".to_owned(),
                n => format!("This project has {n} rules that you did not pick here"),
            };
            let mut known: Vec<String> = (loose.iter())
                .map(|l| format!("• {} ({})", says(&l.way), l.id))
                .collect();
            known.push(
                "Somebody else may have written this. No work is held to it unless you pick that."
                    .into(),
            );
            known.push(self.commits());
            let choices = LOOSE.map(|(c, word)| (c, word.to_owned()));
            self.card(out, span("⚑", s.red), &head, &known, &choices, w, s);
            out.push(bare(s));
        }
        for rule in &self.kept.otherwise {
            self.changed_rule(out, rule, w, s);
        }
    }

    /// Whether work is held to the rule on this page, which the page itself cannot say.
    pub(super) fn rule_note(&self, page: &Concept) -> Option<String> {
        let said = page.way.as_ref()?;
        let dropped = page.status == Some(theseus_canon::Status::Deprecated);
        Some(match self.kept.weighed.rules.get(page.id.as_str()) {
            Some(rule) if rule.page == Stands::AsDecided => "Work is held to this rule.".into(),
            Some(rule) => format!(
                "Somebody changed this page. Work is held to what you picked: {}",
                says(&rule.way)
            ),
            None if dropped => return None,
            None if self
                .kept
                .weighed
                .rules
                .held
                .iter()
                .any(|h| h.way.line() == said.line()) =>
            {
                return None;
            }
            None => "You did not pick this rule here, so no work is held to it.".into(),
        })
    }

    fn changed_rule(&self, out: &mut Vec<Said>, rule: &HeldRule, w: usize, s: Sty) {
        let head = match rule.page {
            Stands::Gone => "The page of a rule you keep is gone",
            _ => "Somebody changed the page of a rule you keep",
        };
        let mut known = vec![format!("You picked: {}", says(&rule.way))];
        known.extend(match &rule.page {
            Stands::Otherwise(Some(way)) => Some(format!("The page says: {}", says(way))),
            Stands::Otherwise(None) => Some(format!("What it says now is in {}", rule.id)),
            _ => None,
        });
        known.push("Work is still held to what you picked.".into());
        known.push(self.commits());
        let choices = choices_of(rule);
        let choices: Vec<_> = (choices.into_iter())
            .map(|(c, word)| (c, word.to_owned()))
            .collect();
        self.card(out, span("⚑", s.red), head, &known, &choices, w, s);
        out.push(bare(s));
    }
}
