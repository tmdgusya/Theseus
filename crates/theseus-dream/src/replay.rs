//! ① Replay: waking episodes into knowledge (dreaming.md §3). Reads only waking executions the
//! dream has not digested, groups what went wrong in them, and proposes one draft Observation or
//! Risk per group, each a new concept whose provenance lists the `(execution, seq)` it came from.
//! Nothing is rewritten wholesale; nothing is deleted.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;
use theseus_canon::{Change, ConceptId};
use theseus_host::{Completion, ReportStatus, RunOutcome, STOPPED};
use theseus_ledger::{ExecutionId, Ref};

use crate::DreamError;
use crate::spec::Phase;
use crate::step::{Asked, Cx, Done, Proposed, Step, StepEnd, StepFuture};
use crate::store::{Cut, CutReason};
use crate::view::{LedgerView, Waking};

const SYSTEM: &str = "\
You are the Cartographer of Theseus, dreaming. You turn the crew's waking experience into knowledge \
for the Canon. You are given evidence from the ledger: records of what went wrong. Write one paragraph \
of at most 80 words: what the evidence shows, and what the crew should do differently next time. Say \
only what the evidence supports. No headings, no lists, no record ids or counts; the engine attaches \
the evidence itself.";

/// What went wrong, as Replay groups it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Call { name: String, error: String },
    Threw(String),
    Diverged,
    Report(String),
    Declined,
}

impl Kind {
    fn title(&self) -> String {
        match self {
            Kind::Call { name, error } => format!("`{name}` failed with {error}"),
            Kind::Threw(error) => format!("Scripts threw {error}"),
            Kind::Diverged => "Executions diverged from their journal on replay".into(),
            Kind::Report(status) => format!("Tasks reported {status}"),
            Kind::Declined => "The captain declined petitions".into(),
        }
    }

    fn slug(&self) -> String {
        let raw = match self {
            Kind::Call { name, error } => format!("call-{name}-{error}"),
            Kind::Threw(error) => format!("threw-{error}"),
            Kind::Diverged => "diverged".into(),
            Kind::Report(status) => format!("report-{status}"),
            Kind::Declined => "declined".into(),
        };
        let mut slug = String::new();
        for c in raw.chars() {
            if c.is_ascii_alphanumeric() {
                slug.push(c.to_ascii_lowercase());
            } else if !slug.ends_with('-') {
                slug.push('-');
            }
        }
        slug.trim_matches('-').to_owned()
    }
}

/// One piece of evidence.
struct Signal {
    kind: Kind,
    evidence: Ref,
    execution: ExecutionId,
    detail: String,
    serves: Option<String>,
}

fn signals(view: &LedgerView, e: &Waking) -> Result<Vec<Signal>, DreamError> {
    let signal = |kind, evidence, detail: String| Signal {
        kind,
        evidence,
        execution: e.id(),
        detail,
        serves: e.serves().map(str::to_owned),
    };
    let mut out = Vec::new();
    // What the sovereign cut short is not a failure to learn from.
    for c in view.failed_calls(e)? {
        if c.error == STOPPED {
            continue;
        }
        out.push(signal(
            Kind::Call {
                name: c.name.clone(),
                error: c.error,
            },
            Ref::Call(c.execution, c.seq),
            c.message,
        ));
    }
    match e.outcome() {
        Some(RunOutcome::Failed { error, .. }) if error.name != STOPPED => out.push(signal(
            Kind::Threw(error.name.clone()),
            Ref::Exec(e.id()),
            error.message.clone(),
        )),
        Some(RunOutcome::Diverged { seq, .. }) => out.push(signal(
            Kind::Diverged,
            Ref::Exec(e.id()),
            format!("diverged at call #{seq}"),
        )),
        Some(RunOutcome::Done {
            completion: Completion::Report(r),
            ..
        }) if r.status != ReportStatus::Done => {
            let status = serde_json::to_value(r.status)?;
            out.push(signal(
                Kind::Report(status.as_str().unwrap_or("failed").to_owned()),
                Ref::Exec(e.id()),
                r.summary.clone(),
            ));
        }
        _ => {}
    }
    for d in view.declined(e)? {
        out.push(signal(
            Kind::Declined,
            Ref::Petition(d.petition),
            format!("asked {:?}, answered {:?}", d.question, d.answer),
        ));
    }
    Ok(out)
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

fn evidence_lines(signals: &[&Signal]) -> String {
    signals
        .iter()
        .map(|s| format!("- `{}` {}", s.evidence, s.detail.replace('\n', " ")))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The draft concept: frontmatter written by the engine, body by the model.
fn concept(
    cx: &Cx<'_>,
    kind: &Kind,
    signals: &[&Signal],
    body: &str,
    risk: bool,
) -> Result<(ConceptId, Change), DreamError> {
    let id = ConceptId::new(&format!(
        "{}/dream-{}-{}.md",
        cx.config.observations_dir.trim_matches('/'),
        cx.dream.run.0,
        kind.slug()
    ))
    .map_err(|e| DreamError::Config(e.to_string()))?;
    let provenance: Vec<String> = signals.iter().map(|s| s.evidence.to_string()).collect();
    let serves: BTreeSet<&str> = signals.iter().filter_map(|s| s.serves.as_deref()).collect();
    let mut relations = String::new();
    for goal in serves {
        if cx.canon.bundle().read(goal).is_some() {
            let to = ConceptId::new(goal)
                .map_err(|e| DreamError::Config(e.to_string()))?
                .relative_from(&id);
            relations.push_str(&format!(
                "    - {{rel: derived_from, to: {}}}\n",
                serde_json::to_string(&to)?
            ));
        }
    }
    let text = format!(
        "---\ntype: {ty}\ntitle: {title}\ndescription: {description}\nstatus: draft\ntheseus:\n  provenance: {provenance}\n{relations_key}{relations}---\n\n{body}\n\n## Evidence\n\n{evidence}\n",
        ty = if risk { "Risk" } else { "Observation" },
        title = serde_json::to_string(&kind.title())?,
        description = serde_json::to_string(&format!(
            "Seen {} in waking executions; digested by the dream {}.",
            plural(signals.len(), "time"),
            cx.dream.run
        ))?,
        provenance = serde_json::to_string(&provenance)?,
        relations_key = if relations.is_empty() {
            ""
        } else {
            "  relations:\n"
        },
        body = body.trim(),
        evidence = evidence_lines(signals),
    );
    Ok((id.clone(), Change::Create { id, text }))
}

pub struct Replay;

impl Step for Replay {
    fn phase(&self) -> Phase {
        Phase::Replay
    }

    fn role(&self) -> &str {
        "cartographer"
    }

    fn run<'a>(&'a self, cx: &'a mut Cx<'_>) -> StepFuture<'a> {
        Box::pin(replay(cx))
    }
}

