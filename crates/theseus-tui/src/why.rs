//! `theseus why` as the Log view unfolds it: from a cited record up Ariadne's thread, through the
//! execution, its run and Task, and the Canon path from the Task's concept to the Vision. Where
//! the thread breaks, the chain says so in a line of its own; it never fills a gap.

use std::collections::BTreeSet;

use rusqlite::Connection;
use theseus_canon::{Bundle, Concept, ThreadEnd};
use theseus_ledger::{ExecutionId, Origin, Ref, Seq};

use crate::reader::{self, Cite, Signer, Task, Watch, short};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// The record itself.
    Head,
    /// A field of the record above: `label  value`.
    Field,
    /// One knot up the thread.
    Hop,
    /// The Task the work served.
    Task,
    /// The top of the thread: the Vision.
    Vision,
    /// Where the thread breaks, or a record that does not exist.
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub depth: u16,
    pub mark: Mark,
    pub label: String,
    pub text: String,
}

/// The chain for one citation. Without a ledger connection only the citation itself is known.
pub fn chain(conn: Option<&Connection>, bundle: &Bundle, cite: &Cite) -> Vec<Line> {
    let mut w = Why {
        conn,
        bundle,
        seen: BTreeSet::new(),
        out: Vec::new(),
    };
    match conn {
        None => w.push(
            0,
            Mark::Broken,
            "",
            format!("{cite} — the ledger cannot be read"),
        ),
        Some(_) => w.cite(cite, 0),
    }
    w.out
}

/// The Canon alone: the path from concept `id` up to the Vision, or where it breaks.
pub fn concept(bundle: &Bundle, id: &str) -> Vec<Line> {
    let mut w = Why {
        conn: None,
        bundle,
        seen: BTreeSet::new(),
        out: Vec::new(),
    };
    w.thread(id, None, 0);
    w.out
}

/// What a concept is on the thread: Vision, Epoch, Voyage, or its OKF type.
pub fn kind(c: &Concept) -> String {
    if c.is_vision() {
        return "Vision".into();
    }
    if c.is_type("Goal")
        && let Some(h) = &c.horizon
    {
        let mut s = h.clone();
        s[..1].make_ascii_uppercase();
        return s;
    }
    c.ty.clone().unwrap_or_else(|| "concept".into())
}

pub fn title(c: &Concept) -> &str {
    c.title.as_deref().unwrap_or(c.id.as_str())
}

struct Why<'a> {
    conn: Option<&'a Connection>,
    bundle: &'a Bundle,
    /// Records already unfolded, so a shared ancestor appears once.
    seen: BTreeSet<String>,
    out: Vec<Line>,
}

