//! A pick takes the words of its card: a rule that work is held to, a brief that a crew is told. It
//! counts only once all of them were on the screen, since they came or changed. Until then Enter
//! brings those that were not (`ChatScroll::hidden`, `Session::hidden`). Of a card higher than the
//! window it is enough to have gone through it.

use std::borrow::Borrow;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use super::chat::Said;

pub(super) struct Card {
    id: (u8, i64),
    pub rows: Range<usize>,
}

/// The cards among `rows` with a choice that takes their words: each from the knot it hangs on
/// down to the first bare row below its choices. All from `goal` on is one, about the first goal.
pub(super) fn cards(rows: &[Said], goal: Option<(usize, (u8, i64))>) -> Vec<Card> {
    let mut out: Vec<Card> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let Some(id) = row.card else { continue };
        if out.last().is_some_and(|c| c.rows.contains(&i)) {
            continue;
        }
        let head = rows[..=i].iter().rposition(Said::begins_card);
        let ends = |r: &Said| r.is_bare() || r.begins_card();
        let below = rows[i + 1..].iter().position(ends);
        let end = below.map_or(rows.len(), |n| i + 1 + n);
        out.push(Card {
            id,
            rows: head.unwrap_or(0)..end,
        });
    }
    out.extend(goal.filter(|(g, _)| *g < rows.len()).map(|(g, id)| Card {
        id,
        rows: g..rows.len(),
    }));
    out
}

/// The cards among the `rows` of a page of work, whose choices stand at its foot: each has the rows
/// that say what they are about.
pub(super) fn about(rows: &[&Said]) -> Vec<Card> {
    let mut out: Vec<Card> = Vec::new();
    for (i, id) in (rows.iter().enumerate()).filter_map(|(i, r)| Some((i, r.about?))) {
        match out.last_mut() {
            Some(card) if card.id == id && card.rows.end == i => card.rows.end += 1,
            _ => out.push(Card { id, rows: i..i + 1 }),
        }
    }
    out
}

/// The card with the choice in row `picked`.
pub(super) fn card_at(cards: &[Card], picked: usize) -> Option<&Card> {
    cards.iter().find(|c| c.rows.contains(&picked))
}

/// What the choices of the card `id` are about.
pub(super) fn card_of(cards: &[Card], id: (u8, i64)) -> Option<&Card> {
    cards.iter().find(|c| c.id == id)
}

/// What of the cards in the talk was on the screen, as they read now.
#[derive(Default)]
pub(crate) struct WasRead {
    rows: HashSet<u64>,
    /// The cards of the last frame that have no other rows.
    all: HashSet<(u8, i64)>,
    /// The rows of the card whose words the pick takes, for a walk to look for on the screen.
    #[cfg(any(test, feature = "walk"))]
    pub taken: Vec<ratatui::text::Line<'static>>,
}

impl WasRead {
    /// Takes in a frame with the rows `in_sight`. What is on no card any more is forgotten.
    /// `takes`: the card whose words the pick would take.
    pub(super) fn drawn<R: Borrow<Said>>(
        &mut self,
        rows: &[R],
        cards: &[Card],
        in_sight: Range<usize>,
        takes: Option<&Card>,
    ) {
        let mut now = HashSet::new();
        let mut not = HashSet::new();
        for card in cards {
            for (i, mark) in marks(rows, card) {
                if in_sight.contains(&i) || self.rows.contains(&mark) {
                    now.insert(mark);
                } else {
                    not.insert(card.id);
                }
            }
        }
        self.rows = now;
        self.all = cards.iter().map(|c| c.id).collect();
        self.all.retain(|id| !not.contains(id));
        #[cfg(any(test, feature = "walk"))]
        {
            let of = |c: &Card| rows[c.rows.clone()].iter().map(|r| r.borrow().line());
            self.taken = takes.map_or_else(Vec::new, |c| of(c).collect());
        }
        #[cfg(not(any(test, feature = "walk")))]
        let _ = takes;
    }

    /// Whether all of the card `id` was, by the last frame.
    pub(crate) fn whole(&self, id: (u8, i64)) -> bool {
        self.all.contains(&id)
    }

    /// The words of the card `id` are others from now on.
    pub(crate) fn changes(&mut self, id: (u8, i64)) {
        self.all.remove(&id);
    }

    /// The first row of `card` that was not on the screen yet.
    pub(super) fn unread<R: Borrow<Said>>(&self, rows: &[R], card: &Card) -> Option<usize> {
        let mut marks = marks(rows, card);
        Some(marks.find(|(_, m)| !self.rows.contains(m))?.0)
    }
}

/// The row to put on top of a window of `height` rows so that `card` goes on from `new`: all of it
/// is in sight if it fits, with a row to spare for what may be below.
pub(super) fn goes_on(card: &Card, new: usize, height: usize) -> usize {
    let (start, n) = (card.rows.start, card.rows.len());
    match n < height {
        true => start.saturating_sub((height - 1 - n) / 2),
        false => new - usize::from(new > start && height > 3),
    }
}

/// Each row of `card`, and what tells it from every other: its card, its place there, its words.
fn marks<'a, R: Borrow<Said>>(
    rows: &'a [R],
    card: &'a Card,
) -> impl Iterator<Item = (usize, u64)> + 'a {
    card.rows.clone().map(|i| {
        let mut mark = DefaultHasher::new();
        (card.id, i - card.rows.start).hash(&mut mark);
        rows[i].borrow().says(&mut mark);
        (i, mark.finish())
    })
}
