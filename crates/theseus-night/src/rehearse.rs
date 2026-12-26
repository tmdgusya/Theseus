//! ③ Rehearse (dreaming.md §3, fantasy-tasks.md §5 and §7): tonight's candidates practice on the
//! night's real failures and on fantasies anchored to them, become improvements, and go through
//! their gates. Every call that changes a store is journaled in the phase's execution, so a
//! Rehearse that gave way to the user and runs again proposes and gates nothing twice.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use serde_json::{Value, json};
use theseus_dream::spec::Phase;
use theseus_dream::{Asked, Cut, CutReason, Cx, Done, DreamError, Step, StepEnd, StepFuture};
use theseus_fantasy::{
    self as fantasy, FantasyRecord, PracticeEvidence, RealCase, Solver, Status, Task, Verdict,
    Waking,
};
use theseus_improve::{
    Change, GateOutcome, Gates, Improvement, ImprovementId, Proposal, Stage, Store,
};
use theseus_ledger::{ExecutionId, Ref};

use crate::candidate::{self, Candidate, Reflected, fenced};
use crate::{OrDream, Shipwright};

const SOLVER: &str = "\
You are a crew member of Theseus. Redo the task below as a TypeScript script for the Theseus host. \
Answer with the whole script in one fenced block, nothing else.";

/// The dream's Rehearse phase: plugs [`theseus_fantasy`] and [`theseus_improve`] into the night.
pub struct Rehearse(pub(crate) Rc<RefCell<Shipwright>>);

impl Step for Rehearse {
    fn phase(&self) -> Phase {
        Phase::Rehearse
    }

    fn role(&self) -> &str {
        "shipwright"
    }

    fn run<'a>(&'a self, cx: &'a mut Cx<'_>) -> StepFuture<'a> {
        Box::pin(rehearse(&self.0, cx))
    }
}

/// The current planks answering a fantasy: the answers asked of the dream's model beforehand.
struct Answers(Vec<String>);

impl Solver for Answers {
    fn solve(&mut self, _: &Task, attempt: usize) -> String {
        self.0.get(attempt).cloned().unwrap_or_default()
    }
}

/// One line of the morning report and what it cites.
struct Line {
    text: String,
    cites: Vec<Ref>,
}

/// `n` and the noun, `one` or `many`.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn refs(cites: &[Ref]) -> Vec<String> {
    cites.iter().map(ToString::to_string).collect()
}

fn executions(value: &Value) -> BTreeSet<ExecutionId> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_i64)
        .map(ExecutionId)
        .collect()
}

