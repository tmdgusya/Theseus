use std::rc::Rc;

use serde_json::Value;
use theseus_canon::Canon;
use theseus_ledger::{Execution, Grade, Seq, Verdict};

use crate::effects::parse_change;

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
            (Grade::Once, Some(answer)) => judged(answer),
            _ => Decision::Allow,
        }
    }
}

/// Charter article 1: a `canon.propose` that touches Philosophy or the Vision waits for the
/// sovereign, and goes through only if the answer is `approve`. Every other call is `then`'s.
pub struct Sovereign {
    pub canon: Rc<Canon>,
    pub then: Box<dyn Policy>,
}

impl Policy for Sovereign {
    fn before_effect(&self, call: &HostCall<'_>, grade: Grade, ctx: &RunCtx<'_>) -> Decision {
        let sovereign = (call.name == "canon.propose")
            .then(|| parse_change(call.args.first()).ok())
            .flatten()
            .and_then(|change| Some((self.canon.check(&change).ok()?, change)))
            .filter(|(checked, _)| checked.sovereign);
        let Some((_, change)) = sovereign else {
            return self.then.before_effect(call, grade, ctx);
        };
        match ctx.answer {
            None => Decision::Park {
                question: format!(
                    "A crew asks to put forward a change to {}, which says what this project is for or what it holds to. Its reason: {}",
                    change.target(),
                    call.args.get(1).and_then(Value::as_str).unwrap_or("(none)")
                ),
            },
            Some(answer) => judged(answer),
        }
    }
}
