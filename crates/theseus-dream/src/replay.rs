//! ① Replay: waking episodes into knowledge (dreaming.md §3). Reads only waking executions the
//! dream has not digested, groups what went wrong in them, and proposes draft Observations and
//! Risks, each a new concept whose provenance lists the `(execution, seq)` it came from.
//! Nothing is rewritten wholesale; nothing is deleted.
//!
//! A failed host call or a script that threw is worth the sovereign's time only as a lesson. It
//! stays in the ledger and is no proposal until its kind came back in [`LESSON_AFTER`] different
//! Tasks, counted over every waking execution so far. Then the model must find something to do
//! differently in it, and all the lessons of one dream are one proposal. A kind of error that was
//! proposed once is not proposed again, whatever was decided.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use theseus_canon::{Change, ConceptId};
use theseus_host::{Completion, ReportStatus, RunOutcome, STOPPED};
use theseus_lang::{Lang, Phrase, seen};
use theseus_ledger::{ExecutionId, Origin, Ref, TaskId, Verdict};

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

const LESSON: &str = "\
You are the Cartographer of Theseus, dreaming. You turn the crew's waking experience into knowledge \
for the Canon. You are given one kind of error that came back in different tasks: records from the \
ledger. If they are unrelated accidents, or nothing useful for later tasks follows from them, answer \
with the single word NONE. Otherwise write one paragraph of at most 80 words: what keeps going wrong, \
and what the crew should do differently next time. Say only what the evidence supports. No headings, \
no lists, no record ids or counts; the engine attaches the evidence itself.";

/// An error that came back in this many different Tasks may hold a lesson.
const LESSON_AFTER: usize = 3;

