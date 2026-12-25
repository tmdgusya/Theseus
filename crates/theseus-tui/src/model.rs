//! The trees the World and Thread views list, built from the Canon and a ledger snapshot. Pure
//! functions: the views only walk the rows.

use std::collections::{BTreeMap, BTreeSet};

use theseus_canon::{Bundle, Concept};
use theseus_ledger::{EntryId, TaskId};

use crate::reader::{Entry, Snapshot, Watch};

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
const TYPE_ORDER: [&str; 10] = [
    "World",
    "Vision",
    "Charter",
    "Principle",
    "Philosophy",
    "Non-Goal",
    "Goal",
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
    let known: BTreeSet<TaskId> = snap.tasks.iter().map(|t| t.id).collect();
    for t in &snap.tasks {
        // work that came out of a conversation hangs under the goal it serves
        let under = |p: &TaskId| known.contains(p) && !snap.talks.contains(p);
        let (parent, via) = match t.parent.filter(under) {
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
                    Some(format!("{} (not in the Canon)", t.serves)),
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
        flatten(&children, root, None, "", "", &mut rows);
    }
    rows
}

fn flatten(
    children: &BTreeMap<Node, Vec<(Node, Option<String>)>>,
    node: Node,
    via: Option<String>,
    lead: &str,
    rest: &str,
    rows: &mut Vec<ThreadRow>,
) {
    let kids = children.get(&node).cloned().unwrap_or_default();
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchGroup {
    /// `YYYY-MM-DD`, UTC.
    pub day: String,
    pub watch: Watch,
    /// Indices into the snapshot's log, in the order written.
    pub entries: Vec<usize>,
}

impl WatchGroup {
    /// `Dec 19` for 2026-12-19.
    pub fn label(&self) -> String {
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let month = self.day.get(5..7).and_then(|m| m.parse::<usize>().ok());
        let day = self.day.get(8..10).and_then(|d| d.parse::<u32>().ok());
        match (month.and_then(|m| MONTHS.get(m.wrapping_sub(1))), day) {
            (Some(m), Some(d)) => format!("{m} {d}"),
            _ => self.day.clone(),
        }
    }
}

/// The watches in the order they began; a watch is a UTC day and day or night.
pub fn watches(log: &[Entry]) -> Vec<WatchGroup> {
    let mut out: Vec<WatchGroup> = Vec::new();
    for (i, e) in log.iter().enumerate() {
        match out
            .iter_mut()
            .find(|w| w.day == e.day() && w.watch == e.watch)
        {
            Some(w) => w.entries.push(i),
            None => out.push(WatchGroup {
                day: e.day().to_owned(),
                watch: e.watch,
                entries: vec![i],
            }),
        }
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
