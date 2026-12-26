//! What an entry of History cites, under its sentence. A few records stand there as they are. Many
//! take one row, with how many they are, until they are unfolded for the entry under the cursor;
//! then a few rows of them show at a time, and the cursor goes through them all.

use super::*;
use crate::reader::Entry;

/// So few are never folded.
const FEW: usize = 2;
/// Rows of records at a time, in a window with room for them.
const ROWS: usize = 5;
/// Where they begin: under the sentence.
const LEFT: usize = 8;
/// Between two of them, where they stand in columns.
const GAP: usize = 2;
const KEY: &str = "Ctrl+O";
const APART: &str = "  ";

/// The one row of an entry that cites more than it has room for.
pub(crate) struct Folded {
    /// So many of its records are on the row.
    pub shown: usize,
    /// What the key does, or nothing but the key; `None`: there is no room for either.
    hint: Option<String>,
    /// Who signed it has room beside them.
    signed: bool,
}

/// How many rows of records an entry unfolds to in a list of `h` rows: never most of it.
pub(super) fn rows_in(h: usize) -> usize {
    (h / 3).clamp(1, ROWS)
}

fn label(cite: &Cite) -> String {
    format!("[{cite}]")
}

/// How many of `cites` stand beside each other in `room` columns.
fn beside(cites: &[Cite], room: usize) -> usize {
    let mut used = 0;
    let fits = |c: &&Cite| {
        used += width(&label(c)) + 1;
        used <= room + 1
    };
    cites.iter().take_while(fits).count()
}

/// How `e` folds in `w` columns; `None`: it shows all it cites.
pub(crate) fn folded(e: &Entry, w: usize, lang: Lang) -> Option<Folded> {
    let room = w.saturating_sub(LEFT);
    let n = e.cites.len();
    if n <= FEW || w == 0 || beside(&e.cites, room) == n {
        return None;
    }
    // the key keeps its room where it is not named, so that nothing moves with the cursor
    let count = 1 + width(&counted(n, lang));
    let left = |hint: &Option<String>| {
        let hint = hint
            .as_ref()
            .map_or(0, |h| width(APART) + width(KEY) + width(h));
        room.saturating_sub(count + hint)
    };
    let hint = [Some(format!(" {}", lang.keys.unfold)), Some(String::new())]
        .into_iter()
        .find(|h| beside(&e.cites, left(h)) > 0)
        .flatten();
    let room = left(&hint);
    let sig = 2 + width(&signature(&e.signer));
    let with_sig = beside(&e.cites, room.saturating_sub(sig));
    Some(Folded {
        shown: match with_sig {
            0 => beside(&e.cites, room).max(1),
            n => n,
        },
        hint,
        signed: with_sig > 0,
    })
}

fn counted(n: usize, lang: Lang) -> String {
    format!("… {}", lang.view.records(&n))
}

/// How many records stand in one row of the columns that `cites` unfold to, and how wide each is.
fn columns(cites: &[Cite], w: usize) -> (usize, usize) {
    let room = w.saturating_sub(LEFT).max(1);
    let widest = cites.iter().map(|c| width(&label(c))).max().unwrap_or(1);
    let cell = widest.clamp(1, room);
    ((room + GAP) / (cell + GAP), cell)
}

/// The record a row above (`up`) or below the record `at` of those unfolded, if there is a row.
pub(crate) fn row_from(cites: &[Cite], at: usize, up: bool, w: usize) -> Option<usize> {
    let (cols, _) = columns(cites, w);
    let last = cites.len().checked_sub(1)?;
    match up {
        true => at.checked_sub(cols),
        false => (at / cols < last / cols).then(|| (at + cols).min(last)),
    }
}

impl Tui {
    /// The rows under the sentence of `e` when it cites too much to show at once: folded, or what
    /// is unfolded of it under the cursor. `bar` leads each row.
    pub(super) fn cited(
        &self,
        e: &Entry,
        selected: bool,
        bar: &Span<'static>,
        w: usize,
        s: Sty,
    ) -> Option<Vec<Line<'static>>> {
        let fold = folded(e, w, self.lang)?;
        let at = self.log.cite.min(e.cites.len() - 1);
        let look = |k: usize| match selected && k == at {
            true => s.dim.patch(self.cursor(s)),
            false => s.dim,
        };
        let row = || vec![bar.clone(), span(" ".repeat(LEFT - 1), s.base)];
        let ink = if e.signer == Signer::Captain {
            s.bold
        } else {
            s.dim
        };
        let sig = span(signature(&e.signer), ink);
        // while something is typed the key is the box's
        let named = selected && !self.typing();
        if selected && self.log.unfolded {
            return Some(self.unfolded_cites(e, at, named, &row, &look, sig, w, s));
        }
        let mut line = row();
        let count = counted(e.cites.len(), self.lang);
        let room = w.saturating_sub(LEFT + 1 + width(&count));
        for (k, c) in e.cites.iter().take(fold.shown).enumerate() {
            line.push(span(fit(&label(c), room), look(k)));
            line.push(span(" ", s.base));
        }
        line.push(span(count, s.dim));
        if let Some(does) = fold.hint.filter(|_| named) {
            line.push(span(APART, s.base));
            line.push(span(KEY, s.bold));
            line.push(span(does, s.dim));
        }
        if fold.signed {
            line.push(span("  ", s.base));
            line.push(sig);
            return Some(vec![Line::from(line)]);
        }
        let mut signed = row();
        signed.push(sig);
        Some(vec![Line::from(line), Line::from(signed)])
    }

    #[allow(clippy::too_many_arguments)]
    fn unfolded_cites(
        &self,
        e: &Entry,
        at: usize,
        named: bool,
        row: &dyn Fn() -> Vec<Span<'static>>,
        look: &dyn Fn(usize) -> Style,
        sig: Span<'static>,
        w: usize,
        s: Sty,
    ) -> Vec<Line<'static>> {
        let n = e.cites.len();
        let mut head = row();
        head.push(span(self.lang.view.record_at(&(at + 1), &n), s.dim));
        let key = [
            span(APART, s.base),
            span(KEY, s.bold),
            span(format!(" {}", self.lang.keys.fold), s.dim),
        ];
        let wide = |spans: &[Span]| spans.iter().map(|sp| width(&sp.content)).sum::<usize>();
        if named && wide(&head) + wide(&key) <= w {
            head.extend(key);
        }
        let mut out = vec![Line::from(head)];
        // the row under the cursor stays in the middle until an end is reached
        let (cols, cell) = columns(&e.cites, w);
        let all = n.div_ceil(cols);
        let lines = self.log.rows.clamp(1, ROWS).min(all);
        let top = (at / cols).saturating_sub(lines / 2).min(all - lines);
        for r in top..top + lines {
            let mut line = row();
            for (k, c) in e.cites.iter().enumerate().skip(r * cols).take(cols) {
                let text = fit(&label(c), cell);
                let pad = cell - width(&text) + GAP;
                line.push(span(text, look(k)));
                line.push(span(" ".repeat(pad), s.base));
            }
            out.push(Line::from(line));
        }
        let mut foot = row();
        let below = all - top - lines;
        if below > 0 {
            let more = span(self.lang.view.below(&below), s.dim);
            if LEFT + wide(&[more.clone(), sig.clone()]) + GAP <= w {
                foot.push(more);
                foot.push(span(" ".repeat(GAP), s.base));
            }
        }
        foot.push(sig);
        out.push(Line::from(foot));
        out
    }
}