/// Of a lesson's evidence its page shows this many records at most, each from another Task.
const SHOWN: usize = 5;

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
    /// An error of a tool or a script, as against what a Task reported or the sovereign declined.
    fn is_error(&self) -> bool {
        matches!(self, Kind::Call { .. } | Kind::Threw(_))
    }

    fn title(&self) -> String {
        let t = &Lang::En.reason;
        match self {
            Kind::Call { name, error } => t.call_failed(name, error),
            Kind::Threw(error) => t.threw(error),
            Kind::Diverged => t.diverged.into(),
            Kind::Report(status) => t.reported(status),
            Kind::Declined => t.declined.into(),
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
    /// The Task it happened in; without one, an execution is a work of its own.
    work: Result<TaskId, ExecutionId>,
    detail: String,
    serves: Option<String>,
    /// The script threw the error of a failed call it did not catch: that call is the evidence.
    echo: bool,
}

fn signals(view: &LedgerView, e: &Waking) -> Result<Vec<Signal>, DreamError> {
    let signal = |kind, evidence, detail: String| Signal {
        kind,
        evidence,
        execution: e.id(),
        work: e.task().ok_or(e.id()),
        detail,
        serves: e.serves().map(str::to_owned),
        echo: false,
    };
    let mut out: Vec<Signal> = Vec::new();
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
        Some(RunOutcome::Failed { error, .. }) if error.name != STOPPED => {
            let echo = out.iter().any(|s| {
                matches!(&s.kind, Kind::Call { error: name, .. } if *name == error.name)
                    && s.detail == error.message
            });
            out.push(Signal {
                echo,
                ..signal(
                    Kind::Threw(error.name.clone()),
                    Ref::Exec(e.id()),
                    error.message.clone(),
                )
            });
        }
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

/// Every error of a waking execution up to this dream, digested or not, and the kinds that
/// dreams proposed before.
struct Past {
    errors: Vec<Signal>,
    asked: BTreeSet<Kind>,
    rejected: BTreeSet<Kind>,
}

impl Past {
    fn read(cx: &Cx<'_>) -> Result<Past, DreamError> {
        let mut errors = Vec::new();
        for e in cx.view.finished_by(&cx.dream.window_to)? {
            errors.extend(signals(cx.view, &e)?);
        }
        errors.retain(|s| s.kind.is_error());
        let (mut asked, mut rejected) = (BTreeSet::new(), BTreeSet::new());
        for p in cx.ledger.proposals()? {
            // What this phase proposed before it gave way is not a question of the past.
            if p.execution == cx.execution()
                || cx.ledger.origin_of(&Ref::Exec(p.execution))? != Some(Origin::Dream)
            {
                continue;
            }
            let cited: Vec<Ref> = (p.change["provenance"].as_array().into_iter().flatten())
                .filter_map(|r| r.as_str()?.parse().ok())
                .collect();
            let no = (p.decision).is_some_and(|d| d.verdict == Verdict::Rejected);
            for s in errors.iter().filter(|s| cited.contains(&s.evidence)) {
                asked.insert(s.kind.clone());
                if no {
                    rejected.insert(s.kind.clone());
                }
            }
        }
        errors.retain(|s| !s.echo);
        Ok(Past {
            errors,
            asked,
            rejected,
        })
    }

    fn of(&self, kind: &Kind) -> Vec<&Signal> {
        self.errors.iter().filter(|s| s.kind == *kind).collect()
    }
}

fn works(signals: &[&Signal]) -> usize {
    signals
        .iter()
        .map(|s| s.work)
        .collect::<BTreeSet<_>>()
        .len()
}

/// The lesson in the model's answer, if it found one.
fn lesson(answer: &str) -> Option<&str> {
    let said = answer.trim();
    let word = said.trim_matches(|c: char| !c.is_alphanumeric());
    (!word.is_empty() && !word.eq_ignore_ascii_case("none")).then_some(said)
}

/// What an error that came back teaches.
struct Lesson<'s> {
    title: String,
    text: String,
    seen: Vec<&'s Signal>,
}

impl Lesson<'_> {
    /// The latest record of each Task, the latest [`SHOWN`] of those, oldest first.
    fn shown(&self) -> Vec<&Signal> {
        let mut works = BTreeSet::new();
        let mut shown: Vec<&Signal> = (self.seen.iter().rev().copied())
            .filter(|s| works.insert(s.work))
            .take(SHOWN)
            .collect();
        shown.reverse();
        shown
    }

    fn section(&self) -> String {
        let lines: Vec<String> = (self.shown().iter())
            .map(|s| {
                let line = s.detail.split_whitespace().collect::<Vec<_>>().join(" ");
                let clipped: String = line.chars().take(200).collect();
                let more = if clipped.len() < line.len() {
                    "…"
                } else {
                    ""
                };
                format!("- `{}` {clipped}{more}", s.evidence)
            })
            .collect();
        format!(
            "## {}\n\n{}\n\nSeen {} in {} different tasks. The latest:\n\n{}",
            self.title,
            self.text,
            plural(self.seen.len(), "time"),
            works(&self.seen),
            lines.join("\n")
        )
    }
}

/// What the engine writes at the head of a draft concept.
struct Head<'a> {
    slug: &'a str,
    title: &'a str,
    description: String,
    risk: bool,
}