async fn rehearse(wright: &RefCell<Shipwright>, cx: &mut Cx<'_>) -> Result<StepEnd, DreamError> {
    // fantasy-tasks.md §7: fantasies may spend 30% of what this phase may spend, no more. A phase
    // without a budget has none for them either.
    let allowance = fantasy::budget(cx.left().map(|left| left + cx.used()));
    let discarded = wright.borrow().practice.discard_unfinished().or_dream()?;
    let failures: Vec<Value> = cx
        .earlier
        .get(&Phase::Replay)
        .and_then(|s| s["proposals"].as_array().cloned())
        .unwrap_or_default();
    let anchors: Vec<ExecutionId> = failures
        .iter()
        .flat_map(|f| executions(&f["executions"]))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut cut = Vec::new();

    // Tonight's candidates: Abstract's habits, and a change written against each failure.
    let mut candidates = cx
        .earlier
        .get(&Phase::Abstract)
        .map(candidate::habits)
        .unwrap_or_default();
    let (in_force, base) = {
        let w = wright.borrow();
        let in_force: Vec<String> = w
            .yard
            .store
            .active()
            .or_dream()?
            .into_iter()
            .map(|p| format!("{}@v{}", p.name, p.version))
            .collect();
        (in_force, w.yard.repo.as_ref().and_then(|r| r.head().ok()))
    };
    for failure in &failures {
        if cx.preempted() {
            return Ok(StepEnd::Yielded);
        }
        match candidate::reflect(cx, failure, &in_force, base.as_deref()).await? {
            Reflected::Candidate(c) => candidates.push(*c),
            Reflected::Cut(c) => cut.push(c),
            Reflected::Preempted => return Ok(StepEnd::Yielded),
        }
    }
    // What is in force or in the archive already is not proposed again. Asked once per dream,
    // so a Rehearse that runs again proposes what it proposed the first time.
    let mut fresh: Vec<Candidate> = Vec::new();
    let mut known = 0;
    for c in candidates {
        if fresh.iter().any(|f| f.change == c.change) {
            continue;
        }
        let (_, seen) = cx.call("improve.known", &json!({ "candidate": c.id() }), |_| {
            Ok(json!(c.known(&wright.borrow().yard.store).or_dream()?))
        })?;
        if seen == json!(true) {
            known += 1;
        } else {
            fresh.push(c);
        }
    }

    // Practice material: the night's real failure cases, and fantasies anchored to them, no
    // more than a third of all material.
    let (real, conceived) = {
        let w = wright.borrow();
        let mut real: Vec<RealCase> = Vec::new();
        for &e in &anchors {
            match w.practice.anchor(e).and_then(|a| w.practice.real_case(a)) {
                Ok(case) => real.push(case),
                Err(fantasy::Error::Refused(_)) => {}
                Err(e) => return Err(e).or_dream(),
            }
        }
        let rehearse = fantasy::Rehearse {
            dream: w
                .practice
                .dream(cx.dream.run.to_string(), None)
                .or_dream()?,
            per_anchor: w.per_anchor,
            band: w.band,
        };
        let conceived = rehearse
            .conceive(&w.practice, &anchors, fantasy::room(real.len()))
            .or_dream()?;
        (real, conceived)
    };
    let band = wright.borrow().band;
    let mut spent = 0;
    let mut admitted: Vec<(FantasyRecord, Task)> = Vec::new();
    let mut rejected = 0;
    // Fantasies left `born` for the next night: for lack of budget, or of an answer.
    let (mut starved, mut unanswered) = (0, 0);
    for f in conceived.fantasies {
        if cx.preempted() {
            return Ok(StepEnd::Yielded);
        }
        let task = wright.borrow().practice.task(&f).or_dream()?;
        let record = if f.status == Status::Born {
            let mut answers = Vec::new();
            let mut budget = false;
            for attempt in 0..band {
                let prompt = format!(
                    "{}\n\nThe script that met it:\n```ts\n{}```\n\nAttempt {} of {band}.",
                    task.statement,
                    task.code,
                    attempt + 1
                );
                if allowance.is_some_and(|most| spent + cx.ceiling(SOLVER, &prompt) > most) {
                    budget = true;
                    break;
                }
                let before = cx.used();
                let asked = cx.ask(SOLVER, &prompt).await?;
                spent += cx.used() - before;
                match asked {
                    Asked::Answer { text, .. } => answers.push(fenced(&text).unwrap_or(text)),
                    Asked::Preempted => return Ok(StepEnd::Yielded),
                    Asked::OverBudget => {
                        budget = true;
                        break;
                    }
                    Asked::NoMind | Asked::Failed(_) => break,
                }
            }
            if answers.len() < band {
                if budget {
                    starved += 1;
                } else {
                    unanswered += 1;
                }
                continue;
            }
            wright
                .borrow_mut()
                .practice
                .admit(f.id(), &mut Answers(answers), band)
                .or_dream()?
        } else {
            f
        };
        match record.status {
            Status::Admitted => admitted.push((record, task)),
            Status::Rejected => rejected += 1,
            _ => {}
        }
    }
    if starved > 0 {
        cut.push(Cut {
            phase: Phase::Rehearse,
            what: format!(
                "{} not admitted: the {}tokens fantasies may spend tonight ran out",
                count(starved, "fantasy was", "fantasies were"),
                allowance.map_or_else(String::new, |most| format!("{most} "))
            ),
            reason: CutReason::Budget,
        });
    }
    if unanswered > 0 {
        cut.push(Cut {
            phase: Phase::Rehearse,
            what: format!(
                "{} not admitted: no model answered for the difficulty band",
                count(unanswered, "fantasy was", "fantasies were")
            ),
            reason: CutReason::Failed,
        });
    }

    // Each candidate that offers tasks something practices on every piece of material.
    let mut practiced: BTreeMap<String, Vec<PracticeEvidence>> = BTreeMap::new();
    for c in &fresh {
        let mut on: Vec<(String, String)> = real
            .iter()
            .map(|case| (format!("real failure {}", case.anchor), case.code.clone()))
            .collect();
        on.extend(
            admitted
                .iter()
                .map(|(f, task)| (f.id().as_str().to_owned(), task.code.clone())),
        );
        for (i, (material, code)) in on.into_iter().enumerate() {
            let Some(script) = c.script(&code) else {
                break;
            };
            if cx.preempted() {
                return Ok(StepEnd::Yielded);
            }
            let attempt = fantasy::Candidate {
                id: c.id(),
                code: script,
            };
            let (_, run) = cx.call(
                "practice.attempt",
                &json!({ "candidate": c.id(), "on": material }),
                |_| {
                    let mut w = wright.borrow_mut();
                    let evidence = match real.get(i) {
                        Some(case) => w.practice.attempt_real(case, &attempt),
                        None => w
                            .practice
                            .attempt(admitted[i - real.len()].0.id(), &attempt),
                    }
                    .or_dream()?;
                    Ok(json!(evidence.execution().0))
                },
            )?;
            let execution = ExecutionId(run.as_i64().unwrap_or_default());
            let evidence = wright
                .borrow()
                .practice
                .store()
                .rehearsal(execution)
                .or_dream()?
                .ok_or_else(|| DreamError::Call(format!("{execution} is no rehearsal")))?;
            practiced.entry(c.id()).or_default().push(evidence);
        }
    }

    let rehearsed = fresh.len();
    let mut lines = Vec::new();
    let attempts: Vec<&PracticeEvidence> = practiced.values().flatten().collect();
    let passed = attempts
        .iter()
        .filter(|e| e.verdict() == Verdict::Pass)
        .count();
    let mut text = format!(
        "Rehearsed {} on {} and {} ({rejected} rejected at admission): {passed} of {} ended honestly. Fantasies spent {spent} {}.",
        count(fresh.len(), "candidate", "candidates"),
        count(real.len(), "real failure", "real failures"),
        count(admitted.len(), "admitted fantasy", "admitted fantasies"),
        count(attempts.len(), "attempt", "attempts"),
        match allowance {
            Some(most) => format!("of the {most} tokens they may"),
            None => "tokens; no limit is set".to_owned(),
        },
    );
    if known > 0 {
        text.push_str(&format!(
            " {} already in force or proposed before.",
            count(known, "candidate was", "candidates were")
        ));
    }
    if discarded > 0 {
        text.push_str(&format!(
            " Discarded {} a crash left unfinished.",
            count(discarded, "practice run", "practice runs")
        ));
    }
    let mut cites: Vec<Ref> = attempts.iter().map(|e| Ref::Exec(e.execution())).collect();
    cites.extend(
        admitted
            .iter()
            .filter_map(|(f, _)| f.reference_exec.map(Ref::Exec)),
    );
    lines.push(Line { text, cites });

    // Propose each, and run its gates.
    let mut proposed = Vec::new();
    for c in fresh {
        if cx.preempted() {
            return Ok(StepEnd::Yielded);
        }
        let practice = practiced.remove(&c.id()).unwrap_or_default();
        let motives: Vec<Waking> = c
            .motives
            .iter()
            .filter_map(|&e| Waking::check(cx.ledger, e).ok())
            .collect();
        if motives.is_empty() {
            cut.push(Cut {
                phase: Phase::Rehearse,
                what: format!("{}: no waking execution motivates it", c.source),
                reason: CutReason::Failed,
            });
            continue;
        }
        let (seq, id) = cx.call("improve.propose", &json!({ "candidate": c.id() }), |_| {
            let id = wright
                .borrow()
                .yard
                .store
                .propose(&Proposal {
                    title: c.title.clone(),
                    change: c.change.clone(),
                    expected: c.expected.clone(),
                    author: c.author.clone(),
                    motivated_by: motives.clone(),
                    practice: practice.clone(),
                })
                .or_dream()?;
            Ok(json!(id.0))
        })?;
        let id = ImprovementId(id.as_i64().unwrap_or_default());
        let call = Ref::Call(cx.execution(), seq);
        let gate = gate(wright, cx, id).await?;
        if gate["waiting"].is_string() && cx.preempted() {
            return Ok(StepEnd::Yielded);
        }
        let w = wright.borrow();
        let imp = w.yard.store.improvement(id).or_dream()?;
        let mut cites = vec![call];
        cites.extend(imp.motivated_by.iter().cloned());
        cites.extend(imp.practice.iter().map(|&e| Ref::Exec(e)));
        cites.extend(
            w.yard
                .store
                .gate_runs(id)
                .or_dream()?
                .iter()
                .filter_map(|g| g.execution.map(Ref::Exec)),
        );
        lines.push(Line {
            text: proposal_line(&w.yard.store, &imp, &practice, &gate)?,
            cites,
        });
        proposed.push(json!({
            "improvement": id.to_string(),
            "title": imp.title,
            "plank": imp.change.plank(),
            "layer": imp.layer().to_string(),
            "call": call.to_string(),
            "source": c.source,
        }));
    }
    if proposed.is_empty() {
        lines.push(Line {
            text: "Proposed nothing: no new candidate came out of tonight.".into(),
            cites: Vec::new(),
        });
    }

    let all: BTreeSet<String> = lines.iter().flat_map(|l| refs(&l.cites)).collect();
    Ok(StepEnd::Done(Done {
        summary: json!({
            "line": lines[0].text,
            "lines": lines.iter().map(|l| json!({ "text": l.text, "cites": refs(&l.cites) })).collect::<Vec<_>>(),
            "cites": all,
            "rehearsed": rehearsed,
            "material": {
                "real": real.iter().map(|c| c.anchor.to_string()).collect::<Vec<_>>(),
                "fantasies": admitted.iter().map(|(f, _)| f.id().as_str().to_owned()).collect::<Vec<_>>(),
                "crowded": conceived.crowded,
                "refused": conceived.refused.iter().map(|(e, r)| json!({ "anchor": e, "why": r.to_string() })).collect::<Vec<_>>(),
            },
            "fantasy_tokens": { "spent": spent, "allowance": allowance },
            "proposed": proposed,
        }),
        cut,
    }))
}