async fn replay(cx: &mut Cx<'_>) -> Result<StepEnd, DreamError> {
    let executions = cx.view.to_digest(&cx.dream.window_to, cx.dream.run)?;
    let mut all = Vec::new();
    for e in &executions {
        all.extend(signals(cx.view, e)?);
    }
    let mut groups: BTreeMap<&Kind, Vec<&Signal>> = BTreeMap::new();
    for s in &all {
        groups.entry(&s.kind).or_default().push(s);
    }
    // Executions with evidence this dream could not take in stay for the next one.
    let mut deferred: BTreeSet<ExecutionId> = BTreeSet::new();
    let mut proposals = Vec::new();
    let mut cites = Vec::new();
    let mut cut = Vec::new();
    let (mut observations, mut risks) = (0, 0);
    for (kind, group) in &groups {
        if cx.preempted() {
            return Ok(StepEnd::Yielded);
        }
        let title = kind.title();
        let defer = |why: String, reason, deferred: &mut BTreeSet<ExecutionId>| {
            deferred.extend(group.iter().map(|s| s.execution));
            Cut {
                phase: Phase::Replay,
                what: format!(
                    "{title} ({}) deferred to the next sleep: {why}",
                    plural(group.len(), "record")
                ),
                reason,
            }
        };
        let prompt = format!(
            "{title}. Evidence from Theseus's waking executions:\n{}",
            evidence_lines(group)
        );
        let body = match cx.ask(SYSTEM, &prompt).await? {
            Asked::Answer { text, .. } => text,
            Asked::NoMind => format!(
                "{title}: seen {} in waking executions. No model was set for this dream, so this \
                 is the evidence without a reading of it.",
                plural(group.len(), "time")
            ),
            Asked::Preempted => return Ok(StepEnd::Yielded),
            Asked::OverBudget => {
                cut.push(defer(
                    "the sleep's budget could not cover reading it".into(),
                    CutReason::Budget,
                    &mut deferred,
                ));
                continue;
            }
            Asked::Failed(why) => {
                cut.push(defer(
                    format!("the model failed: {why}"),
                    CutReason::Failed,
                    &mut deferred,
                ));
                continue;
            }
        };
        let risk = group.len() >= cx.config.risk_after;
        let (target, change) = concept(cx, kind, group, &body, risk)?;
        let provenance: Vec<Ref> = group.iter().map(|s| s.evidence).collect();
        let rationale = format!(
            "{title}: {} in waking executions, read in the dream {}.",
            plural(group.len(), "record"),
            cx.dream.run
        );
        match cx.propose(&change, &rationale, &provenance)? {
            Proposed::Recorded { proposal, seq } => {
                if risk {
                    risks += 1;
                } else {
                    observations += 1;
                }
                cites.push(Ref::Call(cx.execution(), seq));
                let serves: BTreeSet<&str> =
                    group.iter().filter_map(|s| s.serves.as_deref()).collect();
                let executions: BTreeSet<ExecutionId> = group.iter().map(|s| s.execution).collect();
                proposals.push(json!({
                    "proposal": proposal,
                    "kind": if risk { "Risk" } else { "Observation" },
                    "title": title,
                    "target": target.as_str(),
                    "provenance": provenance,
                    "executions": executions,
                    "evidence": evidence_lines(group),
                    "serves": serves,
                }));
            }
            Proposed::Refused(why) => cut.push(Cut {
                phase: Phase::Replay,
                what: format!("{title}: the Canon refused the proposal: {why}"),
                reason: CutReason::Refused,
            }),
        }
    }
    let digested: Vec<ExecutionId> = executions
        .iter()
        .map(Waking::id)
        .filter(|id| !deferred.contains(id))
        .collect();
    cx.store.digest(cx.dream.run, &digested)?;
    cites.extend(digested.iter().map(|id| Ref::Exec(*id)));
    let line = format!(
        "Digested {}: {} and {} proposed to the Canon.",
        plural(digested.len(), "waking execution"),
        plural(observations, "Observation"),
        plural(risks, "Risk")
    );
    Ok(StepEnd::Done(Done {
        summary: json!({
            "line": line,
            "cites": cites,
            "read": executions.len(),
            "digested": digested,
            "deferred": deferred,
            "proposals": proposals,
        }),
        cut,
    }))
}
