use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use crate::bundle::{Bundle, Concept};
use crate::id::ConceptId;

/// Ariadne's thread, read upward. Each pair is `(up, down)`: `a up b` and `b down a` both mean
/// `b` is part of the reason `a` exists. Authors write either side, so both are followed.
const THREAD: [(&str, &str); 6] = [
    ("serves", "served_by"),
    ("part_of", "has_part"),
    ("derived_from", "derives"),
    ("embodies", "embodied_by"),
    ("grounded_in", "grounds"),
    ("produced_by", "produces"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hop {
    /// The upward name of the relation followed, even when the author wrote its inverse.
    pub rel: String,
    pub to: ConceptId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadEnd {
    /// The path ends at a Vision (or starts at one).
    Vision,
    /// The World has a Vision, but this thread never reaches it: a broken thread.
    /// The path ends at the top of what it does reach.
    Unreached,
    /// The World has no Vision. The path ends at the top of the thread.
    NoVision,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Why {
    pub start: ConceptId,
    pub hops: Vec<Hop>,
    pub end: ThreadEnd,
}

impl Why {
    pub fn top(&self) -> &ConceptId {
        self.hops.last().map_or(&self.start, |hop| &hop.to)
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.start)?;
        for hop in &self.hops {
            write!(f, " -{}-> {}", hop.rel, hop.to)?;
        }
        match self.end {
            ThreadEnd::Vision => write!(f, "  [Vision]"),
            ThreadEnd::Unreached => write!(f, "  [top of the thread; the Vision is not on it]"),
            ThreadEnd::NoVision => write!(f, "  [top of the thread; this World has no Vision]"),
        }
    }
}

impl Bundle {
    /// Why does `id` exist? The shortest path up the thread to a Vision. When no Vision is
    /// reachable, the shortest path to the farthest top: an ancestor with nothing further up,
    /// the deepest such one, first in declaration order on a tie. `None` if `id` is not a concept.
    pub fn why(&self, id: &str) -> Option<Why> {
        let start = &self.read(id)?.id;
        let mut came_from: BTreeMap<&ConceptId, (&ConceptId, &str)> = BTreeMap::new();
        let mut queue = VecDeque::from([(start, 0)]);
        let mut top: Option<(&ConceptId, usize)> = None;
        let mut last = start;
        let mut vision = None;
        while let Some((at, depth)) = queue.pop_front() {
            if self.read(at.as_str()).is_some_and(Concept::is_vision) {
                vision = Some(at);
                break;
            }
            last = at;
            let mut ups = self.up(at).peekable();
            if ups.peek().is_none() && top.is_none_or(|(_, d)| depth > d) {
                top = Some((at, depth));
            }
            for (rel, next) in ups {
                if next != start && !came_from.contains_key(next) {
                    came_from.insert(next, (at, rel));
                    queue.push_back((next, depth + 1));
                }
            }
        }
        let end = match vision {
            Some(_) => ThreadEnd::Vision,
            None if self.concepts().any(Concept::is_vision) => ThreadEnd::Unreached,
            None => ThreadEnd::NoVision,
        };
        // With no Vision and no top (the thread is a cycle), stop at the last ancestor found.
        let mut at = vision.or(top.map(|(at, _)| at)).unwrap_or(last);
        let mut hops = Vec::new();
        while let Some(&(prev, rel)) = came_from.get(at) {
            hops.push(Hop {
                rel: rel.to_owned(),
                to: at.clone(),
            });
            at = prev;
        }
        hops.reverse();
        Some(Why {
            start: start.clone(),
            hops,
            end,
        })
    }

    /// Concepts one step up the thread from `id`, in declaration order.
    fn up<'a>(
        &'a self,
        id: &'a ConceptId,
    ) -> impl Iterator<Item = (&'static str, &'a ConceptId)> + 'a {
        let forward = self.outgoing(id.as_str()).filter_map(|e| {
            THREAD
                .iter()
                .find(|(up, _)| *up == e.rel)
                .map(|(up, _)| (*up, &e.to))
        });
        let inverse = self.incoming(id.as_str()).filter_map(|e| {
            THREAD
                .iter()
                .find(|(_, down)| *down == e.rel)
                .map(|(up, _)| (*up, &e.from))
        });
        forward
            .chain(inverse)
            .filter(|(_, to)| self.read(to.as_str()).is_some())
    }
}
