//! The trees the World and Thread views list, built from the Canon and a ledger snapshot. Pure
//! functions: the views only walk the rows.

use std::collections::{BTreeMap, BTreeSet};

use theseus_canon::{Bundle, Concept};
use theseus_ledger::{EntryId, TaskId};

use crate::git::Change;
use crate::reader::{Ended, Entry, Snapshot, Watch};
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

// ── Thread: Vision ▸ Epoch ▸ Voyage, and the Tasks that serve them ──────────────

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Node {
    Goal(String),
    Task(TaskId),
    /// Everything whose thread does not reach a goal on the tree.
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadRow {
    /// Tree glyphs to the left of the node (`│ ├ `).
    pub prefix: String,
    pub node: Node,
    /// A Task that serves a concept off the tree reaches the tree through it.
    pub via: Option<String>,
}

fn is_goal(c: &Concept) -> bool {
    c.is_vision() || c.is_type("Goal")
}

/// Horizon order for siblings: epochs before voyages, then by path.
fn goal_rank(c: &Concept) -> (u8, String) {
    let h = match c.horizon.as_deref() {
        _ if c.is_vision() => 0,
        Some("epoch") => 1,
        Some("voyage") => 2,
        _ => 3,
    };
    (h, c.id.to_string())
}

/// The nearest goal on the thread above `id` (itself excluded), or `None` when the thread never
/// reaches one.
fn goal_above(bundle: &Bundle, id: &str) -> Option<String> {
    let why = bundle.why(id)?;
    why.hops
        .iter()
        .find(|h| bundle.read(h.to.as_str()).is_some_and(is_goal))
        .map(|h| h.to.to_string())
}

/// Whether what `serves` names is a World that nobody has written yet: the talk before a first goal
/// hangs under nothing, and that is no broken thread.
pub(crate) fn before_a_world(bundle: &Bundle, serves: &str) -> bool {
    serves == "world.md"
        && bundle.broken_page().is_none()
        && !bundle.concepts().any(|c| c.is_type("World") || is_goal(c))
}

pub fn thread_rows(bundle: &Bundle, snap: &Snapshot) -> Vec<ThreadRow> {
    let mut children: BTreeMap<Node, Vec<(Node, Option<String>)>> = BTreeMap::new();
    let mut roots: Vec<Node> = Vec::new();
    let mut goals: Vec<&Concept> = bundle.concepts().filter(|c| is_goal(c)).collect();
    goals.sort_by_key(|c| goal_rank(c));
    for g in &goals {
        let node = Node::Goal(g.id.to_string());
        if g.is_vision() {
            roots.push(node);
        } else {
            let parent = goal_above(bundle, g.id.as_str()).map_or(Node::Broken, Node::Goal);
            children.entry(parent).or_default().push((node, None));
        }
    }
    let known = |t: &TaskId| !snap.talks.contains(t) && snap.task(*t).is_some();
    for t in snap.tasks.iter() {
        if snap.talks.contains(&t.id) && before_a_world(bundle, &t.serves) {
            continue;
        }
        let (parent, via) = match t.parent.filter(known) {
            Some(p) => (Node::Task(p), None),
            None => match bundle.read(&t.serves) {
                Some(c) if is_goal(c) => (Node::Goal(t.serves.clone()), None),
                Some(c) => {
                    let via = Some(c.title.clone().unwrap_or_else(|| t.serves.clone()));
                    (
                        goal_above(bundle, &t.serves).map_or(Node::Broken, Node::Goal),
                        via,
                    )
                }
                None => (
                    Node::Broken,
                    Some(format!("{} (not written down)", t.serves)),
                ),
            },
        };
        children
            .entry(parent)
            .or_default()
            .push((Node::Task(t.id), via));
    }
    if children.contains_key(&Node::Broken) {
        roots.push(Node::Broken);
    }
    let mut rows = Vec::new();
    for root in roots {
        flatten(&mut children, root, None, "", "", &mut rows);
    }
    rows
}

fn flatten(
    children: &mut BTreeMap<Node, Vec<(Node, Option<String>)>>,
    node: Node,
    via: Option<String>,
    lead: &str,
    rest: &str,
    rows: &mut Vec<ThreadRow>,
) {
    let kids = children.remove(&node).unwrap_or_default();
    rows.push(ThreadRow {
        prefix: lead.to_owned(),
        node,
        via,
    });
    let n = kids.len();
    for (i, (kid, via)) in kids.into_iter().enumerate() {
        let last = i + 1 == n;
        let lead = format!("{rest}{}", if last { "└ " } else { "├ " });
        let rest = format!("{rest}{}", if last { "  " } else { "│ " });
        flatten(children, kid, via, &lead, &rest, rows);
    }
}

// ── Log: watches ────────────────────────────────────────────────────────────────

/// Something that happened in a watch, by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    /// In the snapshot's log.
    Entry(usize),
    /// In the World's changes, as git remembers them. The logbook has no word of it.
    Change(usize),
    /// In the snapshot's work that is over, which no entry says either.
    Ended(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchGroup {
    /// `YYYY-MM-DD`, UTC.
    pub day: String,
    pub watch: Watch,
    /// The log's entries in the order written, and among them by time the World's changes and
    /// the work that ended.
    pub items: Vec<Item>,
}

impl WatchGroup {
    /// `Dec 19` for 2026-12-19.
    pub fn label(&self) -> String {
        when::label(&self.day)
    }
}

/// The watches in the order they began; a watch is a UTC day and day or night. An entry knows its
/// watch; anything else belongs to the night when Theseus slept at the time (`nights`).
/// `changes` and `ended` are oldest first.
pub fn watches(
    log: &[Entry],
    changes: &[Change],
    ended: &[Ended],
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
    let watch = |at: &str| {
        let asleep = |(from, to): &(String, Option<String>)| {
            from.as_str() <= at && to.as_ref().is_none_or(|to| at <= to.as_str())
        };
        match nights.iter().any(asleep) {
            true => Watch::Night,
            false => Watch::Day,
        }
    };
    let mut changes = changes.iter().enumerate().peekable();
    let mut ended = ended.iter().enumerate().peekable();
    // the next of both that came before `until`, the older one first
    let mut next = |until: Option<&str>| {
        let c = changes.peek().map(|(_, c)| c.at.as_str());
        let e = ended.peek().map(|(_, e)| e.at.as_str());
        let work_first = e.is_some_and(|e| c.is_none_or(|c| e <= c));
        let at = if work_first { e } else { c }?;
        if until.is_some_and(|until| at >= until) {
            return None;
        }
        Some(match work_first {
            true => ended
                .next()
                .map(|(k, e)| (e.day(), &e.at, Item::Ended(k)))?,
            false => changes
                .next()
                .map(|(k, c)| (c.day(), &c.at, Item::Change(k)))?,
        })
    };
    for (i, e) in log.iter().enumerate() {
        while let Some((day, at, item)) = next(Some(&e.at)) {
            put(day, watch(at), item);
        }
        put(e.day(), e.watch, Item::Entry(i));
    }
    while let Some((day, at, item)) = next(None) {
        put(day, watch(at), item);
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
