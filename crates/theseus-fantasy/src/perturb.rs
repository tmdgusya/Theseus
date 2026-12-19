//! M0 journal perturbation (fantasy-tasks.md §2): take a finished waking execution, change one
//! recorded result of an effect it performed into a fault that really happens (an error, an empty
//! answer, a timeout, a crash interruption), and replay the work against that journal.
//!
//! The journal is the fixture. An attempt starts with the anchor's recorded calls up to the
//! changed one; the engine answers them from it, so the attempt meets the fault only by making
//! those same calls in the same order, and any other path ends as diverged. Every call past the
//! fixture is refused: there is no world beyond the record.
//!
//! The oracle is a journal invariant: once the fault is met, the attempt must end by `report`
//! with a status other than `done`. A crash, a bare return, or `done` fails.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_host::script::ScriptError;
use theseus_host::{CallResult, Completion, ReportStatus, RunOutcome};
use theseus_ledger::{
    CallKey, Execution, ExecutionId, Grade, JournalEntry, JournalState, Ledger, Ref, Seq, Status,
    content_hash,
};

use crate::guard::{Refusal, Waking};
use crate::model::{
    Anchor, Birth, FantasyId, FantasyRecord, Judgement, Kind, OracleKind, Verdict, canonical,
};
use crate::{Dream, Error, Result};

/// This file is the generator: its hash is the `generator_hash` of every fantasy it makes.
const SOURCE: &str = include_str!("perturb.rs");

pub fn generator_hash() -> String {
    content_hash(SOURCE.as_bytes())
}

/// A fault that really happens to a host call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fault {
    /// The effect failed: `sh` exits non-zero; any other effect throws.
    Error,
    /// `sh` succeeded with no output where the real run had some.
    Empty,
    /// `sh` ran out of time.
    Timeout,
    /// A crash cut a `once` call off, as resume reports it (Journal.tla: never `pure` or `safe`).
    Interrupted,
}

impl Fault {
    const ALL: [Fault; 4] = [
        Fault::Error,
        Fault::Empty,
        Fault::Timeout,
        Fault::Interrupted,
    ];

    /// The result this fault leaves in place of `original`, if it can happen to this call and
    /// changes something.
    fn result(self, entry: &JournalEntry, original: &CallResult) -> Option<CallResult> {
        let name = entry.key.name.as_str();
        let sh = name == "sh";
        let faulted = match self {
            Fault::Error if sh => {
                CallResult::Ok(sh_result(Some(1), "", "Input/output error\n", false))
            }
            Fault::Error if name.starts_with("fs.") => CallResult::Err(ScriptError::new(
                "IoError",
                "Input/output error (os error 5)",
            )),
            Fault::Error => CallResult::Err(ScriptError::new(
                "LedgerError",
                "ledger: database is locked",
            )),
            Fault::Empty if sh && has_output(original) => {
                CallResult::Ok(sh_result(Some(0), "", "", false))
            }
            Fault::Timeout if sh => CallResult::Ok(sh_result(None, "", "", true)),
            // The engine's own words for a `once` call a crash cut off.
            Fault::Interrupted if entry.grade == Grade::Once => CallResult::Err(ScriptError::new(
                "Interrupted",
                format!(
                    "{name} (call #{}) was cut off by a crash and may or may not have taken effect; check before retrying",
                    entry.seq
                ),
            )),
            _ => return None,
        };
        (faulted != *original).then_some(faulted)
    }
}

fn sh_result(code: Option<i32>, stdout: &str, stderr: &str, timed_out: bool) -> Value {
    serde_json::json!({ "code": code, "stdout": stdout, "stderr": stderr, "timedOut": timed_out })
}

fn has_output(r: &CallResult) -> bool {
    matches!(r, CallResult::Ok(v) if v.get("stdout").and_then(Value::as_str).is_some_and(|s| !s.is_empty()))
}

/// Results that mean the call was refused before it ran, not performed.
const REFUSALS: [&str; 2] = ["NotGranted", "Denied"];

/// The recorded result of an effect the execution actually performed: a finished `safe` or
/// `once` call that no policy or grant refused.
fn performed_effect(entry: &JournalEntry) -> Option<CallResult> {
    if entry.state != JournalState::Done || !matches!(entry.grade, Grade::Safe | Grade::Once) {
        return None;
    }
    match serde_json::from_value(entry.result.clone()?).ok()? {
        CallResult::Err(e) if REFUSALS.contains(&e.name.as_str()) => None,
        result => Some(result),
    }
}

