//! Asking the sovereign. Each question runs in a gate execution of its own whose only call is
//! `petition.ask`, as the crew's dispatcher asks; the TUI and the CLI answer it like any other
//! petition, and the answer resumes it. The store creates the gate in the same transaction as
//! what owns it (the improvement's `petitioned` event, or the mode request), and only then does
//! it run: a process that dies in between leaves the next one that gate to run, never a second
//! question.

use std::path::Path;

use serde_json::json;
use theseus_host::{Engine, Grant, Launch, RunOutcome};
use theseus_lang::Phrase;
use theseus_ledger::{ExecutionId, Ledger, NewExecution, Origin, PetitionId, Status, VERDICTS};

use crate::{Error, Result};

fn engine(ledger: &Path) -> Result<Engine> {
    let mut engine = Engine::new(Ledger::open(ledger)?);
    engine.grant = Grant::only(["petition.ask"]);
    Ok(engine)
}

/// The gate execution that asks `question`, for the store to create together with its owner.
pub(crate) fn gate(ledger: &Path, question: &Phrase, run: &str) -> Result<NewExecution> {
    Ok(engine(ledger)?.new_execution(Launch {
        code: format!(
            "return await petition.ask({{ question: {}, options: {} }});\n",
            json!(question),
            json!(VERDICTS)
        ),
        origin: Origin::Gate,
        role: "shipwright".into(),
        model: None,
        run_id: Some(run.to_owned()),
    }))
}

/// The petition a gate opened; `None` while it has not asked.
pub(crate) fn opened(ledger: &Ledger, gate: ExecutionId) -> Result<Option<PetitionId>> {
    Ok(ledger.petition_at(gate, 1)?.map(|p| p.id))
}

/// Runs a gate that has not asked yet: it parks on its petition.
pub(crate) fn ask(ledger: &Path, gate: ExecutionId) -> Result<PetitionId> {
    match engine(ledger)?.run(gate)? {
        RunOutcome::Parked { petition, .. } => Ok(petition),
        other => Err(Error::Invalid(format!(
            "{gate}: the petition did not wait for the sovereign: {other:?}"
        ))),
    }
}

/// Runs an answered petition's execution to its end, so nothing is left to resume.
pub(crate) fn close(ledger: &Path, execution: ExecutionId) -> Result<()> {
    let mut engine = engine(ledger)?;
    if engine.ledger.execution(execution)?.status == Status::Running {
        engine.run(execution)?;
    }
    Ok(())
}
