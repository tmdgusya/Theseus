use serde_json::Value;
use theseus_ledger::{Execution, Grade, Seq};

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
    /// and the policy decides again with [`RunCtx::answer`] set.
    Park {
        question: String,
    },
    /// Journaled as a `Denied` error, which the script receives.
    Deny {
        reason: String,
    },
}

/// Consulted once per call the journal has not seen; replayed calls are never re-decided.
pub trait Policy {
    fn before_effect(&self, call: &HostCall<'_>, grade: Grade, ctx: &RunCtx<'_>) -> Decision;
}

/// The default (charter article 6): never ask.
pub struct Yolo;

impl Policy for Yolo {
    fn before_effect(&self, _: &HostCall<'_>, _: Grade, _: &RunCtx<'_>) -> Decision {
        Decision::Allow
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
            (Grade::Once, Some("approve")) => Decision::Allow,
            (Grade::Once, Some(answer)) => Decision::Deny {
                reason: format!("the sovereign answered {answer:?}"),
            },
            _ => Decision::Allow,
        }
    }
}
