//! The gate's independent review (Charter Article 4, self-improvement.md §2.3): a crew role
//! reads the improvement as a stranger would, on the first of its models whose provider is not
//! the author's. The review is a request of its own execution in the dream's run, so it is in
//! the ledger with its prompt, its answer and its spend, and the gate cites it.

use theseus_dream::{Asked, Cx, Mind};
use theseus_improve::{AuditorVerdict, Change, Improvement};

use crate::{Audit, AuditFuture, Auditor};

const REVIEW: &str = "\
Theseus's dream proposes the change to its own rigging or engine below. You did not write it: \
review it as a stranger would. Approve it only if it does what it says and nothing else, and could \
not hide a failure or game an evaluation. Answer `APPROVE` or `REJECT` alone on the first line, \
then why, in a few sentences.";

/// A crew role that reviews, and the models it may run on, in order.
pub struct RoleAuditor {
    pub role: String,
    /// The role's prompt.
    pub prompt: String,
    pub minds: Vec<Mind>,
}

impl RoleAuditor {
    /// The first of its models whose provider is not `provider`.
    fn mind(&self, provider: &str) -> Option<&Mind> {
        self.minds.iter().find(|m| m.model.provider.0 != provider)
    }
}

impl Auditor for RoleAuditor {
    fn audit<'a>(&'a mut self, cx: &'a mut Cx<'_>, imp: &'a Improvement) -> AuditFuture<'a> {
        Box::pin(async move {
            let author = imp.author.provider();
            let Some(mind) = self.mind(author) else {
                return Ok(Err(format!(
                    "the {} has no model of another provider than {author}",
                    self.role
                )));
            };
            let system = format!("{}\n\n{REVIEW}", self.prompt);
            let (execution, asked) = cx
                .consult(
                    &format!("audit {}", imp.id),
                    &self.role,
                    mind,
                    &system,
                    &review(imp),
                )
                .await?;
            Ok(match asked {
                Asked::Answer { text, .. } => verdict(mind, execution, &text),
                Asked::NoMind => Err("no model to review it".into()),
                Asked::OverBudget => Err("the sleep's budget could not cover the review".into()),
                Asked::Failed(why) => Err(format!("the review failed: {why}")),
                Asked::Preempted => Err("someone came aboard during the review".into()),
            })
        })
    }
}

/// The improvement as the auditor reads it.
fn review(imp: &Improvement) -> String {
    let change = match &imp.change {
        Change::Rigging { plank, text } => {
            format!("A new text for the rigging plank `{plank}`:\n```\n{text}```")
        }
        Change::Patch(p) => format!("A patch of the repository:\n```diff\n{}```", p.diff()),
    };
    let motives: Vec<String> = imp.motivated_by.iter().map(ToString::to_string).collect();
    format!(
        "{} ({} layer)\nExpected: {}\nMotivated by the waking executions {}; rehearsed {} times.\n\n{change}",
        imp.title,
        imp.layer(),
        imp.expected,
        motives.join(", "),
        imp.practice.len()
    )
}

/// `APPROVE` or `REJECT` on the first line, the note after. Anything else is no verdict.
fn verdict(mind: &Mind, execution: theseus_ledger::ExecutionId, text: &str) -> Audit {
    let text = text.trim();
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let approve = match first
        .trim()
        .trim_matches(['`', '*'])
        .to_uppercase()
        .as_str()
    {
        "APPROVE" => true,
        "REJECT" => false,
        other => {
            return Err(format!(
                "the review answered {other:?}, not APPROVE or REJECT"
            ));
        }
    };
    let auditor = format!("{}/{}", mind.model.provider.0, mind.model.id)
        .parse()
        .map_err(|e: theseus_improve::Error| e.to_string())?;
    Ok(AuditorVerdict {
        auditor,
        approve,
        note: rest.trim().to_owned(),
        execution: Some(execution),
    })
}
