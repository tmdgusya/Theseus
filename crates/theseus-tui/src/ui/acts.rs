//! The cards of the conversation. One stands on the thread like offered work: what will happen in
//! bold, what to know about it below, then its buttons. Once decided it shrinks to what was chosen
//! and what came of it.

use super::*;
use crate::acts::{Act, State};
use crate::app::Choice;

use super::chat::{Said, block};

/// Rows of what came of a choice; the rest is on record.
const CAME: usize = 4;

impl Tui {
    /// One card. `newest`: it belongs to the newest answer.
    pub(super) fn act(&self, out: &mut Vec<Said>, a: &Act, newest: bool, w: usize, s: Sty) {
        let dim = |text: &str| Said::new(span("│", s.dim), span(fit(text, w), s.dim));
        let note = |out: &mut Vec<Said>, text: &str, style: Style| {
            for row in wrap(text, w) {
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
        match &a.state {
            State::Open if a.look => {
                if newest {
                    block(out, span("◇", s.dim), &title, s.base, w, s);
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
                            return gone(out, &title, why);
                        }
                        block(out, span("◇", s.red), &title, s.bold, w, s);
                        let known = format!("{} · {}", only.note, only.line);
                        if only.note.is_empty() || width(&known) > w {
                            if !only.note.is_empty() {
                                note(out, &only.note, s.dim);
                            }
                            out.push(dim(&only.line));
                        } else {
                            note(out, &known, s.dim);
                        }
                        let row = [
                            (Choice::Do(a.id, 0), only.button.as_str()),
                            (Choice::NotNow(a.id), "Not now"),
                        ];
                        out.push(self.choice_row(&row, s));
                    }
                    several => {
                        out.push(Said::new(span("◇", s.red), span("Pick one", s.bold)));
                        for (n, o) in several.iter().enumerate() {
                            if let Some(why) = moot(n) {
                                out.push(dim(&format!("{} · {why}", o.button)));
                                continue;
                            }
                            let row = [(Choice::Do(a.id, n), o.button.as_str())];
                            out.push(self.choice_row(&row, s));
                            let known = format!("{}. {}", o.says, o.note);
                            note(out, known.trim_end(), s.dim);
                        }
                        out.push(self.choice_row(&[(Choice::NotNow(a.id), "Not now")], s));
                    }
                }
            }
            State::Passed if a.look => {
                out.push(Said::new(span("◇", s.dim), span(fit(&title, w), s.dim)));
            }
            State::Passed => gone(out, &title, "you were offered something else since"),
            State::Declined => gone(
                out,
                &title,
                "you said not now · ask me if you want it after all",
            ),
            State::Chosen(n, came) => {
                let title = a
                    .options
                    .get(*n)
                    .map_or(title.as_str(), |o| o.says.as_str());
                let (knot, style, came) = match came {
                    Some(Ok(said)) if said.is_empty() => (span("◆", s.dim), s.base, "done"),
                    Some(Ok(said)) => (span("◆", s.dim), s.base, said.as_str()),
                    Some(Err(why)) => (span("✗", s.red), s.red, why.as_str()),
                    None => (
                        span("✗", s.red),
                        s.red,
                        "you chose this, but I stopped before I could say how it went. Look before you choose it again",
                    ),
                };
                block(out, knot, title, s.bold, w, s);
                let rows = wrap(came, w).into_iter().take(CAME);
                for row in rows {
                    out.push(Said::new(span("│", s.dim), span(row, style)));
                }
                let why = format!(" · /why {}", a.id);
                if let Some(last) = out.last_mut()
                    && last.line.width() + width(&why) <= w
                {
                    last.line.push_span(span(why, s.dim));
                }
            }
        }
    }
}