impl Why<'_> {
    fn push(&mut self, depth: u16, mark: Mark, label: &str, text: impl Into<String>) {
        self.out.push(Line {
            depth,
            mark,
            label: label.to_owned(),
            text: text.into(),
        });
    }

    fn cite(&mut self, cite: &Cite, depth: u16) {
        match cite {
            Cite::Ref(r) => self.reference(*r, depth),
            Cite::Task(id) => match self.conn.and_then(|c| reader::task(c, *id)) {
                Some(t) => self.task(&t, depth),
                None => self.push(
                    depth,
                    Mark::Broken,
                    "",
                    format!("{id} — not in this ledger"),
                ),
            },
            Cite::Other(s) => self.push(
                depth,
                Mark::Broken,
                "",
                format!("{s} — not a record this ledger keeps"),
            ),
        }
    }

    fn reference(&mut self, r: Ref, depth: u16) {
        match r {
            Ref::Exec(id) => self.execution(id, None, depth),
            Ref::Call(id, seq) => self.execution(id, Some(seq), depth),
            Ref::Petition(id) => {
                let Some(p) = self.conn.and_then(|c| reader::petition(c, id)) else {
                    return self.push(
                        depth,
                        Mark::Broken,
                        "",
                        format!("{id} — not in this ledger"),
                    );
                };
                let state = match &p.answered_at {
                    Some(at) => format!("answered {}", clock(at)),
                    None => "needs you".into(),
                };
                self.push(depth, Mark::Head, "", format!("{id} · {state}"));
                self.push(depth, Mark::Field, "question", p.question.clone());
                if let Some(a) = &p.answer {
                    self.push(depth, Mark::Field, "answer", a.clone());
                }
                self.push(
                    depth,
                    Mark::Hop,
                    "",
                    format!("asked by {}#{}", p.execution, p.seq),
                );
                self.execution(p.execution, Some(p.seq), depth + 1);
            }
            Ref::Log(id) => {
                if !self.seen.insert(id.to_string()) {
                    return self.push(depth, Mark::Head, "", format!("{id} (above)"));
                }
                let Some(e) = self.conn.and_then(|c| reader::entry(c, id)) else {
                    return self.push(
                        depth,
                        Mark::Broken,
                        "",
                        format!("{id} — not in this ledger"),
                    );
                };
                let watch = if e.watch == Watch::Night {
                    "night watch"
                } else {
                    "day watch"
                };
                let signer = match &e.signer {
                    Signer::Captain => "Captain".to_owned(),
                    Signer::Crew(s) => s.clone(),
                };
                let dream = if e.dream { " · ☾" } else { "" };
                self.push(
                    depth,
                    Mark::Head,
                    "",
                    format!(
                        "{id} · {} {} · {watch} · {} · {signer}{dream}",
                        e.day(),
                        e.time(),
                        e.kind
                    ),
                );
                self.push(depth, Mark::Field, "text", e.text.clone());
                if let Some(of) = e.corrects {
                    self.push(depth, Mark::Field, "corrects", of.to_string());
                }
                for c in &e.cites {
                    self.push(depth, Mark::Hop, "", format!("cites {c}"));
                    self.cite(c, depth + 1);
                }
            }
        }
    }

    fn execution(&mut self, id: ExecutionId, seq: Option<Seq>, depth: u16) {
        let Some(conn) = self.conn else { return };
        let Some(e) = reader::execution(conn, id) else {
            return self.push(
                depth,
                Mark::Broken,
                "",
                format!("{id} — not in this ledger"),
            );
        };
        if let Some(seq) = seq {
            match reader::call(conn, id, seq) {
                Some(c) => {
                    let result = c
                        .result
                        .map(|r| format!(" → {}", short(&r.to_string(), 48)))
                        .unwrap_or_default();
                    self.push(
                        depth,
                        Mark::Head,
                        "",
                        format!(
                            "{id}#{seq} · {} · {} · {}{result}",
                            c.name, c.grade, c.state
                        ),
                    );
                }
                None => {
                    let held = match reader::petition_at(conn, id, seq) {
                        Some(p) if p.answer.is_none() => "held until you answer; it has not run",
                        Some(_) => "answered; it runs when the execution resumes",
                        None => "not in the journal yet",
                    };
                    self.push(depth, Mark::Head, "", format!("{id}#{seq} · {held}"));
                }
            }
        }
        if !self.seen.insert(id.to_string()) {
            return self.push(depth, Mark::Head, "", format!("{id} (above)"));
        }
        let waits = reader::waits(conn, id);
        let state = if waits {
            "needs you".to_owned()
        } else {
            e.status.to_string()
        };
        let origin = match e.origin {
            Origin::Dream => " · ☾ dream",
            Origin::Gate => " · gate",
            Origin::Waking => "",
        };
        let crew = match &e.model {
            Some(m) => format!("{} · {m}", e.role),
            None => e.role.clone(),
        };
        let when = match e.ended_at.as_deref() {
            Some(end) => format!("{} → {}", clock(&e.started_at), clock(end)),
            None => format!("since {}", clock(&e.started_at)),
        };
        self.push(
            depth,
            if seq.is_some() {
                Mark::Field
            } else {
                Mark::Head
            },
            if seq.is_some() { "exec" } else { "" },
            format!("{id} · {state}{origin} · {crew} · {when}"),
        );
        let planks: Vec<String> = e
            .plank_set
            .iter()
            .map(|(k, v)| format!("{k}@{v}"))
            .collect();
        self.push(
            depth,
            Mark::Field,
            "planks",
            if planks.is_empty() {
                "—".into()
            } else {
                planks.join(" · ")
            },
        );
        let calls = reader::calls(conn, id);
        let shown: Vec<String> = calls
            .iter()
            .take(6)
            .map(|c| format!("#{} {}", c.seq, c.name))
            .collect();
        let more = calls.len().saturating_sub(6);
        let more = if more > 0 {
            format!(" · {more} more")
        } else {
            String::new()
        };
        self.push(
            depth,
            Mark::Field,
            "journal",
            match calls.len() {
                0 => "no calls yet".to_owned(),
                1 => format!("1 call · {}", shown.join(" · ")),
                n => format!("{n} calls · {}{more}", shown.join(" · ")),
            },
        );
        if let Some(s) = e.summary() {
            self.push(depth, Mark::Field, "outcome", s);
        }
        match reader::run_of(conn, id) {
            Some((run, task)) => {
                let state = match (&run.stop, run.ended) {
                    (Some(stop), _) => format!("ended ({stop})"),
                    (None, true) => "ended".into(),
                    (None, false) if waits => "needs you".into(),
                    (None, false) => "running".into(),
                };
                self.push(
                    depth,
                    Mark::Hop,
                    "",
                    format!("run/{} · {state} · {}", run.id, run.model),
                );
                if let Some(world) = run.world.as_deref().filter(|w| !same_dir(w, self.bundle)) {
                    let shown = self.bundle.root().display().to_string();
                    self.push(
                        depth,
                        Mark::Field,
                        "world",
                        format!("the run read {world}; shown against {shown}"),
                    );
                }
                self.task(&task, depth);
            }
            None => self.push(
                depth,
                Mark::Broken,
                "",
                format!("{id} ran outside a run: it serves no Task, and the thread stops here"),
            ),
        }
    }

    fn task(&mut self, t: &Task, depth: u16) {
        self.push(
            depth,
            Mark::Task,
            "",
            format!("Task {} · {} · {}", t.title, t.status, t.id),
        );
        self.thread(&t.serves, Some("serves"), depth);
    }

    /// The Canon path from `start` to the Vision, or exactly where it fails to get there. With
    /// `rel`, `start` itself is the first knot, reached by `rel`.
    fn thread(&mut self, start: &str, rel: Option<&'static str>, depth: u16) {
        let bundle = self.bundle;
        let Some(first) = bundle.read(start) else {
            return self.push(
                depth,
                Mark::Broken,
                "",
                format!(
                    "{start} is not a concept in this World: the thread breaks at its first knot"
                ),
            );
        };
        let why = bundle.why(start).expect("the concept exists");
        let mut knots: Vec<_> = rel.map(|r| (r, first)).into_iter().collect();
        knots.extend(
            why.hops
                .iter()
                .filter_map(|h| bundle.read(h.to.as_str()).map(|c| (h.rel.as_str(), c))),
        );
        for (rel, c) in knots {
            let mark = if c.is_vision() {
                Mark::Vision
            } else {
                Mark::Hop
            };
            self.push(
                depth,
                mark,
                "",
                format!("{rel} {} {} · {}", kind(c), title(c), c.id),
            );
        }
        match why.end {
            ThreadEnd::Vision => {}
            ThreadEnd::Unreached => {
                let visions: Vec<String> = bundle
                    .concepts()
                    .filter(|c| c.is_vision())
                    .map(|c| c.id.to_string())
                    .collect();
                self.push(
                    depth,
                    Mark::Broken,
                    "",
                    format!(
                        "the thread breaks: above {} it never reaches the Vision (this World's Vision: {})",
                        why.top(),
                        visions.join(", ")
                    ),
                );
            }
            ThreadEnd::NoVision => {
                self.push(
                    depth,
                    Mark::Broken,
                    "",
                    format!(
                        "this World has no Vision: the thread stops at {}",
                        why.top()
                    ),
                );
            }
        }
    }
}

fn same_dir(path: &str, bundle: &Bundle) -> bool {
    let canon = |p: &std::path::Path| std::fs::canonicalize(p).ok();
    canon(std::path::Path::new(path)).is_some_and(|a| Some(a) == canon(bundle.root()))
}

/// `HH:MM` of an ISO timestamp, or the text as is.
pub fn clock(at: &str) -> &str {
    at.get(11..16).unwrap_or(at)
}
