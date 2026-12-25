//! What the World and the Log list, built from the Canon and a ledger snapshot. Pure
//! functions: the views only walk the rows.

use std::collections::{BTreeMap, BTreeSet};

use theseus_canon::{Bundle, Concept};
use theseus_ledger::EntryId;

use crate::git::Change;
use crate::reader::{Entry, Watch};
use crate::when;

// ── World: the Canon by type ────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorldRow {
    Group {
        ty: String,
        count: usize,
        open: bool,
    },
    Concept {
        id: String,
    },
}

/// Identity first, then the thread, the ontology, the designs and decisions, then the rest.
const TYPE_ORDER: [&str; 11] = [
    "World",
    "Vision",
    "Charter",
    "Principle",
    "Philosophy",
    "Non-Goal",
    "Goal",
    "Way",
    "Ontology",
    "Design",
    "Decision",
];

pub const UNTYPED: &str = "(untyped)";

fn type_rank(ty: &str) -> (usize, String) {
    (
        TYPE_ORDER
            .iter()
            .position(|t| *t == ty)
            .unwrap_or(TYPE_ORDER.len()),
        ty.to_owned(),
    )
}

pub fn world_rows(bundle: &Bundle, closed: &BTreeSet<String>) -> Vec<WorldRow> {
    let mut groups: BTreeMap<(usize, String), Vec<&Concept>> = BTreeMap::new();
    for c in bundle.concepts() {
        let ty = c.ty.clone().unwrap_or_else(|| UNTYPED.into());
        groups.entry(type_rank(&ty)).or_default().push(c);
    }
    let mut rows = Vec::new();
    for ((_, ty), concepts) in groups {
        let open = !closed.contains(&ty);
        rows.push(WorldRow::Group {
            ty,
            count: concepts.len(),
            open,
        });
        if open {
            rows.extend(concepts.iter().map(|c| WorldRow::Concept {
                id: c.id.to_string(),
            }));
        }
    }
    rows
}

/// Horizon order for siblings: epochs before voyages, then by path.
pub(crate) fn goal_rank(c: &Concept) -> (u8, String) {
    let h = match c.horizon.as_deref() {
        _ if c.is_vision() => 0,
        Some("epoch") => 1,
        Some("voyage") => 2,
        _ => 3,
    };
    (h, c.id.to_string())
}

/// Whether what `serves` names is a World that nobody has written yet: the talk before a first goal
/// hangs under nothing, and that is no broken thread.
pub(crate) fn before_a_world(bundle: &Bundle, serves: &str) -> bool {
    serves == "world.md"
        && bundle.broken_page().is_none()
        && !bundle
            .concepts()
            .any(|c| c.is_type("World") || c.is_vision() || c.is_type("Goal"))
}

// ── Log: watches ────────────────────────────────────────────────────────────────

/// Something that happened in a watch, by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    /// In the snapshot's log.
    Entry(usize),
    /// In the World's changes, as git remembers them. The logbook has no word of it.
    Change(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchGroup {
    /// `YYYY-MM-DD`, UTC.
    pub day: String,
    pub watch: Watch,
    /// The log's entries in the order written, and the World's changes among them by time.
    pub items: Vec<Item>,
}

impl WatchGroup {
    /// `Dec 19` for 2026-12-19.
    pub fn label(&self) -> String {
        when::label(&self.day)
    }
}

/// The watches in the order they began; a watch is a UTC day and day or night. An entry knows its
/// watch; a change of the World belongs to the night when Theseus slept at the time (`nights`).
/// `changes` are oldest first.
pub fn watches(
    log: &[Entry],
    changes: &[Change],
    nights: &[(String, Option<String>)],
) -> Vec<WatchGroup> {
    let mut out: Vec<WatchGroup> = Vec::new();
    let mut put = |day: &str, watch: Watch, item: Item| match out
        .iter_mut()
        .find(|w| w.day == day && w.watch == watch)
    {
        Some(w) => w.items.push(item),
        None => out.push(WatchGroup {
            day: day.to_owned(),
            watch,
            items: vec![item],
        }),
    };
    let night = |c: &Change| {
        let asleep = |(from, to): &(String, Option<String>)| {
            *from <= c.at && to.as_ref().is_none_or(|to| c.at <= *to)
        };
        if nights.iter().any(asleep) {
            Watch::Night
        } else {
            Watch::Day
        }
    };
    let mut changes = changes.iter().enumerate().peekable();
    for (i, e) in log.iter().enumerate() {
        while let Some((k, c)) = changes.next_if(|(_, c)| c.at < e.at) {
            put(c.day(), night(c), Item::Change(k));
        }
        put(e.day(), e.watch, Item::Entry(i));
    }
    for (k, c) in changes {
        put(c.day(), night(c), Item::Change(k));
    }
    out
}

/// Which entries were corrected, and by which later entries.
pub fn corrections(log: &[Entry]) -> BTreeMap<EntryId, Vec<EntryId>> {
    let mut out: BTreeMap<EntryId, Vec<EntryId>> = BTreeMap::new();
    for e in log {
        if let Some(of) = e.corrects {
            out.entry(of).or_default().push(e.id);
        }
    }
    out
}