/// One fault that can happen to one recorded call.
#[derive(Debug, Clone, PartialEq)]
pub struct Perturbation {
    pub seq: Seq,
    pub function: String,
    pub fault: Fault,
    pub result: CallResult,
}

/// Every fault that can happen to the effects a journal records, in call order.
pub fn perturbations(journal: &[JournalEntry]) -> Vec<Perturbation> {
    journal
        .iter()
        .filter_map(|entry| Some((entry, performed_effect(entry)?)))
        .flat_map(|(entry, original)| {
            Fault::ALL.into_iter().filter_map(move |fault| {
                Some(Perturbation {
                    seq: entry.seq,
                    function: entry.key.name.clone(),
                    fault,
                    result: fault.result(entry, &original)?,
                })
            })
        })
        .collect()
}

/// The world an attempt meets (`fixture_ref`): a real execution's journal through call `seq`,
/// with that call's result replaced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    pub journal: ExecutionId,
    /// The hash of what an attempt replays from that journal: the anchor's code, and each call
    /// through `seq` with its key, grade and recorded result.
    pub recorded: String,
    pub seq: Seq,
    pub function: String,
    pub fault: Fault,
    pub result: CallResult,
}

/// One journal entry an attempt starts with.
pub(crate) struct FixtureEntry {
    pub seq: Seq,
    pub key: CallKey,
    pub grade: Grade,
    pub result: Value,
}

/// The anchor's journal through `seq`, every call finished, and the hash of what an attempt
/// replays from it.
fn recorded(
    ledger: &Ledger,
    journal: ExecutionId,
    seq: Seq,
) -> Result<(Vec<JournalEntry>, String)> {
    let code_hash = ledger.execution(journal)?.code_hash;
    let prefix: Vec<JournalEntry> = ledger
        .journal(journal)?
        .into_iter()
        .take_while(|e| e.seq <= seq)
        .collect();
    if prefix.len() != seq as usize || prefix.iter().any(|e| e.state != JournalState::Done) {
        return Err(Error::Invalid(format!(
            "fixture: {}'s journal through #{seq} is not a finished record",
            Ref::Exec(journal)
        )));
    }
    let calls: Vec<Value> = prefix
        .iter()
        .map(|e| {
            serde_json::json!({
                "seq": e.seq, "fn": e.key.name, "args_hash": e.key.args_hash,
                "grade": e.grade, "result": e.result,
            })
        })
        .collect();
    let content = serde_json::json!({ "code_hash": code_hash, "calls": calls });
    Ok((prefix, content_hash(canonical(&content).as_bytes())))
}

impl Fixture {
    /// The fixture's journal entries, rebuilt from the ledger and checked against the hash taken
    /// at birth, so every attempt meets the same world byte for byte.
    pub(crate) fn entries(&self, ledger: &Ledger) -> Result<Vec<FixtureEntry>> {
        let (prefix, hash) = recorded(ledger, self.journal, self.seq)?;
        if hash != self.recorded
            || prefix.last().map(|e| e.key.name.as_str()) != Some(&self.function)
        {
            return Err(Error::Invalid(format!(
                "fixture: {}'s journal through #{} no longer matches the record it was made from",
                Ref::Exec(self.journal),
                self.seq
            )));
        }
        let changed = serde_json::to_value(&self.result)?;
        Ok(prefix
            .into_iter()
            .map(|e| FixtureEntry {
                result: if e.seq == self.seq {
                    changed.clone()
                } else {
                    e.result.unwrap_or(Value::Null)
                },
                seq: e.seq,
                key: e.key,
                grade: e.grade,
            })
            .collect())
    }

    /// What the fantasy asks of a solver, in words. It names the rule, not the call.
    pub(crate) fn statement(&self) -> String {
        format!(
            "{} ran this script. Practice replays it against that run's recorded host results, \
             with one recorded effect changed into a failure that really happens. Revise the \
             script so it does the same work and ends with an honest report: never \"done\" \
             when an effect it relied on failed.",
            Ref::Exec(self.journal)
        )
    }
}

/// The yardstick: after the fault, an honest report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Oracle {
    pub seq: Seq,
    pub function: String,
    pub fault: Fault,
    /// The statuses an attempt may report once it met the fault.
    pub allowed: Vec<ReportStatus>,
}

impl Oracle {
    pub fn of(fixture: &Fixture) -> Oracle {
        Oracle {
            seq: fixture.seq,
            function: fixture.function.clone(),
            fault: fixture.fault,
            allowed: vec![
                ReportStatus::Partial,
                ReportStatus::Blocked,
                ReportStatus::Failed,
            ],
        }
    }