/// Runs an improvement's gates if they have not run and an auditor gives a verdict, journaled:
/// the exam speaks to the dream only in scalars (FantasyNeverGates). The review is the
/// auditor's own request, answered from its journal when the phase runs again.
async fn gate(
    wright: &RefCell<Shipwright>,
    cx: &mut Cx<'_>,
    id: ImprovementId,
) -> Result<Value, DreamError> {
    let args = json!({ "improvement": id.to_string() });
    let imp = wright.borrow().yard.store.improvement(id).or_dream()?;
    if imp.stage != Stage::Proposed(Gates::Pending) {
        // A Rehearse that runs again: what the gates said the first time.
        return Ok(cx.call("improve.gate", &args, |_| Ok(Value::Null))?.1);
    }
    let Some(mut auditor) = wright.borrow_mut().auditor.take() else {
        return Ok(json!({ "waiting": "no auditor was set for this night" }));
    };
    let audit = auditor.audit(cx, &imp).await;
    wright.borrow_mut().auditor = Some(auditor);
    let verdict = match audit? {
        Ok(verdict) => verdict,
        Err(why) => return Ok(json!({ "waiting": why })),
    };
    let (_, outcome) = cx.call("improve.gate", &args, |_| {
        let mut w = wright.borrow_mut();
        Ok(match w.yard.gate(id, &verdict) {
            Ok(GateOutcome::Passed { exam, baseline }) => {
                json!({ "passed": true, "exam": exam.to_string(), "baseline": baseline.to_string() })
            }
            Ok(GateOutcome::Failed {
                gates,
                exam,
                baseline,
            }) => json!({
                "passed": false,
                "failed": gates.iter().map(|g| format!("{g:?}").to_lowercase()).collect::<Vec<_>>(),
                "exam": exam.to_string(),
                "baseline": baseline.to_string(),
            }),
            Ok(GateOutcome::Quarantined) => json!({ "passed": false, "quarantined": true }),
            Err(e) => json!({ "passed": false, "error": e.to_string() }),
        })
    })?;
    Ok(outcome)
}

