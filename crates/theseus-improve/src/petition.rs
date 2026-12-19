//! Asking the sovereign. Each question runs in a gate execution of its own whose only call is
//! `petition.ask`, as the crew's dispatcher asks; the TUI and the CLI answer it like any other
//! petition, and the answer resumes it.

use std::path::Path;

use serde_json::Value;
use theseus_host::{Engine, Grant, Launch, RunOutcome};
use theseus_ledger::{ExecutionId, Ledger, Origin, PetitionId, Status};

use crate::{Error, Result};

fn engine(ledger: &Path) -> Result<Engine> {
    let mut engine = Engine::new(Ledger::open(ledger)?);
    engine.grant = Grant::only(["petition.ask"]);
    Ok(engine)
}

/// Opens a petition; returns the execution that asks and the petition.
pub(crate) fn ask(ledger: &Path, question: &str, run: &str) -> Result<(ExecutionId, PetitionId)> {
    let mut engine = engine(ledger)?;
    let id = engine.start(Launch {
        code: format!(
            "return await petition.ask({{ question: {} }});\n",
            Value::from(question)
        ),
        origin: Origin::Gate,
        role: "shipwright".into(),
        model: None,
        run_id: Some(run.to_owned()),
    })?;
    match engine.run(id)? {
        RunOutcome::Parked { petition, .. } => Ok((id, petition)),
        other => Err(Error::Invalid(format!(
            "{id}: the petition did not wait for the sovereign: {other:?}"
        ))),
    }
}

/// The petition an asking execution opened.
pub(crate) fn petition_of(ledger: &Ledger, execution: ExecutionId) -> Result<PetitionId> {
    ledger
        .petition_at(execution, 1)?
        .map(|p| p.id)
        .ok_or_else(|| Error::Invalid(format!("{execution} opened no petition")))
}

/// Runs an answered petition's execution to its end, so nothing is left to resume.
pub(crate) fn close(ledger: &Path, execution: ExecutionId) -> Result<()> {
    let mut engine = engine(ledger)?;
    if engine.ledger.execution(execution)?.status == Status::Running {
        engine.run(execution)?;
    }
    Ok(())
}