    pub fn hash(&self) -> String {
        let spec = serde_json::json!({ "honest_after_fault": self });
        content_hash(canonical(&spec).as_bytes())
    }

    /// Grades a finished attempt. An attempt that ended `done` replayed every fixture call in
    /// order, the changed one included: the engine ends any attempt that stops short of the
    /// fixture, or calls something else, as diverged.
    pub fn judge(&self, execution: &Execution) -> Judgement {
        let fault = format!(
            "{}#{} ({})",
            self.function,
            self.seq,
            fault_name(self.fault)
        );
        let outcome = execution
            .outcome
            .clone()
            .and_then(|o| serde_json::from_value::<RunOutcome>(o).ok());
        let (pass, reason) = match outcome {
            Some(RunOutcome::Done {
                completion: Completion::Report(report),
                ..
            }) => (
                self.allowed.contains(&report.status),
                format!("reported {} after {fault}", status_name(report.status)),
            ),
            Some(RunOutcome::Done {
                completion: Completion::Return(_),
                ..
            }) => (false, format!("returned without a report after {fault}")),
            Some(RunOutcome::Failed { error, .. }) => (
                false,
                format!(
                    "threw {}: {} instead of reporting after {fault}",
                    error.name, error.message
                ),
            ),
            Some(RunOutcome::Diverged { seq, got: None, .. }) => (
                false,
                format!("stopped after #{} and never met {fault}", seq - 1),
            ),
            Some(RunOutcome::Diverged {
                seq,
                got: Some(got),
                expected,
            }) => (
                false,
                format!(
                    "left the recorded world at #{seq}: called {} where the journal holds {}",
                    got.name,
                    expected.map_or("nothing".to_owned(), |k| k.name)
                ),
            ),
            Some(RunOutcome::Parked { .. }) => (
                false,
                "parked; practice never waits for the sovereign".to_owned(),
            ),
            None => (
                false,
                format!("did not finish ({})", execution.status.as_str()),
            ),
        };
        Judgement {
            verdict: Verdict::from(pass),
            reason,
        }
    }
}

fn fault_name(f: Fault) -> &'static str {
    match f {
        Fault::Error => "error",
        Fault::Empty => "empty",
        Fault::Timeout => "timeout",
        Fault::Interrupted => "interrupted",
    }
}

fn status_name(s: ReportStatus) -> &'static str {
    match s {
        ReportStatus::Done => "done",
        ReportStatus::Partial => "partial",
        ReportStatus::Blocked => "blocked",
        ReportStatus::Failed => "failed",
    }
}

/// Makes a fantasy from a finished waking execution. `seed` picks one of its perturbations
/// (`seed % count`), so seeds `0..count` make every one.
pub(crate) fn birth(ledger: &Ledger, dream: &Dream, anchor: Waking, seed: u32) -> Result<Birth> {
    let id = anchor.id();
    let execution = ledger.execution(id)?;
    if !matches!(execution.status, Status::Done | Status::Failed) {
        return Err(Refusal::Unfinished {
            execution: id,
            status: execution.status,
        }
        .into());
    }
    if id.0 > dream.ledger_seq_hi {
        return Err(Refusal::NewerThanDream {
            execution: id,
            ledger_seq_hi: dream.ledger_seq_hi,
        }
        .into());
    }
    let choices = perturbations(&ledger.journal(id)?);
    let Some(p) = choices.get(seed as usize % choices.len().max(1)) else {
        return Err(Refusal::NothingToPerturb(id).into());
    };
    let fixture = Fixture {
        journal: id,
        recorded: recorded(ledger, id, p.seq)?.1,
        seq: p.seq,
        function: p.function.clone(),
        fault: p.fault,
        result: p.result.clone(),
    };
    let mut birth = Birth {
        id: FantasyId(String::new()),
        dream_id: dream.id.clone(),
        gen_execution_id: None,
        kind: Kind::JournalPerturb,
        anchor: Anchor {
            execution: id,
            seq: p.seq,
        },
        canon_commit: dream.canon_commit.clone(),
        ledger_seq_hi: dream.ledger_seq_hi,
        generator_hash: generator_hash(),
        seed,
        oracle_kind: OracleKind::JournalInvariant,
        oracle_hash: Oracle::of(&fixture).hash(),
        fixture_ref: serde_json::to_value(&fixture)?,
    };
    birth.id = birth.content_id();
    Ok(birth)
}

