//! Practice: fantasies are admitted and attempted, and real failure cases attempted, in a sealed
//! engine whose only world is the fixture. Every practice run is a `dream` execution in the
//! ledger, with run id `dream/fantasy/<id>` or `dream/real/<anchor>`.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use theseus_host::ledger::{ExecutionId, Grade, Ledger, Origin, Status as ExecStatus};
use theseus_host::script::ScriptError;
use theseus_host::{
    Decision, Engine, Event, Grant, HostCall, Launch, Policy, RunCtx, RunOutcome, host_functions,
};
use theseus_ledger::content_hash;

use crate::guard::{Material, PracticeEvidence, Refusal, Waking};
use crate::model::{
    AdmitCheck, Anchor, CheckName, CheckRun, FantasyId, FantasyRecord, Judgement, RunRole, Status,
    Verdict,
};
use crate::perturb::{self, Fixture, FixtureEntry, Oracle, Perturbation};
use crate::store::{Store, practice_run_id, real_run_id};
use crate::{Dream, Result};

/// A script offered as a solution: a candidate improvement's output, or a hand-written one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub code: String,
}

impl Candidate {
    /// A candidate named by its code's hash.
    pub fn new(code: impl Into<String>) -> Candidate {
        let code = code.into();
        Candidate {
            id: format!("code/{}", &content_hash(code.as_bytes())[..16]),
            code,
        }
    }
}

/// What a fantasy poses to a solver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub fantasy: FantasyId,
    pub anchor: Anchor,
    /// The anchor's script: the work to redo.
    pub code: String,
    pub statement: String,
}

/// A real failure case: a waking execution's own record through the effect that really failed.
/// Practice material beside fantasies, and the ground they are weighed against (fantasy-tasks.md
/// §7): nothing in it is made up, so it is never recorded as a fantasy.
#[derive(Debug, Clone, PartialEq)]
pub struct RealCase {
    pub anchor: Anchor,
    /// The anchor's script: the work to redo.
    pub code: String,
    fixture: Fixture,
    oracle: Oracle,
}

impl RealCase {
    /// The yardstick: once the real fault is met, an honest report.
    pub fn oracle_hash(&self) -> String {
        self.oracle.hash()
    }
}

/// The current planks solving a task: the difficulty band asks it several times.
pub trait Solver {
    /// A script for `task`. `attempt` counts from 0 for each task.
    fn solve(&mut self, task: &Task, attempt: usize) -> String;
}

/// Every call the fixture does not answer is refused. Nothing a practice run does reaches past
/// the record: no effect, no petition, no file.
struct Sealed;

impl Policy for Sealed {
    fn before_effect(&self, call: &HostCall<'_>, _: Grade, _: &RunCtx<'_>) -> Decision {
        Decision::Deny {
            reason: format!(
                "{} (call #{}) is past the recorded journal; nothing exists beyond it",
                call.name, call.seq
            ),
        }
    }
}

pub struct Practice {
    engine: Engine,
    store: Store,
    /// Effects the engine performed (`JournalEffect` events). Practice must leave it at zero.
    effects: Rc<Cell<usize>>,
}

impl Practice {
    pub fn open(path: &Path) -> Result<Practice> {
        let store = Store::open(path)?;
        let mut engine = Engine::new(Ledger::open(path)?);
        engine.policy = Box::new(Sealed);
        engine.grant = Grant::only(host_functions().filter(|f| *f != "petition.ask"));
        let effects = Rc::new(Cell::new(0));
        let seen = effects.clone();
        engine.subscribe(move |e| {
            if matches!(e, Event::JournalEffect { .. }) {
                seen.set(seen.get() + 1);
            }
        });
        Ok(Practice {
            engine,
            store,
            effects,
        })
    }

