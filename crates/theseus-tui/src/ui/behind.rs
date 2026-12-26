//! The talk that a piece of work came from (`behind.rs`), as it is drawn: like the talk itself,
//! with a line where the work was offered.

use std::hash::{DefaultHasher, Hash, Hasher};

use super::chat::{Said, bare};
use super::session::{still_answers, titled, waits_for_a_pick};
use super::work::stamp;
use super::*;
use crate::sheet::Page;

impl Tui {
    pub(super) fn talk_view(&mut self, buf: &mut Buffer, area: Rect, s: Sty) {
        let col = Rect {
            y: area.y,
            height: area.height,
            ..chat::column(buf.area)
        };
        // out of its place while it is drawn: its rows are laid out with what else is on screen
        let Some(sheet) = self.sheet_mut() else {
            return;
        };
        let Page::Talk(open) = &mut sheet.page else {
            return;
        };
        let (mut said, mut top) = (std::mem::take(&mut open.said), sheet.top);
        let (task, from) = (open.task, open.origin.clone());
        let offered = from.message;
        let (place, look) = (open.top.take(), open.look);

        let w = usize::from(col.width.saturating_sub(4));
        let mut hash = DefaultHasher::new();
        (w, format!("{:?}{:?}", s.base, s.dim)).hash(&mut hash);
        let now = hash.finish();
        let last = said.last().map(|m| m.id);
        for m in &mut said {
            let moves = still_answers(&m.what) || waits_for_a_pick(&m.what);
            if now != look || moves || m.rows.is_none() || m.id == offered {
                let mut rows = Vec::new();
                self.asked_here(&mut rows, &m.what, m.id, false, w, s);
                if m.id == offered {
                    let here = match last == Some(offered) {
                        true => self.lang.behind.offered_here,
                        false => self.lang.behind.offered_then_later,
                    };
                    rows.push(bare(s));
                    self.block(&mut rows, span("◆", s.base), here, s.bold, w, s);
                }
                m.rows = Some(rows);
            }
        }
        let mut starts = Vec::new();
        let mut n = 0;
        for m in &said {
            starts.push(n);
            n += m.rows.as_ref().map_or(0, Vec::len);
        }

        let t = &self.lang.behind;
        let title = (self.snap.task(task)).map_or("", |t| t.called(self.lang));
        let mut head = titled(&t.title(&title), w, s);
        let line = t.from(&stamp(&from.at, self.lang), &md::flat(&from.text));
        head.push(Line::from(span(fit(&line, w), s.dim)));
        for (i, line) in head.iter().enumerate() {
            put(buf, col, i as u16, line);
        }
        let under = (head.len() as u16 + 1).min(col.height);
        let body = Rect {
            y: col.y + under,
            height: col.height - under,
            ..col
        };
        let height = usize::from(body.height);
        if let Some((id, row)) = place
            && let Some(i) = said.iter().position(|m| m.id == id)
        {
            let rows = said[i].rows.as_ref().map_or(0, Vec::len);
            top = starts[i] + row.min(rows);
        }
        top = top.min(n.saturating_sub(height));

        let rows = said.iter().filter_map(|m| m.rows.as_ref()).flatten();
        // the last row says how much is left, unless it is the only one
        let below = height > 1 && top + height < n;
        let shown: Vec<&Said> = rows.skip(top).take(height - usize::from(below)).collect();
        self.hang(buf, body, &shown);
        if below {
            let more = n - top - shown.len();
            let more = Line::from(span(format!(" {} ", self.lang.view.below(&more)), s.dim));
            let mw = more.width() as u16;
            let x = body.x + body.width.saturating_sub(mw);
            buf.set_line(x, body.y + body.height - 1, &more, mw);
        }
        self.wrapped.borrow_mut().sweep();

        let Some(sheet) = self.sheet_mut() else {
            return;
        };
        (sheet.top, sheet.rows, sheet.height) = (top, n, height);
        if let Page::Talk(open) = &mut sheet.page {
            (open.said, open.starts, open.look) = (said, starts, now);
        }
    }
}