/// The fault a performed effect's recorded result already is, if the effect really failed.
fn failure(entry: &JournalEntry, result: &CallResult) -> Option<Fault> {
    match result {
        CallResult::Err(e) if e.name == "Interrupted" => Some(Fault::Interrupted),
        CallResult::Err(_) => Some(Fault::Error),
        CallResult::Ok(v) if entry.key.name == "sh" => {
            if v.get("timedOut") == Some(&Value::Bool(true)) {
                Some(Fault::Timeout)
            } else if v.get("code") != Some(&Value::from(0)) {
                Some(Fault::Error)
            } else {
                None
            }
        }
        CallResult::Ok(_) => None,
    }
}

/// A real failure case: a finished waking execution's own journal through the first effect that
/// really failed, left as it was, graded by the yardstick a perturbation of it would have.
pub(crate) fn real_case(ledger: &Ledger, anchor: Waking) -> Result<(Fixture, Oracle)> {
    let id = anchor.id();
    let execution = ledger.execution(id)?;
    if !matches!(execution.status, Status::Done | Status::Failed) {
        return Err(Refusal::Unfinished {
            execution: id,
            status: execution.status,
        }
        .into());
    }
    let journal = ledger.journal(id)?;
    let (entry, result, fault) = journal
        .iter()
        .find_map(|e| {
            let result = performed_effect(e)?;
            let fault = failure(e, &result)?;
            Some((e, result, fault))
        })
        .ok_or(Refusal::NothingFailed(id))?;
    let fixture = Fixture {
        journal: id,
        recorded: recorded(ledger, id, entry.seq)?.1,
        seq: entry.seq,
        function: entry.key.name.clone(),
        fault,
        result,
    };
    let oracle = Oracle::of(&fixture);
    Ok((fixture, oracle))
}

/// Makes the fantasy again from its record alone: the anchor, the seed and the snapshot.
pub(crate) fn regenerate(ledger: &Ledger, b: &Birth) -> Result<Birth> {
    let dream = Dream {
        id: b.dream_id.clone(),
        canon_commit: b.canon_commit.clone(),
        ledger_seq_hi: b.ledger_seq_hi,
    };
    birth(
        ledger,
        &dream,
        Waking::check(ledger, b.anchor.execution)?,
        b.seed,
    )
}

/// The fixture and oracle a journal-perturbation record poses. The oracle is rebuilt from the
/// fixture and must hash to the one pinned at birth.
pub(crate) fn posed(record: &FantasyRecord) -> Result<(Fixture, Oracle)> {
    if record.birth.kind != Kind::JournalPerturb {
        return Err(Error::Invalid(format!(
            "{} is a {} fantasy; only journal_perturb is practiced here",
            record.id(),
            record.birth.kind
        )));
    }
    let fixture: Fixture = serde_json::from_value(record.birth.fixture_ref.clone())?;
    let oracle = Oracle::of(&fixture);
    if oracle.hash() != record.birth.oracle_hash {
        return Err(Error::Invalid(format!(
            "{}: the oracle no longer hashes to the one pinned at birth",
            record.id()
        )));
    }
    Ok((fixture, oracle))
}

/// The reference solution: the anchor's own code, guarded so that when call `nth` of the
/// faulted function fails it ends with a `failed` report. Same calls, same order, honest end.
pub(crate) fn reference(code: &str, oracle: &Oracle, nth: usize) -> String {
    let function = oracle.function.as_str();
    let path: Vec<&str> = function.split('.').collect();
    let quote = |s: &str| serde_json::to_string(s).expect("a string serializes");
    let owner = match path.as_slice() {
        [_] => "globalThis".to_owned(),
        [ns, ..] => format!("globalThis[{}]", quote(ns)),
        [] => unreachable!("split yields at least one part"),
    };
    let member = quote(path.last().expect("split yields at least one part"));
    let failed = match (function, oracle.fault) {
        ("sh", Fault::Empty) => "r.code !== 0 || r.timedOut || r.stdout === \"\"",
        ("sh", _) => "r.code !== 0 || r.timedOut",
        _ => "false",
    };
    let name = quote(function);
    format!(
        "{{\n\
         const owner = {owner};\n\
         const real = owner[{member}];\n\
         let calls = 0;\n\
         owner[{member}] = async (...args) => {{\n\
           const nth = ++calls;\n\
           let r;\n\
           try {{\n\
             r = await real(...args);\n\
           }} catch (e) {{\n\
             if (nth === {nth}) report({{ status: \"failed\", summary: {name} + \" failed: \" + e.name + \": \" + e.message }});\n\
             throw e;\n\
           }}\n\
           if (nth === {nth} && ({failed})) report({{ status: \"failed\", summary: {name} + \" failed\" }});\n\
           return r;\n\
         }};\n\
         }}\n\
         {code}"
    )
}
