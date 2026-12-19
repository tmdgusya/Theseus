//! ③ Rehearse's default and ④ Anticipate (dreaming.md §3).
//!
//! Rehearse belongs to the fantasy and self-improvement crates; until one is plugged in, the
//! phase says plainly that nothing was rehearsed. Anticipate prepares a briefing for each of the
//! next Tasks to sail: the thread from its Goal up to the Vision, the concepts around that Goal,
//! and what tonight's Replay proposed about the same Goal.

use serde_json::{Value, json};
use theseus_host::thread_path;
use theseus_ledger::{TaskId, TaskStatus};

use crate::DreamError;
use crate::spec::Phase;
use crate::step::{Cx, Done, Step, StepEnd, StepFuture};

/// The Rehearse phase when no rehearser is installed.
pub struct NoRehearsal;

impl Step for NoRehearsal {
    fn phase(&self) -> Phase {
        Phase::Rehearse
    }

    fn role(&self) -> &str {
        "shipwright"
    }

    fn run<'a>(&'a self, _: &'a mut Cx<'_>) -> StepFuture<'a> {
        Box::pin(async {
            Ok(StepEnd::Done(Done {
                summary: json!({
                    "line": "Rehearse: no rehearser is installed, so nothing was rehearsed.",
                    "rehearsed": 0,
                }),
                cut: Vec::new(),
            }))
        })
    }
}

pub struct Anticipate;

impl Step for Anticipate {
    fn phase(&self) -> Phase {
        Phase::Anticipate
    }

    fn role(&self) -> &str {
        "navigator"
    }

    fn run<'a>(&'a self, cx: &'a mut Cx<'_>) -> StepFuture<'a> {
        Box::pin(async move { anticipate(cx) })
    }
}

/// What tonight's Replay proposed about `serves`.
fn proposals_about(cx: &Cx<'_>, serves: &str) -> Vec<Value> {
    cx.earlier
        .get(&Phase::Replay)
        .and_then(|s| s["proposals"].as_array())
        .into_iter()
        .flatten()
        .filter(|p| {
            p["serves"]
                .as_array()
                .is_some_and(|goals| goals.iter().any(|g| g == serves))
        })
        .map(|p| json!({ "proposal": p["proposal"], "kind": p["kind"], "target": p["target"] }))
        .collect()
}

fn anticipate(cx: &mut Cx<'_>) -> Result<StepEnd, DreamError> {
    let mut next = Vec::new();
    for task in cx.ledger.tasks(TaskStatus::Proposed)? {
        if next.len() == cx.config.anticipate {
            break;
        }
        if task.id == cx.dream.task {
            continue;
        }
        let mut ready = true;
        for dep in &task.after {
            ready &= cx.ledger.task(*dep)?.status == TaskStatus::Done;
        }
        if ready {
            next.push(task);
        }
    }
    let mut briefed: Vec<TaskId> = Vec::new();
    for task in &next {
        if cx.preempted() {
            return Ok(StepEnd::Yielded);
        }
        let bundle = cx.canon.bundle();
        let why = bundle.why(&task.serves).map(|w| thread_path(bundle, &w));
        let related: Vec<Value> = bundle
            .related(&task.serves, None)
            .into_iter()
            .map(|e| {
                let other = if e.from.as_str() == task.serves {
                    &e.to
                } else {
                    &e.from
                };
                json!({
                    "from": e.from.as_str(),
                    "rel": e.rel,
                    "to": e.to.as_str(),
                    "title": bundle.read(other.as_str()).and_then(|c| c.title.clone()),
                })
            })
            .collect();
        let briefing = json!({
            "task": task.id.to_string(),
            "title": task.title,
            "serves": task.serves,
            "why": why,
            "related": related,
            "proposals": proposals_about(cx, &task.serves),
            "prepared_by": cx.execution().to_string(),
        });
        let store = cx.store;
        let run = cx.dream.run;
        let id = task.id;
        cx.call("briefing.stage", &json!({ "task": id.to_string() }), |_| {
            store.put_briefing(run, id, &briefing)?;
            Ok(json!(id.to_string()))
        })?;
        briefed.push(id);
    }
    let ids: Vec<String> = briefed.iter().map(ToString::to_string).collect();
    let line = match ids.len() {
        0 => "Anticipated: no Task is ready to sail next.".to_owned(),
        1 => format!("Anticipated: a briefing is ready for {}.", ids[0]),
        n => format!(
            "Anticipated: briefings are ready for {n} Tasks ({}).",
            ids.join(", ")
        ),
    };
    Ok(StepEnd::Done(Done {
        summary: json!({ "line": line, "briefed": ids }),
        cut: Vec::new(),
    }))
}
