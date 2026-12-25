//! A pick takes the words of its card: a rule that work is held to, a brief that a crew is told. It
//! counts only once all of them were on the screen, since they came or changed. Until then Enter
//! brings those that were not (`ChatScroll::hidden`). Of a card higher than the window it is
//! enough to have gone through it.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use super::chat::Said;

pub(super) struct Card {
    id: (u8, i64),
    rows: Range<usize>,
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

/// The rows of the card with the choice in row `picked`.
#[cfg(any(test, feature = "walk"))]
pub(super) fn card_of(cards: &[Card], picked: usize) -> Option<Range<usize>> {
    let card = cards.iter().find(|c| c.rows.contains(&picked));
    card.map(|c| c.rows.clone())
}

/// What of the cards in the talk was on the screen, as they read now.
#[derive(Default)]
pub(crate) struct WasRead {
    rows: HashSet<u64>,
    /// The cards of the last frame that have no other rows.
    all: HashSet<(u8, i64)>,
}

impl WasRead {
    /// Takes in a frame with the rows `in_sight`. What is on no card any more is forgotten.
    pub(super) fn drawn(&mut self, rows: &[Said], cards: &[Card], in_sight: Range<usize>) {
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
    }

    /// Whether all of the card `id` was, by the last frame.
    pub(crate) fn whole(&self, id: (u8, i64)) -> bool {
        self.all.contains(&id)
    }

    /// The words of the card `id` are others from now on.
    pub(crate) fn changes(&mut self, id: (u8, i64)) {
        self.all.remove(&id);
    }

    /// The first row that was not on the screen yet of the card with the choice in row `picked`,
    /// and that card. `None`: all were, or nobody has to read it.
    pub(super) fn unread(
        &self,
        rows: &[Said],
        cards: &[Card],
        picked: usize,
    ) -> Option<(usize, Range<usize>)> {
        let card = cards.iter().find(|c| c.rows.contains(&picked))?;
        let new = marks(rows, card).find(|(_, m)| !self.rows.contains(m))?.0;
        Some((new, card.rows.clone()))
    }
}

/// Each row of `card`, and what tells it from every other: its card, its place there, its words.
fn marks<'a>(rows: &'a [Said], card: &'a Card) -> impl Iterator<Item = (usize, u64)> + 'a {
    card.rows.clone().map(|i| {
        let mut mark = DefaultHasher::new();
        (card.id, i - card.rows.start).hash(&mut mark);
        rows[i].says(&mut mark);
        (i, mark.finish())
    })
}