/// The draft concept: frontmatter written by the engine, body by the model. It comes from the
/// Goals its `signals` served.
fn concept(
    cx: &Cx<'_>,
    head: Head<'_>,
    signals: &[&Signal],
    provenance: &[Ref],
    body: &str,
) -> Result<(ConceptId, Change), DreamError> {
    let id = ConceptId::new(&format!(
        "{}/dream-{}-{}.md",
        cx.config.observations_dir.trim_matches('/'),
        cx.dream.run.0,
        head.slug
    ))
    .map_err(|e| DreamError::Config(e.to_string()))?;
    let provenance: Vec<String> = provenance.iter().map(Ref::to_string).collect();
    let mut relations = String::new();
    for goal in serves(signals) {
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
        "---\ntype: {ty}\ntitle: {title}\ndescription: {description}\nstatus: draft\ntheseus:\n  provenance: {provenance}\n{relations_key}{relations}---\n\n{body}\n",
        ty = if head.risk { "Risk" } else { "Observation" },
        title = serde_json::to_string(head.title)?,
        description = serde_json::to_string(&head.description)?,
        provenance = serde_json::to_string(&provenance)?,
        relations_key = if relations.is_empty() {
            ""
        } else {
            "  relations:\n"
        },
        body = body.trim(),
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

/// What Replay's proposals came to.
#[derive(Default)]
struct Filed {
    observations: usize,
    risks: usize,
    cites: Vec<Ref>,
    proposals: Vec<Value>,
    cut: Vec<Cut>,
}

impl Filed {
    /// Proposes one page about `signals`, of which `tonight` are new to this dream.
    fn file(
        &mut self,
        cx: &mut Cx<'_>,
        head: Head<'_>,
        signals: &[&Signal],
        tonight: &[&Signal],
        provenance: &[Ref],
        body: &str,
    ) -> Result<(), DreamError> {
        let (title, risk) = (head.title, head.risk);
        let (target, change) = concept(cx, head, signals, provenance, body)?;
        let t = &Lang::En.reason;
        let rationale = match signals.len() {
            1 => t.seen_once(&title, &cx.dream.run),
            n => t.seen(&title, &n, &cx.dream.run),
        };
        match cx.propose(&change, &rationale, provenance)? {
            Proposed::Recorded { proposal, seq } => {
                if risk {
                    self.risks += 1;
                } else {
                    self.observations += 1;
                }
                self.cites.push(Ref::Call(cx.execution(), seq));
                self.proposals.push(json!({
                    "proposal": proposal,
                    "kind": if risk { "Risk" } else { "Observation" },
                    "title": title,
                    "target": target.as_str(),
                    "provenance": provenance,
                    "executions": executions(tonight),
                    "serves": serves(signals),
                }));
            }
            Proposed::Refused(why) => self.cut.push(Cut {
                phase: Phase::Replay,
                what: Phrase::with(|l| l.night.canon_refused(&seen(title, l), &why)),
                reason: CutReason::Refused,
            }),
        }
        Ok(())
    }
}

fn executions(signals: &[&Signal]) -> BTreeSet<ExecutionId> {
    signals.iter().map(|s| s.execution).collect()
}

fn serves<'s>(signals: &[&'s Signal]) -> BTreeSet<&'s str> {
    signals.iter().filter_map(|s| s.serves.as_deref()).collect()
}

/// What Rehearse practices on: a failure of this night.
fn failure(title: &str, tonight: &[&Signal]) -> Value {
    json!({
        "title": title,
        "executions": executions(tonight),
        "evidence": evidence_lines(tonight),
    })
}

