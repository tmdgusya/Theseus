//! Tonight's improvement candidates: the procedures Abstract staged, and for each failure Replay
//! found, the change the Shipwright writes against it (GEPA's reflection, on waking evidence
//! only). A candidate carries the waking executions that motivate it.

use serde_json::Value;
use theseus_dream::spec::Phase;
use theseus_dream::{Asked, Cut, CutReason, Cx, DreamError};
use theseus_improve::{Change, ModelRef, Patch, RiggingKind, RiggingPlank, Store};
use theseus_lang::{Phrase, seen};
use theseus_ledger::{ExecutionId, Ref, content_hash};

const SHIPWRIGHT: &str = "\
You are the Shipwright of Theseus, dreaming. The crew keeps meeting the failure below in its waking \
work. Propose one change to Theseus's rigging that would have prevented it: a procedure declared \
ahead of every script the crew runs (TypeScript; it may wrap a host function), a role prompt, or a \
host API description. Answer with its name on the first line, as `plank: procedure/<name>` (or \
`prompt/<role>`, `host-api/<function>`), then its full new text in one fenced block. If only the \
engine's code can fix it, answer `plank: hull` and a unified diff of the Theseus repository in one \
fenced block. Nothing else.";

pub(crate) struct Candidate {
    pub title: String,
    pub change: Change,
    pub expected: String,
    pub author: ModelRef,
    /// The waking executions it answers.
    pub motives: Vec<ExecutionId>,
    /// Where it came from, in words.
    pub source: Phrase,
}

impl Candidate {
    /// The name its practice runs are recorded under: its plank and its text's hash.
    pub fn id(&self) -> String {
        let hash = content_hash(self.change.text().as_bytes());
        format!("{}@{}", self.change.plank(), &hash[..12])
    }

    /// What it offers a task: a procedure is declared ahead of the task's own script, as the
    /// launcher declares procedures ahead of every script. Nothing else is practiced here: a
    /// prompt changes only what a model writes, and a patch changes the engine itself.
    pub fn script(&self, code: &str) -> Option<String> {
        match &self.change {
            Change::Rigging { plank, text } if plank.kind() == RiggingKind::Procedure => {
                Some(format!("{text}\n{code}"))
            }
            _ => None,
        }
    }

    /// Already in force, or already in the archive: proposed before, whatever became of it.
    pub fn known(&self, store: &Store) -> theseus_improve::Result<bool> {
        if let Change::Rigging { text, .. } = &self.change
            && store
                .current(&self.change.plank())?
                .and_then(|p| p.content)
                .as_deref()
                == Some(text.as_str())
        {
            return Ok(true);
        }
        Ok(store
            .improvements()?
            .iter()
            .any(|i| i.change == self.change))
    }
}

