//! What stands under the box of the opening screen: what a first message can be, and the line
//! about fonts when there is one.

use super::*;
use crate::fonts::{Fonts, ROWS};

impl Tui {
    /// The rows under the box, `w` columns wide.
    pub(super) fn home_list(&mut self, w: usize, s: Sty) -> Vec<Line<'static>> {
        let room = w.saturating_sub(2);
        let mut last = match &self.fonts.said {
            None => Vec::new(),
            Some(Fonts::Offer { text, short, yes }) => {
                vec![self.offer_line(text, short, yes, room, s)]
            }
            Some(Fonts::Busy(said) | Fonts::Over(Ok(said) | Err(said))) => wrap(said, room)
                .into_iter()
                .map(|row| Line::from(vec![span("  ", s.dim), span(row, s.dim)]))
                .collect(),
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
        let no = button("Not now", self.fonts.no);
        let whole = width(text) + 4 + yes.width() + no.width() <= room;
        let (text, gap) = if whole { (text, "  ") } else { (short, " ") };
        let lead = if here { "› " } else { "  " };
        Line::from(vec![
            span(lead, s.red),
            span(text.to_owned(), if here { s.bold } else { s.dim }),
            span(gap, s.base),
            yes,
            span(gap, s.base),
            no,
        ])
    }
}