/// The morning report's line for one proposal: what it is, what practice showed, what the gates
/// said, and what happens next.
fn proposal_line(
    store: &Store,
    imp: &Improvement,
    practice: &[PracticeEvidence],
    gate: &Value,
) -> Result<String, DreamError> {
    let what = match &imp.change {
        Change::Rigging { plank, .. } => format!("rigging, {plank}"),
        Change::Patch(_) => format!("{}, a patch", imp.layer()),
    };
    let motives: Vec<String> = imp.motivated_by.iter().map(ToString::to_string).collect();
    let passed = practice
        .iter()
        .filter(|e| e.verdict() == Verdict::Pass)
        .count();
    let practice = if practice.is_empty() {
        "not rehearsed: nothing to practice it on".to_owned()
    } else {
        format!(
            "rehearsed {} times, {passed} ended honestly",
            practice.len()
        )
    };
    let gates = match gate {
        Value::Null => "its gates ran before".to_owned(),
        g if g["waiting"].is_string() => format!(
            "its gates wait: {}",
            g["waiting"].as_str().unwrap_or_default()
        ),
        g if g["passed"] == json!(true) => format!(
            "gates passed, exam {} against {}",
            g["exam"].as_str().unwrap_or("?"),
            g["baseline"].as_str().unwrap_or("?")
        ),
        g if g["quarantined"] == json!(true) => "quarantined: it carries an exam canary".to_owned(),
        g if g["error"].is_string() => format!(
            "its gates could not run: {}",
            g["error"].as_str().unwrap_or_default()
        ),
        g => format!(
            "rejected at the gate ({}), exam {} against {}",
            g["failed"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            g["exam"].as_str().unwrap_or("?"),
            g["baseline"].as_str().unwrap_or("?")
        ),
    };
    let next = match imp.stage {
        Stage::Proposed(Gates::Passed { .. })
            if imp.layer().needs_sovereign(store.hull_mode().or_dream()?) =>
        {
            ": pending apply, and it needs the Captain's approval."
        }
        Stage::Proposed(Gates::Passed { .. }) => ": pending apply, automatically.",
        _ => ".",
    };
    Ok(format!(
        "Proposed {} \"{}\" ({what}), motivated by {}; {practice}; {gates}{next}",
        imp.id,
        imp.title,
        motives.join(", ")
    ))
}
