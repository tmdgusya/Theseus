use serde_json::Value;
use theseus_ledger::{Execution, Grade, Seq, Verdict};

/// A host call as the policy sees it, before anything is journaled.
pub struct HostCall<'a> {
    pub name: &'a str,
    pub args: &'a [Value],
    pub seq: Seq,
}

pub struct RunCtx<'a> {
    pub execution: &'a Execution,
    /// The sovereign's answer to a petition this policy opened for this very call, if any.
    pub answer: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// Ask the sovereign first. The call is not journaled; after the answer the execution resumes
    /// and the policy decides again with [`RunCtx::answer`] set. It offers
    /// [`theseus_ledger::VERDICTS`].
    Park {
        question: String,
    },
    /// Journaled as a `Denied` error, which the script receives.
    Deny {
        reason: String,
    },
}

/// What the sovereign's answer makes of the call. The ledger takes nothing but a verdict; an
/// answer from before it did so stands as the refusal it was.
fn judged(answer: &str) -> Decision {
    let reason = match Verdict::said(answer) {
        Some((Verdict::Approved, _)) => return Decision::Allow,
        Some((Verdict::Rejected, Some(words))) => format!("the sovereign said no: {words:?}"),
        Some((Verdict::Rejected, None)) => "the sovereign said no".to_owned(),
        None => format!("the sovereign answered {answer:?}"),
    };
    Decision::Deny { reason }
}

/// Consulted once per call the journal has not seen; replayed calls are never re-decided.
pub trait Policy {
    fn before_effect(&self, call: &HostCall<'_>, grade: Grade, ctx: &RunCtx<'_>) -> Decision;
}

/// The default (charter article 6): never ask. A change to the World needs no question of its own
/// here: `canon.propose` changes nothing, and what it proposes waits for the sovereign (charter
/// article 1). A no to a question that an earlier Theseus asked about a call still stands.
pub struct Yolo;

impl Policy for Yolo {
    fn before_effect(&self, _: &HostCall<'_>, _: Grade, ctx: &RunCtx<'_>) -> Decision {
        ctx.answer.map_or(Decision::Allow, judged)
    }
}

/// Asks before every `once` call; runs it only if the answer is `approve`.
pub struct Guarded;

impl Policy for Guarded {
    fn before_effect(&self, call: &HostCall<'_>, grade: Grade, ctx: &RunCtx<'_>) -> Decision {
        match (grade, ctx.answer) {
            (Grade::Once, None) => Decision::Park {
                question: format!(
                    "Allow {} {}? Answer `approve` to run it.",
                    call.name,
                    Value::from(call.args.to_vec())
                ),
            },
            (Grade::Once, Some(answer)) => judged(answer),
            _ => Decision::Allow,
        }
    }
}
