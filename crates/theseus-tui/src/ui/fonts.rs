//! What stands under the box of the opening screen: what a first message can be, and the line
//! about fonts when there is one.

use super::chat::{Said, bare};
use super::*;
use crate::app::Choice;
use crate::fonts::{Fonts, ROWS};

impl Tui {
    /// The rows under the box, `w` columns wide.
    pub(super) fn home_list(&mut self, w: usize, s: Sty) -> Vec<Line<'static>> {
        let room = w.saturating_sub(2);
        let mut last = match &self.fonts.said {
            None | Some(Fonts::Card { .. }) => Vec::new(),
            Some(Fonts::Offer { text, short, yes }) => {
                vec![self.offer_line(
                    text.is(self.lang),
                    short.is(self.lang),
                    yes.is(self.lang),
                    room,
                    s,
                )]
            }
            Some(Fonts::Busy(said) | Fonts::Over(Ok(said) | Err(said))) => {
                wrap(said.is(self.lang), room)
                    .into_iter()
                    .map(|row| Line::from(vec![span("  ", s.dim), span(row, s.dim)]))
                    .collect()
            }
        };
        self.fonts.rows = last.len();
        let examples = self
            .examples()
            .into_iter()
            .take(ROWS.saturating_sub(last.len()));
        let mut out: Vec<Line<'static>> = examples
            .enumerate()
            .map(|(i, text)| {
                let (lead, style) = if self.example == Some(i) {
                    ("› ", s.bold)
                } else {
                    ("  ", s.dim)
                };
                Line::from(vec![span(lead, s.red), span(text, style)])
            })
            .collect();
        out.append(&mut last);
        out
    }

    /// The card about fonts, at the end of the conversation.
    pub(super) fn font_rows(&self, out: &mut Vec<Said>, w: usize, s: Sty) {
        let Some((text, more, yes)) = self.font_card() else {
            return;
        };
        let [text, more, yes] = [text, more, yes].map(|p| p.is(self.lang));
        self.block(out, span("◇", s.base), text, s.bold, w, s);
        if !more.is_empty() {
            self.block(out, span("│", s.dim), more, s.base, w, s);
        }
        let choices = [
            (Choice::Font(true), yes),
            (Choice::Font(false), self.lang.card.not_now),
        ];
        out.push(self.choice_row(&choices, s));
        out.push(bare(s));
    }

    fn offer_line(&self, text: &str, short: &str, yes: &str, room: usize, s: Sty) -> Line<'static> {
        let here = self.on_fonts();
        let button = |word: &str, picked: bool| {
            let style = match here && picked {
                true => s.sel,
                false => s.base.patch(s.chosen),
            };
            span(format!(" {word} "), style)
        };
        let yes = button(yes, !self.fonts.no);
        let no = button(self.lang.card.not_now, self.fonts.no);
        let left = room.saturating_sub(yes.width() + no.width());
        // what can be picked is never what is cut
        let (text, gap) = match width(text) + 4 <= left {
            true => (text.to_owned(), "  "),
            false => (fit(short, left.saturating_sub(2)), " "),
        };
        let lead = if here { "› " } else { "  " };
        Line::from(vec![
            span(lead, s.red),
            span(text, if here { s.bold } else { s.dim }),
            span(gap, s.base),
            yes,
            span(gap, s.base),
            no,
        ])
    }
}
