//! `theseus why` for planks: from a plank version back to the improvement that wrote it, its
//! gates, its practice, and the real executions that motivated it (Fantasy.tla
//! AppliedIsTraceable). Where the thread ends, it says so.

use std::fmt;

use theseus_ledger::ExecutionId;

use crate::gate::{GateKind, GateRun};
use crate::model::{EventBody, Improvement};
use crate::store::{Plank, Store};
use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq)]
pub struct Lineage {
    pub plank: Plank,
    /// The improvement that wrote this version, applying it or rolling it back. `None`: a seed
    /// plank, as the ship was built.
    pub improvement: Option<Improvement>,
    /// This version is the improvement's rollback, not its apply.
    pub rollback: bool,
    pub gates: Vec<GateRun>,
}

pub fn lineage(store: &Store, name: &str, version: u32) -> Result<Lineage> {
    let plank = store
        .plank(name, version)?
        .ok_or_else(|| Error::Invalid(format!("no plank {name}@v{version}")))?;
    let Some(id) = plank.improvement else {
        return Ok(Lineage {
            plank,
            improvement: None,
            rollback: false,
            gates: Vec::new(),
        });
    };
    let imp = store.improvement(id)?;
    let rollback = imp
        .events
        .iter()
        .any(|e| matches!(e.body, EventBody::RolledBack { version: Some(v), .. } if v == version));
    Ok(Lineage {
        plank,
        improvement: Some(imp),
        rollback,
        gates: store.gate_runs(id)?,
    })
}

/// The lineage of each plank in an execution's plank set that this store wrote: rigging planks
/// by version, and the hull or keel commit its `binary` was built from.
pub fn planks_of(store: &Store, execution: ExecutionId) -> Result<Vec<Lineage>> {
    let e = store.ledger().execution(execution)?;
    let mut out = Vec::new();
    for (name, value) in &e.plank_set.0 {
        let version = value.strip_prefix('v').and_then(|v| v.parse::<u32>().ok());
        if let Some(v) = version
            && store.plank(name, v)?.is_some()
        {
            out.push(lineage(store, name, v)?);
        }
    }
    if let Some(binary) = e.plank_set.0.get("binary")
        && let Some(p) = store.landed_at(binary)?
    {
        out.push(lineage(store, &p.name, p.version)?);
    }
    Ok(out)
}

impl fmt::Display for Lineage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let p = &self.plank;
        write!(f, "{}@v{} · {}", p.name, p.version, p.layer)?;
        match (&p.content, p.restores) {
            (None, _) => write!(f, " · retired")?,
            (Some(_), Some(r)) => write!(f, " · restores v{r}")?,
            (Some(c), None) if p.layer != crate::Layer::Rigging => write!(f, " · commit {c}")?,
            _ => {}
        }
        writeln!(f, " · {}", p.at)?;
        let Some(imp) = &self.improvement else {
            return writeln!(f, "  ◀ seed plank, as the ship was built");
        };
        if self.rollback {
            let why = imp.events.iter().find_map(|e| match e.body {
                EventBody::Regressed { post, baseline } => Some(format!(
                    "real runs on it succeeded {post}, against {baseline} before"
                )),
                _ => None,
            });
            writeln!(
                f,
                "  ◀ rollback of {} \"{}\": {}",
                imp.id,
                imp.title,
                why.unwrap_or_else(|| "regressed".into())
            )?;
        } else {
            writeln!(f, "  ◀ {} \"{}\" ({})", imp.id, imp.title, imp.stage)?;
        }
        let field = |f: &mut fmt::Formatter<'_>, name: &str, value: String| {
            writeln!(f, "     {name:<10}{value}")
        };
        field(f, "expected", imp.expected.clone())?;
        field(f, "author", imp.author.to_string())?;
        let gates: Vec<String> = self.gates.iter().map(gate_text).collect();
        field(
            f,
            "gate",
            if gates.is_empty() {
                "none run".into()
            } else {
                gates.join(" · ")
            },
        )?;
        if let Some(p) = imp.approval() {
            field(f, "approved", format!("by the sovereign in {p}"))?;
        }
        let practice: Vec<String> = imp.practice.iter().map(ToString::to_string).collect();
        field(
            f,
            "practice",
            if practice.is_empty() {
                "none".into()
            } else {
                practice.join(", ")
            },
        )?;
        let motive: Vec<String> = imp.motivated_by.iter().map(ToString::to_string).collect();
        field(f, "motive", motive.join(", "))
    }
}

fn gate_text(g: &GateRun) -> String {
    let verdict = if g.pass { "passed" } else { "failed" };
    match g.gate {
        GateKind::Canary if g.pass => "canary clean".into(),
        GateKind::Canary => "canary leaked".into(),
        GateKind::Exam => match g.exam {
            Some((c, b)) => format!(
                "exam {c} (baseline {b}, {:+})",
                i64::from(c.passed) - i64::from(b.passed)
            ),
            None => format!("exam {verdict}"),
        },
        GateKind::Tests => format!("tests {verdict}"),
        GateKind::Tlc => format!("TLC {verdict}"),
        GateKind::Auditor => format!(
            "auditor {} {}",
            g.auditor.as_ref().map_or("?", |m| m.as_str()),
            if g.pass { "approved" } else { "objected" }
        ),
    }
}
