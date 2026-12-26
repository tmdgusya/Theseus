//! `theseus why` for a plank the night applied (fantasy-tasks.md §6, Fantasy.tla
//! AppliedIsTraceable): the plank version, the improvement and its gates, then the dream that
//! proposed it, each rehearsal it went through and the material it met, and the waking
//! executions that motivated it. Where the thread ends, it says so.

use std::fmt::Write as _;
use std::path::Path;

use theseus_dream::spec::Phase;
use theseus_dream::{DreamError, DreamRecord};
use theseus_fantasy::Material;
use theseus_host::{Completion, RunOutcome};
use theseus_improve::{Improvement, Lineage, planks_of};
use theseus_lang::{Lang, Phrase};
use theseus_ledger::{ExecutionId, Ledger, Ref};

use crate::OrDream;

/// The lineage of `name@v{version}`, back to the waking executions. It only reads: a ledger that
/// is not there stays that way.
pub fn lineage(path: &Path, name: &str, version: u32) -> Result<Phrase, DreamError> {
    let plank = format!("{name}@v{version}");
    let store = theseus_improve::Store::open_read_only(path)
        .or_dream()?
        .ok_or_else(|| DreamError::Told(Phrase::of(|l| l.lineage.none_yet(&plank))))?;
    if store.plank(name, version).or_dream()?.is_none() {
        return Err(DreamError::Told(Phrase::of(|l| l.lineage.no_such(&plank))));
    }
    let l = theseus_improve::lineage(&store, name, version).or_dream()?;
    let thread = Thread::open(path)?;
    Phrase::try_with(|lang| thread.write(&l, lang))
}

/// The lineage of every plank in `execution`'s plank set that an improvement wrote.
pub fn planks(path: &Path, execution: ExecutionId) -> Result<String, DreamError> {
    let mut out = String::new();
    if let Some(store) = theseus_improve::Store::open_read_only(path).or_dream()? {
        let thread = Thread::open(path)?;
        for l in planks_of(&store, execution).or_dream()? {
            out.push_str(&thread.write(&l, Lang::En)?);
        }
    }
    if out.is_empty() {
        out = format!("{execution} ran on no plank an improvement wrote.\n");
    }
    Ok(out)
}

struct Thread {
    ledger: Ledger,
    /// `None`: nothing was ever rehearsed on this ledger.
    fantasy: Option<theseus_fantasy::Store>,
    dreams: Vec<DreamRecord>,
}

impl Thread {
    fn open(path: &Path) -> Result<Thread, DreamError> {
        Ok(Thread {
            ledger: Ledger::open_existing(path)?
                .ok_or_else(|| DreamError::Told(Phrase::of(|l| l.lineage.no_records)))?,
            fantasy: theseus_fantasy::Store::open_read_only(path).or_dream()?,
            dreams: match theseus_dream::Store::open_read_only(path)? {
                Some(store) => store.records()?,
                None => Vec::new(),
            },
        })
    }

    fn write(&self, l: &Lineage, lang: Lang) -> Result<String, DreamError> {
        let mut out = l.said(lang);
        if let Some(imp) = &l.improvement {
            self.dream(&mut out, imp, lang);
            self.practice(&mut out, imp, lang)?;
            self.motives(&mut out, imp, lang)?;
        }
        Ok(out)
    }

    fn dream(&self, out: &mut String, imp: &Improvement, lang: Lang) {
        let t = &lang.lineage;
        let id = imp.id.to_string();
        let found = self.dreams.iter().find_map(|d| {
            d.phases
                .iter()
                .filter(|p| p.phase == Phase::Rehearse)
                .flat_map(|p| p.summary["proposed"].as_array().into_iter().flatten())
                .find(|p| p["improvement"] == id.as_str())
                .map(|p| (d, p))
        });
        let _ = match found {
            Some((d, p)) => {
                let field = |name: &str| p[name].as_str().unwrap_or("?");
                let (call, source) = (field("call"), field("source"));
                let dreamt = t.dreamt(&d.run, &d.fell_asleep_at, &d.woke_at, &call, &source);
                writeln!(out, "  ◀ {dreamt}")
            }
            None => writeln!(out, "  ◀ {}", t.not_dreamt),
        };
    }

    fn practice(&self, out: &mut String, imp: &Improvement, lang: Lang) -> Result<(), DreamError> {
        let t = &lang.lineage;
        if imp.practice.is_empty() {
            let _ = writeln!(out, "  ◀ {}", t.never_rehearsed);
            return Ok(());
        }
        let _ = writeln!(out, "  ◀ {}", t.rehearsed(&imp.practice.len()));
        for &e in &imp.practice {
            let kept = self.fantasy.as_ref();
            let Some(ev) = kept
                .map(|f| f.rehearsal(e))
                .transpose()
                .or_dream()?
                .flatten()
            else {
                let _ = writeln!(out, "     {:<9} {}", e.to_string(), t.no_rehearsal);
                continue;
            };
            let what = match ev.material() {
                Material::Real(anchor) => t.real(&anchor),
                Material::Fantasy(id) => {
                    match kept.map(|f| f.get(id)).transpose().or_dream()?.flatten() {
                        Some(f) => {
                            let fx = &f.birth.fixture_ref;
                            let what = format!(
                                "{}: {}#{} {}",
                                f.birth.kind,
                                fx["function"].as_str().unwrap_or("?"),
                                fx["seq"],
                                fx["fault"].as_str().unwrap_or("?"),
                            );
                            t.fantasy(&&id.as_str()[..12], &what, &f.birth.anchor)
                        }
                        None => t.no_fantasy(&id),
                    }
                }
            };
            let _ = writeln!(
                out,
                "     {:<9} {:<5} {}",
                e.to_string(),
                ev.verdict().as_str(),
                t.on(&what)
            );
        }
        Ok(())
    }

    fn motives(&self, out: &mut String, imp: &Improvement, lang: Lang) -> Result<(), DreamError> {
        let t = &lang.lineage;
        let _ = writeln!(out, "  ◀ {}", t.motivated(&imp.motivated_by.len()));
        for r in &imp.motivated_by {
            let (Ref::Exec(e) | Ref::Call(e, _)) = *r else {
                let _ = writeln!(out, "     {r}");
                continue;
            };
            let x = self.ledger.execution(e)?;
            let ended = x
                .outcome
                .and_then(|o| serde_json::from_value::<RunOutcome>(o).ok())
                .map_or_else(|| x.status.as_str().to_owned(), |o| ending(&o, lang));
            let task = match self.ledger.run_of(e)? {
                Some(run) => {
                    let task = self.ledger.task(self.ledger.run(run)?.task)?;
                    format!(" · {}", t.of_task(&run, &task.id, &task.title))
                }
                None => String::new(),
            };
            let _ = writeln!(
                out,
                "     {:<9} {} · {ended}{task}",
                r.to_string(),
                x.origin.as_str()
            );
        }
        Ok(())
    }
}

fn ending(o: &RunOutcome, lang: Lang) -> String {
    let t = &lang.lineage;
    match o {
        RunOutcome::Done {
            completion: Completion::Report(r),
            ..
        } => {
            let status = serde_json::to_value(r.status).ok();
            let status = status.and_then(|v| v.as_str().map(str::to_owned));
            t.reported(&status.unwrap_or_default(), &r.summary)
        }
        RunOutcome::Done { .. } => t.returned.into(),
        RunOutcome::Failed { error, .. } => t.threw(&error.name, &error.message),
        RunOutcome::Diverged { seq, .. } => t.diverged(seq),
        RunOutcome::Parked { .. } => t.parked.into(),
    }
}