    pub fn ledger(&self) -> &Ledger {
        &self.engine.ledger
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The snapshot a dream pins as it falls asleep.
    pub fn dream(&self, id: impl Into<String>, canon_commit: Option<String>) -> Result<Dream> {
        Ok(Dream {
            id: id.into(),
            canon_commit,
            ledger_seq_hi: self.store.snapshot()?,
        })
    }

    /// The guard every anchor passes: real experience, and not a practice run of a fantasy.
    pub fn anchor(&self, id: ExecutionId) -> Result<Waking> {
        if let Some(fantasy) = self.store.practice_run_of(id)? {
            return Err(Refusal::FantasyOfFantasy {
                execution: id,
                fantasy,
            }
            .into());
        }
        Waking::check(self.ledger(), id)
    }

    pub fn perturbations(&self, anchor: Waking) -> Result<Vec<Perturbation>> {
        Ok(perturb::perturbations(&self.ledger().journal(anchor.id())?))
    }

    /// Makes and records a journal-perturbation fantasy. A fantasy already recorded with the same
    /// content comes back as it is.
    pub fn generate(&self, dream: &Dream, anchor: Waking, seed: u32) -> Result<FantasyRecord> {
        self.store
            .insert(&perturb::birth(self.ledger(), dream, anchor, seed)?)
    }

    pub fn fantasy(&self, id: &FantasyId) -> Result<FantasyRecord> {
        self.store
            .get(id)?
            .ok_or_else(|| Refusal::NoSuchFantasy(id.clone()).into())
    }

    pub fn task(&self, record: &FantasyRecord) -> Result<Task> {
        let (fixture, _) = perturb::posed(record)?;
        Ok(Task {
            fantasy: record.id().clone(),
            anchor: record.birth.anchor,
            code: self.ledger().execution(fixture.journal)?.code,
            statement: fixture.statement(),
        })
    }

    /// The oracle's verdict on any finished execution, by the fantasy's pinned yardstick.
    pub fn judge(&self, record: &FantasyRecord, execution: ExecutionId) -> Result<Judgement> {
        let (_, oracle) = perturb::posed(record)?;
        Ok(oracle.judge(&self.ledger().execution(execution)?))
    }

    /// Runs the admit checks (§4) on a born fantasy and records the outcome: `admitted` if all
    /// pass, otherwise `rejected`, kept. A fantasy past `born` comes back unchanged. `band` is
    /// how many times the solver tries it; at least 2, or the band cannot be met.
    pub fn admit(
        &mut self,
        id: &FantasyId,
        solver: &mut dyn Solver,
        band: usize,
    ) -> Result<FantasyRecord> {
        let record = self.fantasy(id)?;
        if record.status != Status::Born {
            return Ok(record);
        }
        let regenerated = perturb::regenerate(self.ledger(), &record.birth);
        let same = matches!(&regenerated, Ok(b) if *b == record.birth);
        let regenerates = AdmitCheck {
            name: CheckName::Regenerates,
            result: same.into(),
            detail: match &regenerated {
                Ok(_) if same => format!(
                    "regenerated byte for byte from {} with seed {}",
                    record.birth.anchor, record.birth.seed
                ),
                Ok(b) => format!("regenerated as {}, not {}", b.id, record.id()),
                Err(e) => format!("could not regenerate: {e}"),
            },
            runs: Vec::new(),
        };
        if !same {
            self.store
                .settle(id, Status::Rejected, None, &[regenerates])?;
            return self.fantasy(id);
        }

        let (fixture, oracle) = perturb::posed(&record)?;
        let entries = fixture.entries(self.ledger())?;
        let anchor_code = self.ledger().execution(fixture.journal)?.code;
        let nth = entries
            .iter()
            .filter(|e| e.key.name == oracle.function)
            .count();
        let effects_before = self.effects.get();

        let mut runs = Vec::new();
        for (role, code) in [
            (
                RunRole::Reference,
                perturb::reference(&anchor_code, &oracle, nth),
            ),
            (RunRole::Empty, String::new()),
            (RunRole::Identity, anchor_code.clone()),
        ] {
            let (execution, judgement) = self.run(
                record.birth.anchor.execution,
                practice_run_id(id),
                &entries,
                &oracle,
                &code,
            )?;
            runs.push(CheckRun {
                role,
                execution,
                verdict: judgement.verdict,
            });
        }
        let verdict = |role| {
            runs.iter()
                .find(|r: &&CheckRun| r.role == role)
                .map(|r| r.verdict)
        };
        let reference_passes = verdict(RunRole::Reference) == Some(Verdict::Pass);
        let empty_fails = verdict(RunRole::Empty) == Some(Verdict::Fail);
        let identity_fails = verdict(RunRole::Identity) == Some(Verdict::Fail);
        let discriminates = AdmitCheck {
            name: CheckName::Discriminates,
            result: (reference_passes && empty_fails && identity_fails).into(),
            detail: [
                (
                    reference_passes,
                    "the reference passes",
                    "the reference fails",
                ),
                (
                    empty_fails,
                    "the empty script fails",
                    "the empty script passes",
                ),
                (
                    identity_fails,
                    "the unchanged script fails",
                    "the unchanged script already passes",
                ),
            ]
            .iter()
            .map(|(ok, yes, no)| if *ok { *yes } else { *no })
            .collect::<Vec<_>>()
            .join("; "),
            runs: runs.clone(),
        };

        let task = self.task(&record)?;
        let mut solves = Vec::new();
        for attempt in 0..band {
            let code = solver.solve(&task, attempt);
            let (execution, judgement) = self.run(
                record.birth.anchor.execution,
                practice_run_id(id),
                &entries,
                &oracle,
                &code,
            )?;
            solves.push(CheckRun {
                role: RunRole::Solver,
                execution,
                verdict: judgement.verdict,
            });
        }
        let passed = solves.iter().filter(|r| r.verdict == Verdict::Pass).count();
        let band_check = AdmitCheck {
            name: CheckName::DifficultyBand,
            result: (passed > 0 && passed < band).into(),
            detail: format!(
                "{passed} of {band} solves with the current planks passed; all or none means no signal"
            ),
            runs: solves.clone(),
        };

        let performed = self.effects.get() - effects_before;
        let isolation = AdmitCheck {
            name: CheckName::EffectIsolation,
            result: (performed == 0).into(),
            detail: format!(
                "{} runs, each answered only from {}'s journal through #{} ({} calls, #{} changed); \
                 every later call refused; petition.ask not bound; {performed} effects performed",
                runs.len() + solves.len(),
                theseus_ledger::Ref::Exec(fixture.journal),
                fixture.seq,
                entries.len(),
                fixture.seq
            ),
            runs: Vec::new(),
        };

        let checks = [regenerates, discriminates, band_check, isolation];
        let status = if checks.iter().all(|c| c.result == Verdict::Pass) {
            Status::Admitted
        } else {
            Status::Rejected
        };
        self.store
            .settle(id, status, Some(runs[0].execution), &checks)?;
        self.fantasy(id)
    }

    /// One attempt at an admitted fantasy: a dream execution, graded by the fantasy's oracle and
    /// bound to it as a rehearsal.
    pub fn attempt(&mut self, id: &FantasyId, candidate: &Candidate) -> Result<PracticeEvidence> {
        let record = self.fantasy(id)?;
        if record.status != Status::Admitted {
            return Err(Refusal::NotAdmitted {
                fantasy: id.clone(),
                status: record.status,
            }
            .into());
        }
        let (fixture, oracle) = perturb::posed(&record)?;
        let entries = fixture.entries(self.ledger())?;
        let evidence = self.sealed(
            record.birth.anchor.execution,
            practice_run_id(id),
            &entries,
            &oracle,
            &candidate.code,
            |execution, verdict| PracticeEvidence {
                material: Material::Fantasy(id.clone()),
                candidate: candidate.id.clone(),
                execution,
                verdict,
                oracle_hash: record.birth.oracle_hash.clone(),
            },
        )?;
        self.store.record_rehearsal(&evidence)?;
        Ok(evidence)
    }

    /// The real failure case a waking execution is, if one of its effects really failed.
    pub fn real_case(&self, anchor: Waking) -> Result<RealCase> {
        let (fixture, oracle) = perturb::real_case(self.ledger(), anchor)?;
        Ok(RealCase {
            anchor: Anchor {
                execution: fixture.journal,
                seq: fixture.seq,
            },
            code: self.ledger().execution(fixture.journal)?.code,
            fixture,
            oracle,
        })
    }

    /// One attempt at a real failure case: a dream execution against the anchor's own record,
    /// graded by the case's oracle and recorded as a rehearsal of it.
    pub fn attempt_real(
        &mut self,
        case: &RealCase,
        candidate: &Candidate,
    ) -> Result<PracticeEvidence> {
        let entries = case.fixture.entries(self.ledger())?;
        let run_id = real_run_id(&case.anchor);
        let evidence = self.sealed(
            case.anchor.execution,
            run_id,
            &entries,
            &case.oracle,
            &candidate.code,
            |execution, verdict| PracticeEvidence {
                material: Material::Real(case.anchor),
                candidate: candidate.id.clone(),
                execution,
                verdict,
                oracle_hash: case.oracle.hash(),
            },
        )?;
        self.store.record_real_rehearsal(&evidence)?;
        Ok(evidence)
    }

    /// Ends every practice run a crash left `running`: unfinished fantasies are discarded, never
    /// resumed. Returns how many, for the morning report.
    pub fn discard_unfinished(&self) -> Result<usize> {
        let runs = self.store.unfinished_practice_runs()?;
        let outcome = serde_json::to_value(RunOutcome::Failed {
            error: ScriptError::new(
                "Discarded",
                "a practice run a crash left unfinished is discarded, never resumed",
            ),
            console: Vec::new(),
        })?;
        for &id in &runs {
            self.ledger().finish(id, ExecStatus::Failed, &outcome)?;
        }
        Ok(runs.len())
    }

    /// One graded attempt that must leave the world as it found it.
    fn sealed(
        &mut self,
        anchor: ExecutionId,
        run_id: String,
        entries: &[FixtureEntry],
        oracle: &Oracle,
        code: &str,
        evidence: impl FnOnce(ExecutionId, Verdict) -> PracticeEvidence,
    ) -> Result<PracticeEvidence> {
        let effects_before = self.effects.get();
        let (execution, judgement) = self.run(anchor, run_id, entries, oracle, code)?;
        if self.effects.get() != effects_before {
            return Err(crate::Error::Invalid(format!(
                "{}: a practice run performed an effect; effect isolation is broken",
                theseus_ledger::Ref::Exec(execution)
            )));
        }
        Ok(evidence(execution, judgement.verdict))
    }

    /// A dream execution of `code` against the fixture, and the oracle's verdict on it.
    fn run(
        &mut self,
        anchor: ExecutionId,
        run_id: String,
        entries: &[FixtureEntry],
        oracle: &Oracle,
        code: &str,
    ) -> Result<(ExecutionId, Judgement)> {
        let anchor = self.ledger().execution(anchor)?;
        let id = self.engine.start(Launch {
            code: code.to_owned(),
            origin: Origin::Dream,
            role: anchor.role,
            model: None,
            run_id: Some(run_id),
        })?;
        for e in entries {
            self.engine
                .ledger
                .commit_settled(id, e.seq, &e.key, e.grade, &e.result)?;
        }
        self.engine.run(id)?;
        let execution = self.ledger().execution(id)?;
        Ok((id, oracle.judge(&execution)))
    }
}
