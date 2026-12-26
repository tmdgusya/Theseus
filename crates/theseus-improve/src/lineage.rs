//! `theseus why` for planks: from a plank version back to the improvement that wrote it, its
//! gates, its practice, and the real executions that motivated it (Fantasy.tla
//! AppliedIsTraceable). Where the thread ends, it says so.

use std::fmt;

use theseus_lang::{Lang, padded};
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
        self.write(f, Lang::En)
    }
}

impl Lineage {
    /// In the user's language.
    pub fn said(&self, lang: Lang) -> String {
        let mut out = String::new();
        let _ = self.write(&mut out, lang);
        out
    }

    fn write(&self, f: &mut dyn fmt::Write, lang: Lang) -> fmt::Result {
        let t = &lang.lineage;
        let p = &self.plank;
        write!(f, "{}@v{} · {}", p.name, p.version, p.layer)?;
        match (&p.content, p.restores) {
            (None, _) => write!(f, " · {}", t.retired)?,
            (Some(_), Some(r)) => write!(f, " · {}", t.restores(&r))?,
            (Some(c), None) if p.layer != crate::Layer::Rigging => {
                write!(f, " · {}", t.commit(c))?;
            }
            _ => {}
        }
        writeln!(f, " · {}", p.at)?;
        let Some(imp) = &self.improvement else {
            return writeln!(f, "  ◀ {}", t.seed);
        };
        if self.rollback {
            let why = imp.events.iter().find_map(|e| match e.body {
                EventBody::Regressed { post, baseline } => Some(t.regressed(&post, &baseline)),
                _ => None,
            });
            let why = why.unwrap_or_else(|| t.just_regressed.into());
            writeln!(f, "  ◀ {}", t.rollback(&imp.id, &imp.title, &why))?;
        } else {
            let stage = imp.stage.said(lang);
            writeln!(f, "  ◀ {} \"{}\" ({stage})", imp.id, imp.title)?;
        }
        let field = |f: &mut dyn fmt::Write, name: &str, value: String| {
            writeln!(f, "     {}{value}", padded(name, 10))
        };
        field(f, t.expected, imp.expected.clone())?;
        field(f, t.author, imp.author.to_string())?;
        let gates: Vec<String> = self.gates.iter().map(|g| gate_text(g, lang)).collect();
        field(
            f,
            t.gate,
            if gates.is_empty() {
                t.no_gate.into()
            } else {
                gates.join(" · ")
            },
        )?;
        if let Some(p) = imp.approval() {
            field(f, t.approved, t.approved_in(&p))?;
        }
        let practice: Vec<String> = imp.practice.iter().map(ToString::to_string).collect();
        field(
            f,
            t.practice,
            if practice.is_empty() {
                t.no_practice.into()
            } else {
                practice.join(", ")
            },
        )?;
        let motive: Vec<String> = imp.motivated_by.iter().map(ToString::to_string).collect();
        field(f, t.motive, motive.join(", "))
    }
}

fn gate_text(g: &GateRun, lang: Lang) -> String {
    let t = &lang.lineage;
    let verdict = if g.pass { t.passed } else { t.failed };
    match g.gate {
        GateKind::Canary if g.pass => t.canary_clean.into(),
        GateKind::Canary => t.canary_leaked.into(),
        GateKind::Exam => match g.exam {
            Some((c, b)) => {
                let by = i64::from(c.passed) - i64::from(b.passed);
                t.exam(&c, &b, &format!("{by:+}"))
            }
            None => t.exam_is(&verdict),
        },
        GateKind::Tests => t.tests_are(&verdict),
        GateKind::Tlc => t.tlc_is(&verdict),
        GateKind::Auditor => t.auditor(
            &g.auditor.as_ref().map_or("?", |m| m.as_str()),
            &if g.pass { t.agreed } else { t.objected },
        ),
    }
}
