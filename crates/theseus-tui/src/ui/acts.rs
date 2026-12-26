//! The cards of the conversation. One stands on the thread like offered work: what will happen in
//! bold, what to know about it below, then its buttons. Once decided it shrinks to what was chosen
//! and what came of it.

use super::*;
use crate::acts::{self, Act, State};
use crate::app::Choice;

use super::chat::Said;

/// Rows of what came of a choice; the rest is on record.
const CAME: usize = 4;

impl Tui {
    /// The form of every card that waits for a pick: its head in bold, what to know below it,
    /// then its buttons, on as many rows as they take.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn card(
        &self,
        out: &mut Vec<Said>,
        knot: Span<'static>,
        head: &str,
        known: &[String],
        choices: &[(Choice, String)],
        w: usize,
        s: Sty,
    ) {
        self.block(out, knot, head, s.bold, w, s);
        self.under_head(out, known, choices, w, s);
    }

    /// What stands on a card below its head.
    pub(super) fn under_head(
        &self,
        out: &mut Vec<Said>,
        known: &[String],
        choices: &[(Choice, String)],
        w: usize,
        s: Sty,
    ) {
        for row in known.iter().flat_map(|text| wrap(text, w)) {
            out.push(Said::new(span("│", s.dim), span(row, s.dim)));
        }
        out.extend(self.choice_rows(choices, w, s));
    }

    /// One card. `newest`: it belongs to the newest answer.
    pub(super) fn act(&self, out: &mut Vec<Said>, a: &Act, newest: bool, w: usize, s: Sty) {
        let dim = |text: &str| Said::new(span("│", s.dim), span(fit(text, w), s.dim));
        let note = |out: &mut Vec<Said>, text: &str, style: Style| {
            // a bare row would end the card
            for row in wrap(text, w).into_iter().filter(|row| !row.is_empty()) {
                out.push(Said::new(span("│", s.dim), span(row, style)));
            }
        };
        let gone = |out: &mut Vec<Said>, head: &str, why: &str| {
            out.push(Said::new(span("◇", s.dim), span(fit(head, w), s.dim)));
            out.push(dim(why));
        };
        let heads: Vec<&str> = a.options.iter().map(|o| o.button.as_str()).collect();
        let title = match a.options.as_slice() {
            [only] => only.says.clone(),
            _ => heads.join(" / "),
        };
        // in one row it says also what would have been passed on
        let short = match a.options.as_slice() {
            [only] => acts::says(only),
            _ => title.clone(),
        };
        match &a.state {
            State::Open if a.look => {
                if newest {
                    self.block(out, span("◇", s.dim), &title, s.base, w, s);
                    out.push(self.choice_row(&[(Choice::Look(a.id), "Open it")], s));
                } else {
                    out.push(Said::new(span("◇", s.dim), span(fit(&title, w), s.dim)));
                }
            }
            State::Open => {
                let moot = |n: usize| self.moot.get(&(a.id, n)).map(String::as_str);
                match a.options.as_slice() {
                    [only] => {
                        if let Some(why) = moot(0) {
                            return gone(out, &short, why);
                        }
                        let known: Vec<String> = only.note.lines().map(str::to_owned).collect();
                        let row = [
                            (Choice::Do(a.id, 0), only.button.clone()),
                            (Choice::NotNow(a.id), "Not now".to_owned()),
                        ];
                        self.block(out, span("◇", s.red), &title, s.bold, w, s);
                        if let Some(tells) = &only.tells {
                            self.agreed(out, &tells.brief, w, s);
                        }
                        self.under_head(out, &known, &row, w, s);
                    }
                    several => {
                        out.push(Said::new(span("◇", s.red), span("Pick one", s.bold)));
                        for (n, o) in several.iter().enumerate() {
                            if let Some(why) = moot(n) {
                                out.push(dim(&format!("{} · {why}", o.button)));
                                continue;
                            }
                            // two buttons with one word on them say nothing: these say what they do
                            let twin = several.iter().filter(|x| x.button == o.button).count() > 1;
                            let (button, known) = match twin {
                                true => (o.says.as_str(), o.note.clone()),
                                false => (o.button.as_str(), format!("{}. {}", o.says, o.note)),
                            };
                            out.extend(self.choice_rows(
                                &[(Choice::Do(a.id, n), button.to_owned())],
                                w,
                                s,
                            ));
                            note(out, known.trim_end(), s.dim);
                        }
                        out.push(self.choice_row(&[(Choice::NotNow(a.id), "Not now")], s));
                    }
                }
            }
            State::Passed if a.look => {
                out.push(Said::new(span("◇", s.dim), span(fit(&title, w), s.dim)));
            }
            State::Passed => gone(out, &short, "you were offered something else since"),
            State::Declined => gone(
                out,
                &short,
                "you said not now · ask me if you want it after all",
            ),
            State::Chosen(n, came) => {
                let chosen = a.options.get(*n);
                let title = chosen.map_or(title.as_str(), |o| o.says.as_str());
                let (knot, style, came) = match came {
                    Some(Ok(said)) if said.is_empty() => (span("◆", s.dim), s.base, "done"),
                    Some(Ok(said)) => (span("◆", s.dim), s.base, said.as_str()),
                    Some(Err(why)) => (span("✗", s.red), s.red, why.as_str()),
                    None if self.carrying(a.id) => (span("◆", s.dim), s.base, "under way"),
                    None => (
                        span("✗", s.red),
                        s.red,
                        "you chose this, but I stopped before I could say how it went. Look before you choose it again",
                    ),
                };
                self.block(out, knot, title, s.bold, w, s);
                if let Some(tells) = chosen.and_then(|o| o.tells.as_ref()) {
                    self.agreed(out, &tells.brief, w, s);
                }
                let rows = wrap(came, w).into_iter().take(CAME);
                for row in rows {
                    out.push(Said::new(span("│", s.dim), span(row, style)));
                }
                out.push(self.choice_row(&[(Choice::WhyCard(a.id), "Why")], s));
            }
        }
    }
}
