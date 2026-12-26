//! The cards about pages that say a rule nobody picked, or not in these words.

use theseus_canon::{Bundle, Concept, ConceptId, Way};
use theseus_genesis::{HeldRule, Stands};
use theseus_lang::Lang;

use super::chat::{Said, bare};
use super::*;
use crate::header::beyond_a_rule;
use crate::rules::{choices_about, choices_of};

fn says(way: &Way, lang: Lang) -> String {
    match way.for_all_work() {
        true => lang.rules.in_all(&way.line()),
        false => lang.rules.when(&way.when, &way.line()),
    }
}

/// Rows of what else a page says; the rest is on the page.
const BESIDES: usize = 3;

/// What else a page says, as much as there is room for: the words of the rule are what a card is
/// about.
fn besides(page: &ConceptId, says: &str, w: usize, lang: Lang) -> Vec<String> {
    let says = theseus_ledger::revealed(says);
    if says.is_empty() {
        return Vec::new();
    }
    let mut out = vec![lang.rules.besides(&page)];
    out.extend(cut(page, &says, w, lang));
    out
}

/// As many rows of `says` as there is room for, and that there is more on the page.
fn cut(page: &ConceptId, says: &str, w: usize, lang: Lang) -> Vec<String> {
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
            _ if cut => lang.rules.and_more(&page),
            n => lang.rules.and_lines(n, page),
        });
        break;
    }
    out
}

/// What the header of `page` says that no rule has to. A pick writes that header anew, so it goes
/// from there: `goes` says when.
fn header(
    world: &Bundle,
    page: &ConceptId,
    goes: Option<String>,
    w: usize,
    lang: Lang,
) -> Vec<String> {
    let Some(concept) = world.read(page.as_str()) else {
        return Vec::new();
    };
    let says = match beyond_a_rule(world, concept, lang) {
        Some(says) if says.is_empty() => return Vec::new(),
        Some(says) => lang.rules.header(&page, &says.join(" · ")),
        None => lang.rules.header_unsaid(&page),
    };
    let mut out = cut(page, &says, w, lang);
    out.extend(goes);
    out
}

/// What becomes of all that the page says now.
fn rest(rule: &HeldRule, fits: bool, lang: Lang) -> Option<&'static str> {
    let t = &lang.rules;
    match &rule.page {
        Stands::Otherwise(Some(_)) if rule.besides.is_empty() || !fits => Some(t.if_yours_back),
        Stands::Otherwise(Some(_)) => Some(t.if_new_words),
        Stands::Otherwise(None) => Some(t.if_back_or_drop),
        _ => None,
    }
}

impl Tui {
    /// Some keep the history of their repository themselves.
    fn commits(&self) -> String {
        if theseus_canon::own_repository(&self.world_root) {
            return self.lang.rules.kept_in_git.into();
        }
        match &self.kept.branch {
            Some(branch) => self.lang.rules.commits_branch(branch),
            None if self.git.kept() => self.lang.rules.commits_adrift.into(),
            None => self.lang.rules.commits_here.into(),
        }
    }

    pub(super) fn rule_cards(&self, out: &mut Vec<Said>, w: usize, s: Sty) {
        let loose = &self.kept.loose;
        if !loose.is_empty() {
            let head = self.lang.rules.not_picked(loose.len());
            // the rules stand last, right above what can be done about them
            let mut known = Vec::new();
            let room = self.room_for_loose();
            let fit = room.iter().filter(|r| r.is_ok()).count();
            let goes = (fit > 0).then(|| self.lang.rules.goes_if_held.to_owned());
            let headers = loose
                .iter()
                .flat_map(|l| header(&self.bundle, &l.id, goes.clone(), w, self.lang));
            let headers: Vec<String> = headers.collect();
            for l in loose {
                known.extend(besides(&l.id, &l.besides, w, self.lang));
            }
            if !known.is_empty() && fit > 0 {
                known.push(self.lang.rules.stays_on_page.into());
            }
            known.extend(headers);
            known.push(self.lang.rules.somebody_else.into());
            known.push(self.commits());
            for (l, room) in loose.iter().zip(room) {
                known.push(format!("• {} ({})", says(&l.way, self.lang), l.id));
                known.extend(room.err().map(|full| full.said(self.lang)));
            }
            let choices = choices_about(loose, fit, self.lang).into_iter();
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
            Some(rule) if rule.page == Stands::AsDecided => self.lang.rules.is_held.into(),
            Some(rule) => self.lang.rules.page_changed(&says(&rule.way, self.lang)),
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
            None => self.lang.rules.not_held.into(),
        })
    }

    fn changed_rule(&self, out: &mut Vec<Said>, rule: &HeldRule, w: usize, s: Sty) {
        let head = match rule.page {
            Stands::Gone => self.lang.rules.page_gone,
            _ => self.lang.rules.page_was_changed,
        };
        let mut known = besides(&rule.id, &rule.besides, w, self.lang);
        let room = self.room_for(rule);
        known.extend(rest(rule, room.is_ok(), self.lang).map(str::to_owned));
        let leave = &self.lang.rules.leave_page;
        let goes = Some(self.lang.rules.goes_unless_left(leave));
        known.extend(header(&self.bundle, &rule.id, goes, w, self.lang));
        known.push(self.lang.rules.still_held.into());
        known.push(self.commits());
        // the words of both stand last, right above the picks between them
        known.push(self.lang.rules.you_picked(&says(&rule.way, self.lang)));
        known.extend(match &rule.page {
            Stands::Otherwise(Some(way)) => Some(self.lang.rules.page_says(&says(way, self.lang))),
            Stands::Otherwise(None) => Some(self.lang.rules.now_in(&rule.id)),
            _ => None,
        });
        let choices = choices_of(rule, room.is_ok(), self.lang);
        known.extend(room.err().map(|full| full.said(self.lang)));
        let choices: Vec<_> = (choices.into_iter())
            .map(|(c, word)| (c, word.to_owned()))
            .collect();
        self.card(out, span("⚑", s.red), head, &known, &choices, w, s);
        out.push(bare(s));
    }
}