async fn replay(cx: &mut Cx<'_>) -> Result<StepEnd, DreamError> {
    let read = cx.view.to_digest(&cx.dream.window_to, cx.dream.run)?;
    let mut all = Vec::new();
    for e in &read {
        all.extend(signals(cx.view, e)?);
    }
    let mut groups: BTreeMap<&Kind, Vec<&Signal>> = BTreeMap::new();
    for s in all.iter().filter(|s| !s.echo) {
        groups.entry(&s.kind).or_default().push(s);
    }
    let past = match groups.keys().any(|kind| kind.is_error()) {
        true => Some(Past::read(cx)?),
        false => None,
    };
    // Executions with evidence this dream could not take in stay for the next one.
    let mut deferred: BTreeSet<ExecutionId> = BTreeSet::new();
    let mut filed = Filed::default();
    let mut failures = Vec::new();
    let mut lessons: Vec<Lesson<'_>> = Vec::new();
    let mut taught: Vec<&Signal> = Vec::new();
    for (&kind, group) in &groups {
        if cx.preempted() {
            return Ok(StepEnd::Yielded);
        }
        let title = kind.title();
        let past = past.as_ref().filter(|_| kind.is_error());
        let evidence = past.map_or_else(|| group.clone(), |past| past.of(kind));
        if let Some(past) = past {
            if works(&evidence) < LESSON_AFTER || past.rejected.contains(kind) {
                continue;
            }
            if past.asked.contains(kind) {
                failures.push(failure(&title, group));
                continue;
            }
        }
        let mut defer = |why: &dyn Fn(Lang) -> String, reason| {
            deferred.extend(executions(group));
            Cut {
                phase: Phase::Replay,
                what: Phrase::with(|l| l.night.deferred(&seen(&title, l), group.len(), &why(l))),
                reason,
            }
        };
        let prompt = format!(
            "{title}. Evidence from Theseus's waking executions:\n{}",
            evidence_lines(&evidence)
        );
        let system = if past.is_some() { LESSON } else { SYSTEM };
        let body = match cx.ask(system, &prompt).await? {
            Asked::Answer { text, .. } => text,
            // Without a reading nobody knows whether an error teaches anything.
            Asked::NoMind if past.is_some() => continue,
            Asked::NoMind => format!(
                "{title}: seen {} in waking executions. No model was set for this dream, so this \
                 is the evidence without a reading of it.",
                plural(group.len(), "time")
            ),
            Asked::Preempted => return Ok(StepEnd::Yielded),
            Asked::OverBudget => {
                let cut = defer(&|l| l.night.no_budget_to_read.into(), CutReason::Budget);
                filed.cut.push(cut);
                continue;
            }
            Asked::Failed(why) => {
                let cut = defer(&|l| l.night.model_failed(&why), CutReason::Failed);
                filed.cut.push(cut);
                continue;
            }
        };
        if past.is_some() {
            if let Some(text) = lesson(&body) {
                failures.push(failure(&title, group));
                taught.extend(group);
                lessons.push(Lesson {
                    title,
                    text: text.to_owned(),
                    seen: evidence,
                });
            }
            continue;
        }
        failures.push(failure(&title, group));
        let head = Head {
            slug: &kind.slug(),
            title: &title,
            description: format!(
                "Seen {} in waking executions; digested by the dream {}.",
                plural(group.len(), "time"),
                cx.dream.run
            ),
            risk: group.len() >= cx.config.risk_after,
        };
        let provenance: Vec<Ref> = group.iter().map(|s| s.evidence).collect();
        let body = format!(
            "{}\n\n## Evidence\n\n{}",
            body.trim(),
            evidence_lines(group)
        );
        filed.file(cx, head, group, group, &provenance, &body)?;
    }
    if !lessons.is_empty() {
        let evidence: Vec<&Signal> = lessons.iter().flat_map(|l| l.seen.clone()).collect();
        let provenance: Vec<Ref> = (lessons.iter().flat_map(Lesson::shown))
            .map(|s| s.evidence)
            .collect();
        let head = Head {
            slug: "lessons",
            title: Lang::En.reason.lessons,
            description: format!(
                "{} that came back in {LESSON_AFTER} or more different tasks; digested by the dream {}.",
                match lessons.len() {
                    1 => "1 kind of error".to_owned(),
                    n => format!("{n} kinds of errors"),
                },
                cx.dream.run
            ),
            risk: lessons.iter().any(|l| l.seen.len() >= cx.config.risk_after),
        };
        let body: Vec<String> = lessons.iter().map(Lesson::section).collect();
        filed.file(
            cx,
            head,
            &evidence,
            &taught,
            &provenance,
            &body.join("\n\n"),
        )?;
    }
    let digested: Vec<ExecutionId> = read
        .iter()
        .map(Waking::id)
        .filter(|id| !deferred.contains(id))
        .collect();
    cx.store.digest(cx.dream.run, &digested)?;
    let Filed {
        observations,
        risks,
        mut cites,
        proposals,
        cut,
    } = filed;
    cites.extend(digested.iter().map(|id| Ref::Exec(*id)));
    let line = Phrase::of(|l| l.night.digested(digested.len(), observations, risks));
    Ok(StepEnd::Done(Done {
        summary: json!({
            "line": line,
            "cites": cites,
            "read": read.len(),
            "digested": digested,
            "deferred": deferred,
            "proposals": proposals,
            "failures": failures,
        }),
        cut,
    }))
}
