//! Drawing the question before yolo: a card right above the box, whatever the view is.

use theseus_ledger::Mode;

use super::chat::{Said, bare, column};
use super::question::rows_of;
use super::*;
use crate::before_yolo::Asking;

impl Tui {
    /// The question's rows in `w` columns, and whether that is all of it. In less than `room` rows
    /// the empty ones go first, then what it says beside what yolo does.
    fn before_yolo_rows(&self, a: &Asking, w: usize, room: usize, s: Sty) -> (Vec<Said>, bool) {
        let hung = |text: &str, style: Style| -> Vec<Said> {
            let rows = wrap(text, w).into_iter().filter(|row| !row.is_empty());
            rows.map(|row| Said::new(span("│", s.dim), span(row, style)))
                .collect()
        };
        let mut head = hung(a.words.says.is(self.lang), s.bold);
        if let Some(first) = head.first_mut() {
            first.knot = span("◇", s.red);
        }
        let note = hung(a.words.note.is(self.lang), s.dim);
        let words = [a.words.button.is(self.lang), self.lang.card.not_now].map(str::to_owned);
        let button = |i: usize| {
            let style = match a.pick == Some(i == 0) {
                true => s.sel,
                false => s.base.patch(s.chosen),
            };
            [span(format!(" {} ", words[i]), style), span("  ", s.base)]
        };
        let buttons = rows_of(&words, w, 2).into_iter().map(|row| {
            let row: Vec<Span> = row.into_iter().flat_map(button).collect();
            Said::new(span("│", s.dim), row)
        });
        let buttons: Vec<Said> = buttons.collect();
        let least = head.len() + buttons.len();
        let noted = least + note.len();
        let airy = noted + 2 <= room;
        let mut out = Vec::new();
        out.extend(airy.then(|| bare(s)));
        out.extend(head);
        out.extend(
            note.into_iter()
                .take(if noted <= room { usize::MAX } else { 0 }),
        );
        out.extend(buttons);
        out.extend(airy.then(|| bare(s)));
        // what can be picked is never what is cut
        out.drain(..least.saturating_sub(room));
        (out, least <= room)
    }

    /// How many rows it takes above a box of `bh` rows; none while nothing is asked.
    pub(crate) fn before_yolo_height(&self, area: Rect, bh: u16) -> u16 {
        let Some(a) = &self.before_yolo.asking else {
            return 0;
        };
        let room = usize::from(area.height.saturating_sub(1 + bh));
        let w = usize::from(column(area).width.saturating_sub(4));
        let s = Sty::new(self.ink(), self.lang);
        self.before_yolo_rows(a, w, room, s).0.len() as u16
    }

    /// The question, on top of what is above `boxed`. What lies behind its rows is blanked.
    pub(super) fn ask_before_yolo_at(&self, buf: &mut Buffer, boxed: Rect, s: Sty) {
        let Some(a) = &self.before_yolo.asking else {
            return;
        };
        // here its button is what the keys are on
        let s = Sty {
            sel: Sty::new(self.ink(), self.lang).sel,
            ..s
        };
        let room = usize::from(boxed.y - buf.area.y);
        let w = usize::from(boxed.width.saturating_sub(4));
        let (rows, whole) = self.before_yolo_rows(a, w, room, s);
        a.whole.set(Some(whole));
        let top = boxed.y - rows.len() as u16;
        for (y, said) in (top..).zip(&rows) {
            let all = " ".repeat(usize::from(buf.area.width));
            buf.set_string(buf.area.x, y, all, s.base);
            buf.set_span(boxed.x, y, &said.knot, 1);
            let line = Rect {
                x: boxed.x + 3,
                y,
                width: boxed.width.saturating_sub(4),
                height: 1,
            };
            put(buf, line, 0, &said.line());
        }
    }

    /// Its keys on the footer, the most useful first: a narrow one drops the last.
    pub(super) fn before_yolo_keys(&self) -> Option<Vec<(String, String)>> {
        let a = self.before_yolo.asking.as_ref()?;
        let t = &self.lang.before_yolo;
        let stay = t.stay_in(&a.mode);
        let on = t.on_to(&Mode::Yolo.next());
        let choose = self.lang.keys.choose;
        let mut keys = pairs(&[("←→", choose), ("Esc", &stay), ("Shift+Tab", &on)]);
        if a.pick.is_some() {
            keys.insert(0, ("Enter".to_owned(), self.lang.keys.pick.to_owned()));
        }
        Some(keys)
    }
}