fn executions(refs: &Value) -> Vec<ExecutionId> {
    let mut out: Vec<ExecutionId> = refs
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| match r {
            Value::Number(n) => n.as_i64().map(ExecutionId),
            Value::String(s) => match s.parse::<Ref>().ok()? {
                Ref::Exec(e) | Ref::Call(e, _) => Some(e),
                _ => None,
            },
            _ => None,
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The procedure candidates Abstract staged, as improvements of the procedure library.
pub(crate) fn habits(summary: &Value) -> Vec<Candidate> {
    summary["candidates"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let name = c["name"].as_str()?;
            let plank: RiggingPlank = format!("procedure/{name}").parse().ok()?;
            Some(Candidate {
                title: format!("Promote the habit {name} to a procedure"),
                change: Change::Rigging {
                    plank,
                    text: c["source"].as_str()?.to_owned(),
                },
                expected: format!(
                    "The crew calls {name}{} where it kept writing the same script.",
                    c["signature"].as_str().unwrap_or_default()
                ),
                author: "theseus/abstract".parse().ok()?,
                motives: executions(&c["derived_from_runs"]),
                source: Phrase::of(|l| l.night.the_habit(&name)),
            })
        })
        .collect()
}

pub(crate) enum Reflected {
    Candidate(Box<Candidate>),
    Cut(Cut),
    Preempted,
}

/// Asks the Shipwright for a change against one failure Replay found. `in_force` names the
/// rigging planks in force; `base` is the repository line's head, for a patch.
pub(crate) async fn reflect(
    cx: &mut Cx<'_>,
    failure: &Value,
    in_force: &[String],
    base: Option<&str>,
) -> Result<Reflected, DreamError> {
    let title = failure["title"].as_str().unwrap_or("A failure");
    let prompt = format!(
        "{title}.\nEvidence from Theseus's waking executions:\n{}\n\nRigging planks in force: {}.",
        failure["evidence"].as_str().unwrap_or_default(),
        if in_force.is_empty() {
            "none".to_owned()
        } else {
            in_force.join(", ")
        }
    );
    let cut = |what: Phrase, reason| {
        Ok(Reflected::Cut(Cut {
            phase: Phase::Rehearse,
            what: Phrase::with(|l| format!("{}: {}", seen(title, l), what.is(l))),
            reason,
        }))
    };
    let answer = match cx.ask(SHIPWRIGHT, &prompt).await? {
        Asked::Answer { text, .. } => text,
        Asked::Preempted => return Ok(Reflected::Preempted),
        Asked::NoMind => {
            return cut(Phrase::of(|l| l.night.no_writer), CutReason::Failed);
        }
        Asked::OverBudget => {
            return cut(
                Phrase::of(|l| l.night.no_budget_to_write),
                CutReason::Budget,
            );
        }
        Asked::Failed(why) => {
            return cut(
                Phrase::of(|l| l.night.model_failed(&why)),
                CutReason::Failed,
            );
        }
    };
    let author = cx
        .mind()
        .map(|m| format!("{}/{}", m.model.provider.0, m.model.id))
        .unwrap_or_default();
    let (change, author) = match (parse(&answer, base), author.parse::<ModelRef>()) {
        (Ok(change), Ok(author)) => (change, author),
        (Err(why), _) => {
            return cut(Phrase::of(|l| l.night.no_change(&why)), CutReason::Failed);
        }
        (_, Err(e)) => return cut(Phrase::of(|l| l.night.no_author(&e)), CutReason::Failed),
    };
    Ok(Reflected::Candidate(Box::new(Candidate {
        title: format!("Rig against: {title}"),
        change,
        expected: format!("Waking runs stop ending this way: {title}."),
        author,
        motives: executions(&failure["executions"]),
        source: Phrase::with(|l| l.night.what_was_seen(&seen(title, l))),
    })))
}

/// `plank: <name>` and one fenced block: the plank's new text, or for `hull` a unified diff.
fn parse(answer: &str, base: Option<&str>) -> Result<Change, String> {
    let name = answer
        .lines()
        .find_map(|l| l.trim().strip_prefix("plank:"))
        .map(str::trim)
        .ok_or("it names no `plank:`")?;
    let body = fenced(answer).ok_or("it has no fenced block")?;
    if name == "hull" {
        let base = base.ok_or("there is no repository line to patch")?;
        return Patch::parse(base, &body)
            .map(Change::Patch)
            .map_err(|e| e.to_string());
    }
    let plank: RiggingPlank = name
        .parse()
        .map_err(|e: theseus_improve::Error| e.to_string())?;
    Ok(Change::Rigging { plank, text: body })
}

/// The text of the first fenced block, if there is one.
pub(crate) fn fenced(text: &str) -> Option<String> {
    let mut lines = text.lines();
    lines.find(|l| l.trim_start().starts_with("```"))?;
    let body: Vec<&str> = lines
        .take_while(|l| !l.trim_start().starts_with("```"))
        .collect();
    Some(body.join("\n") + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_reads_as_a_plank_and_its_text() {
        let answer = "plank: procedure/guard\n```ts\nconst x = 1;\n```\n";
        match parse(answer, None).unwrap() {
            Change::Rigging { plank, text } => {
                assert_eq!(plank.to_string(), "procedure/guard");
                assert_eq!(text, "const x = 1;\n");
            }
            other => panic!("{other:?}"),
        }
        assert!(parse("plank: procedure/guard\nno block", None).is_err());
        assert!(parse("```ts\nx\n```", None).is_err());
        assert!(parse("plank: engine/x\n```\nx\n```", None).is_err());
        assert!(
            parse("plank: hull\n```diff\n--- a/x\n+++ b/x\n```", None).is_err(),
            "a patch needs a line to apply to"
        );
        let patch = parse(
            "plank: hull\n```diff\n--- a/spec/X.tla\n+++ b/spec/X.tla\n@@ -1 +1 @@\n-a\n+b\n```",
            Some("abc123"),
        )
        .unwrap();
        assert_eq!(patch.layer(), theseus_improve::Layer::Keel);
    }
}
