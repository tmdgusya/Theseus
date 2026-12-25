//! The cards about pages that say a rule nobody picked, or not in these words.

use theseus_canon::{Bundle, Concept, ConceptId, Way};
use theseus_genesis::{HeldRule, Stands};

use super::chat::{Said, bare};
use super::*;
use crate::header::beyond_a_rule;
use crate::rules::{choices_about, choices_of};

fn says(way: &Way) -> String {
    match way.for_all_work() {
        true => format!("in all work: {}", way.line()),
        false => format!("when {}: {}", way.when, way.line()),
    }
}

/// Rows of what else a page says; the rest is on the page.
const BESIDES: usize = 3;

/// What else a page says, as much as there is room for: the words of the rule are what a card is
/// about.
fn besides(page: &ConceptId, says: &str, w: usize) -> Vec<String> {
    let says = theseus_ledger::revealed(says);
    if says.is_empty() {
        return Vec::new();
    }
    let mut out = vec![format!("Besides the rule, {page} says:")];
    out.extend(cut(page, &says, w));
    out
}

/// As many rows of `says` as there is room for, and that there is more on the page.
fn cut(page: &ConceptId, says: &str, w: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut room = BESIDES;
    let lines: Vec<&str> = says.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let mut rows = wrap(line, w);
        if rows.len() <= room {
            room -= rows.len();
            out.extend(rows);
            continue;
        }
        let cut = rows.len() > BESIDES;
        if cut {
            rows.truncate(room);
            out.extend(rows);
        }
        out.push(match lines.len() - i {
            _ if cut => format!("… and more in {page}"),
            1 => format!("… and 1 more line in {page}"),
            n => format!("… and {n} more lines in {page}"),
        });
        break;
    }
    out
}

/// What the header of `page` says that no rule has to. A pick writes that header anew, so it goes
/// from there: `goes` says when.
fn header(world: &Bundle, page: &ConceptId, goes: Option<&str>, w: usize) -> Vec<String> {
    let Some(concept) = world.read(page.as_str()) else {
        return Vec::new();
    };
    let says = match beyond_a_rule(world, concept) {
        Some(says) if says.is_empty() => return Vec::new(),
        Some(says) => format!("The header of {page} holds more: {}.", says.join(" · ")),
        None => format!("The header of {page} holds more, which I cannot put in words."),
    };
    let mut out = cut(page, &says, w);
    out.extend(goes.map(|when| format!("That goes from the page {when}, and git keeps it.")));
    out
}

/// What becomes of all that the page says now.
fn rest(rule: &HeldRule, fits: bool) -> Option<String> {
    let kept = "git keeps the page as it is now";
    match &rule.page {
        Stands::Otherwise(Some(_)) if rule.besides.is_empty() || !fits => {
            Some(format!("If you put yours back, {kept}."))
        }
        Stands::Otherwise(Some(_)) => Some(format!(
            "If you take the new words, that stays under them. If you put yours back, {kept}."
        )),
        Stands::Otherwise(None) => Some(format!("If you put it back or drop the rule, {kept}.")),
        _ => None,
    }
}

impl Tui {
    /// Some keep the history of their repository themselves.
    fn commits(&self) -> String {
        if theseus_canon::own_repository(&self.world_root) {
            return "A change to its page is kept in git, so it can be undone.".into();
        }
        let to = match &self.kept.branch {
            Some(branch) => format!("the branch you are on, {branch}"),
            None if self.git.kept() => "no branch: you have a single commit checked out".to_owned(),
            None => "what you have checked out".to_owned(),
        };
        format!("A change to its page is committed to {to}.")
    }

    pub(super) fn rule_cards(&self, out: &mut Vec<Said>, w: usize, s: Sty) {
        let loose = &self.kept.loose;
        if !loose.is_empty() {
            let head = match loose.len() {
                1 => "This project has a rule that you did not pick here".to_owned(),
                n => format!("This project has {n} rules that you did not pick here"),
            };
            // the rules stand last, right above what can be done about them
            let mut known = Vec::new();
            let room = self.room_for_loose();
            let fit = room.iter().filter(|r| r.is_ok()).count();
            let goes = (fit > 0).then_some("if you hold work to it");
            let headers = loose
                .iter()
                .flat_map(|l| header(&self.bundle, &l.id, goes, w));
            let headers: Vec<String> = headers.collect();
            for l in loose {
                known.extend(besides(&l.id, &l.besides, w));
            }
            if !known.is_empty() && fit > 0 {
                known.push("If you hold work to it, all of that stays on the page.".into());
            }
            known.extend(headers);
            known.push(
                "Somebody else may have written this. No work is held to it unless you pick that."
                    .into(),
            );
            known.push(self.commits());
            for (l, room) in loose.iter().zip(room) {
                known.push(format!("• {} ({})", says(&l.way), l.id));
                known.extend(room.err().map(|full| full.to_string()));
            }
            let choices = choices_about(loose, fit).into_iter();
            let choices: Vec<_> = choices.map(|(c, word)| (c, word.to_owned())).collect();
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
        let mut known = besides(&rule.id, &rule.besides, w);
        let room = self.room_for(rule);
        known.extend(rest(rule, room.is_ok()));
        let goes = Some("with any pick but “Leave the page”");
        known.extend(header(&self.bundle, &rule.id, goes, w));
        known.push("Work is still held to what you picked.".into());
        known.push(self.commits());
        // the words of both stand last, right above the picks between them
        known.push(format!("You picked: {}", says(&rule.way)));
        known.extend(match &rule.page {
            Stands::Otherwise(Some(way)) => Some(format!("The page says: {}", says(way))),
            Stands::Otherwise(None) => Some(format!("What it says now is in {}", rule.id)),
            _ => None,
        });
        let choices = choices_of(rule, room.is_ok());
        known.extend(room.err().map(|full| full.to_string()));
        let choices: Vec<_> = (choices.into_iter())
            .map(|(c, word)| (c, word.to_owned()))
            .collect();
        self.card(out, span("⚑", s.red), head, &known, &choices, w, s);
        out.push(bare(s));
    }
}
