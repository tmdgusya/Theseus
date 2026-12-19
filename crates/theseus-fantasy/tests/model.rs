//! Model-based test against spec/Fantasy.tla.
//!
//! Random sequences of the spec's actions are performed through the real implementation:
//!
//! | Fantasy.tla | here |
//! |---|---|
//! | `WakingRun` | a script run for real by theseus-host, `origin = waking` |
//! | `Generate`  | `Practice::anchor` + `Practice::generate` on any execution, waking or not |
//! | `Admit` / `Reject` | `Practice::admit` (its checks decide which) |
//! | `Attempt`   | `Practice::attempt` on any fantasy, admitted or not |
//! | `Retire`    | `Store::retire` on any fantasy |
//! | `Replay`    | `Waking::check`, the only way into `knowledge` |
//! | `Propose`   | an improvement built from `Waking` motives and `PracticeEvidence` |
//! | `GateRun`   | an exam run by theseus-host (`origin = gate`), taken as `GateRun::check` |
//! | `Apply`     | an improvement with gate evidence marked applied |
//!
//! After every step the implementation's state (the ledger file, read back) is projected onto the
//! spec's variables and every invariant is checked, and `LineageAppendOnly` across the step.
//! Where the model says an action is not enabled (an anchor that is not waking, an attempt at a
//! fantasy that is not admitted), the implementation must refuse it and write nothing.
//!
//! Admission runs are dream executions bound to no fantasy: the spec folds them into `Admit`
//! (its `refOk` and `emptyFails`), so `AttemptOnlyAdmitted` ranges over executions bound to a
//! fantasy. `refOk` and `emptyFails` are not read from the record: the oracle re-judges the
//! admission runs from the ledger.
//!
//! Mutants write a forbidden state straight into SQLite, with the trigger that guards it dropped,
//! as a buggy implementation would; each must be caught by the matching property.

mod common;

use std::collections::BTreeMap;

use common::{Bank, World, careless, honest, sloppy};
use rusqlite::Connection;
use theseus_fantasy::{
    Candidate, CheckName, Error, FantasyRecord, GateRun, PracticeEvidence, Refusal, RetireReason,
    RunRole, Scenario, Status, Verdict, Waking,
};
use theseus_host::ledger::{ExecutionId, Origin};

/// splitmix64: reproducible from the seed alone.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn pick<T: Clone>(&mut self, xs: &[T]) -> Option<T> {
        (!xs.is_empty()).then(|| xs[self.below(xs.len())].clone())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Action {
    WakingRun,
    Generate,
    Admit,
    Attempt,
    Retire,
    Replay,
    Propose,
    GateRun,
    Apply,
}

const WEIGHTS: [(Action, usize); 9] = [
    (Action::WakingRun, 3),
    (Action::Generate, 4),
    (Action::Admit, 3),
    (Action::Attempt, 3),
    (Action::Retire, 1),
    (Action::Replay, 1),
    (Action::Propose, 1),
    (Action::GateRun, 1),
    (Action::Apply, 1),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mutant {
    /// A fantasy anchored to a dream execution.
    AnchorOnDream,
    /// A stillborn fantasy, whose oracle does not discriminate, admitted anyway.
    AdmitWithoutDiscrimination,
    /// A practice run bound to a fantasy that was never admitted.
    AttemptUnadmitted,
    /// A fantasy whose anchor is rewritten as it retires.
    RewriteAnchorOnRetire,
}

/// An improvement as the self-improvement crate holds one, built only from the guard types.
struct Imp {
    motivated_by: Vec<Waking>,
    practice: Vec<PracticeEvidence>,
    gate: Vec<GateRun>,
    applied: bool,
}

// ── the spec's variables, read back from the implementation ──────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
struct Exec {
    id: ExecutionId,
    origin: Origin,
    run_id: Option<String>,
    /// The fantasy a rehearsal binds it to (the spec's `fant`).
    fant: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct Fant {
    id: String,
    anchor: ExecutionId,
    status: Status,
    ref_ok: Option<bool>,
    empty_fails: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
struct ImpView {
    motivated_by: Vec<ExecutionId>,
    practice: Vec<ExecutionId>,
    gate: Vec<ExecutionId>,
    applied: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct State {
    execs: Vec<Exec>,
    fants: Vec<Fant>,
    imps: Vec<ImpView>,
    knowledge: Vec<ExecutionId>,
}

/// Every invariant of Fantasy.tla, on the projected state. `Err` names the one broken.
fn invariants(s: &State) -> Result<(), String> {
    let origin = |id: ExecutionId| s.execs.iter().find(|e| e.id == id).map(|e| e.origin);
    let fant = |id: &str| s.fants.iter().find(|f| f.id == id);
    let broken = |name: &str, what: String| Err(format!("{name}: {what}"));

    if let Some(k) = s.knowledge.iter().find(|k| origin(**k).is_none()) {
        return broken(
            "TypeOK",
            format!("knowledge holds {k}, which is no execution"),
        );
    }
    if let Some(f) = s
        .fants
        .iter()
        .find(|f| origin(f.anchor) != Some(Origin::Waking))
    {
        return broken(
            "AnchorIsReal",
            format!(
                "{} is anchored to {} ({:?})",
                f.id,
                f.anchor,
                origin(f.anchor)
            ),
        );
    }
    if let Some(k) = s
        .knowledge
        .iter()
        .find(|k| origin(**k) != Some(Origin::Waking))
    {
        return broken("DreamNeverConsolidated", format!("knowledge holds {k}"));
    }
    if let Some(f) = s.fants.iter().find(|f| {
        matches!(f.status, Status::Admitted | Status::Retired)
            && !(f.ref_ok == Some(true) && f.empty_fails == Some(true))
    }) {
        return broken(
            "AdmittedDiscriminates",
            format!(
                "{} is {} with refOk {:?}, emptyFails {:?}",
                f.id, f.status, f.ref_ok, f.empty_fails
            ),
        );
    }
    for e in &s.execs {
        if let Some(f) = &e.fant {
            let ok = e.origin == Origin::Dream
                && fant(f).is_some_and(|f| matches!(f.status, Status::Admitted | Status::Retired));
            if !ok {
                return broken("AttemptOnlyAdmitted", format!("{} practiced {f}", e.id));
            }
        }
    }
    for (i, imp) in s.imps.iter().enumerate() {
        if let Some(g) = imp.gate.iter().find(|g| origin(**g) != Some(Origin::Gate)) {
            return broken(
                "FantasyNeverGates",
                format!("improvement {i} has gate evidence {g}"),
            );
        }
        if imp.motivated_by.is_empty()
            || imp
                .motivated_by
                .iter()
                .any(|m| origin(*m) != Some(Origin::Waking))
        {
            return broken(
                "MotivatedByReality",
                format!("improvement {i} is motivated by {:?}", imp.motivated_by),
            );
        }
        if imp.applied && (imp.gate.is_empty() || imp.motivated_by.is_empty()) {
            return broken(
                "AppliedIsTraceable",
                format!("improvement {i} applied without grounds"),
            );
        }
        if let Some(p) = imp
            .practice
            .iter()
            .find(|p| s.execs.iter().all(|e| e.id != **p || e.fant.is_none()))
        {
            return broken(
                "PracticeIsRehearsal",
                format!("improvement {i} cites {p} as practice"),
            );
        }
    }
    // Not in the spec, which has no other dream runs: every dream execution is a practice run.
    if let Some(e) = s.execs.iter().find(|e| {
        e.origin == Origin::Dream
            && !e
                .run_id
                .as_deref()
                .is_some_and(|r| r.starts_with("dream/fantasy/"))
    }) {
        return broken(
            "DreamIsPractice",
            format!("{} is a dream run outside practice", e.id),
        );
    }
    Ok(())
}

/// The temporal property: no execution or fantasy disappears, and none is rewritten.
fn lineage(before: &State, after: &State) -> Result<(), String> {
    let execs = after.execs.len() >= before.execs.len()
        && before.execs.iter().zip(&after.execs).all(|(a, b)| a == b);
    let fants = after.fants.len() >= before.fants.len()
        && before
            .fants
            .iter()
            .zip(&after.fants)
            .all(|(a, b)| a.id == b.id && a.anchor == b.anchor);
    if execs && fants {
        Ok(())
    } else {
        Err("LineageAppendOnly: a record was removed or rewritten".to_owned())
    }
}

// ── the system under test ──────────────────────────────────────────────────────────────────

#[derive(Default, Debug)]
struct Coverage {
    taken: BTreeMap<String, usize>,
}

impl Coverage {
    fn note(&mut self, what: impl Into<String>) {
        *self.taken.entry(what.into()).or_default() += 1;
    }
}

struct Sys {
    w: World,
    raw: Connection,
    bank: Bank,
    runs: u32,
    imps: Vec<Imp>,
    knowledge: Vec<Waking>,
}

impl Sys {
    fn new() -> Sys {
        let w = World::new();
        let raw = Connection::open(&w.db).unwrap();
        Sys {
            w,
            raw,
            bank: Bank::default(),
            runs: 0,
            imps: Vec::new(),
            knowledge: Vec::new(),
        }
    }

    fn records(&self) -> Vec<FantasyRecord> {
        self.w.practice.store().fantasies().unwrap()
    }

    fn state(&self) -> State {
        let mut stmt = self
            .raw
            .prepare(
                "SELECT e.id, e.origin, e.run_id, r.fantasy_id FROM executions e
                 LEFT JOIN rehearsals r ON r.execution_id = e.id ORDER BY e.id",
            )
            .unwrap();
        let execs = stmt
            .query_map([], |r| {
                Ok(Exec {
                    id: ExecutionId(r.get(0)?),
                    origin: r.get::<_, String>(1)?.parse().unwrap(),
                    run_id: r.get(2)?,
                    fant: r.get(3)?,
                })
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let fants = self
            .records()
            .iter()
            .map(|record| {
                let judged = |role| {
                    let run = record
                        .check(CheckName::Discriminates)?
                        .runs
                        .iter()
                        .find(|r| r.role == role)?
                        .execution;
                    Some(self.w.practice.judge(record, run).unwrap().verdict)
                };
                Fant {
                    id: record.id().as_str().to_owned(),
                    anchor: record.birth.anchor.execution,
                    status: record.status,
                    ref_ok: judged(RunRole::Reference).map(|v| v == Verdict::Pass),
                    empty_fails: judged(RunRole::Empty)
                        .zip(judged(RunRole::Identity))
                        .map(|(e, i)| e == Verdict::Fail && i == Verdict::Fail),
                }
            })
            .collect();
        State {
            execs,
            fants,
            imps: self
                .imps
                .iter()
                .map(|i| ImpView {
                    motivated_by: i.motivated_by.iter().map(|w| w.id()).collect(),
                    practice: i.practice.iter().map(PracticeEvidence::execution).collect(),
                    gate: i.gate.iter().map(|g| g.id()).collect(),
                    applied: i.applied,
                })
                .collect(),
            knowledge: self.knowledge.iter().map(|w| w.id()).collect(),
        }
    }

    fn executions(&self) -> Vec<ExecutionId> {
        self.state().execs.iter().map(|e| e.id).collect()
    }

    fn origin(&self, id: ExecutionId) -> Origin {
        self.w.practice.ledger().execution(id).unwrap().origin
    }

    /// One action. `Err` when the implementation disagrees with the model about whether the
    /// action was enabled.
    fn step(&mut self, rng: &mut Rng, action: Action, cov: &mut Coverage) -> Result<(), String> {
        let work = self.w.work();
        match action {
            Action::WakingRun => {
                self.runs += 1;
                let n = self.runs;
                let code = match rng.below(3) {
                    0 => careless(&work, n),
                    1 => honest(&work, n),
                    _ => format!("return {n};"),
                };
                let id = self.w.run(&code, Origin::Waking);
                self.bank.0.insert(id, (honest(&work, n), sloppy(&work, n)));
                cov.note("WakingRun");
            }
            Action::Generate => {
                let Some(id) = rng.pick(&self.executions()) else {
                    return Ok(());
                };
                let origin = self.origin(id);
                let made = self.w.practice.anchor(id).and_then(|anchor| {
                    let dream = self.w.practice.dream("dream/model", None)?;
                    self.w
                        .practice
                        .generate(&dream, anchor, rng.below(8) as u32)
                });
                match (origin, made) {
                    (Origin::Waking, Ok(_)) => cov.note("Generate"),
                    (Origin::Waking, Err(Error::Refused(Refusal::NothingToPerturb(_)))) => {
                        cov.note("Generate refused: nothing to perturb")
                    }
                    (Origin::Dream, Err(Error::Refused(Refusal::FantasyOfFantasy { .. }))) => {
                        cov.note("Generate refused: fantasy of a fantasy")
                    }
                    (_, Err(Error::Refused(Refusal::NotWaking { .. })))
                        if origin != Origin::Waking =>
                    {
                        cov.note(format!("Generate refused: {origin} anchor"))
                    }
                    (origin, other) => {
                        return Err(format!("Generate on a {origin} execution {id}: {other:?}"));
                    }
                }
            }
            Action::Admit => {
                let records = self.records();
                let born: Vec<_> = records
                    .iter()
                    .filter(|r| r.status == Status::Born)
                    .cloned()
                    .collect();
                let Some(r) = rng.pick(&born).or_else(|| rng.pick(&records)) else {
                    return Ok(());
                };
                let after = self
                    .w
                    .practice
                    .admit(r.id(), &mut self.bank, 2)
                    .map_err(|e| format!("Admit {}: {e}", r.id()))?;
                match (r.status, after.status) {
                    (Status::Born, Status::Admitted) => cov.note("Admit"),
                    (Status::Born, Status::Rejected) => {
                        cov.note("Reject");
                        let failed: Vec<_> = after
                            .admit_checks
                            .iter()
                            .flatten()
                            .filter(|c| c.result == Verdict::Fail)
                            .map(|c| c.name.to_string())
                            .collect();
                        cov.note(format!("Reject: {} failed", failed.join(", ")));
                    }
                    (before, after) if before == after => cov.note("Admit again: unchanged"),
                    (before, after) => {
                        return Err(format!("Admit moved {} from {before} to {after}", r.id()));
                    }
                }
            }
            Action::Attempt => {
                // Mostly at admitted fantasies, sometimes at any: both paths matter.
                let records = self.records();
                let admitted: Vec<_> = records
                    .iter()
                    .filter(|r| r.status == Status::Admitted)
                    .cloned()
                    .collect();
                let pool = if rng.below(3) > 0 && !admitted.is_empty() {
                    &admitted
                } else {
                    &records
                };
                let Some(r) = rng.pick(pool) else {
                    return Ok(());
                };
                let (good, bad) = self.bank.0[&r.birth.anchor.execution].clone();
                let code = match rng.below(3) {
                    0 => good,
                    1 => bad,
                    _ => String::new(),
                };
                let before = self.executions().len();
                match (
                    r.status,
                    self.w.practice.attempt(r.id(), &Candidate::new(code)),
                ) {
                    (Status::Admitted, Ok(e)) => cov.note(format!("Attempt: {}", e.verdict())),
                    (status, Err(Error::Refused(Refusal::NotAdmitted { .. })))
                        if status != Status::Admitted && self.executions().len() == before =>
                    {
                        cov.note(format!("Attempt refused: {status}"))
                    }
                    (status, other) => {
                        return Err(format!("Attempt at a {status} fantasy: {other:?}"));
                    }
                }
            }
            Action::Retire => {
                let Some(r) = rng.pick(&self.records()) else {
                    return Ok(());
                };
                match (
                    r.status,
                    self.w
                        .practice
                        .store()
                        .retire(r.id(), RetireReason::Saturated, None),
                ) {
                    (Status::Admitted, Ok(())) => cov.note("Retire"),
                    (status, Err(Error::Refused(Refusal::NotAdmitted { .. })))
                        if status != Status::Admitted =>
                    {
                        cov.note(format!("Retire refused: {status}"))
                    }
                    (status, other) => return Err(format!("Retire a {status} fantasy: {other:?}")),
                }
            }
            Action::Replay => {
                let Some(id) = rng.pick(&self.executions()) else {
                    return Ok(());
                };
                match (self.origin(id), Waking::check(self.w.practice.ledger(), id)) {
                    (Origin::Waking, Ok(w)) => {
                        if !self.knowledge.contains(&w) {
                            self.knowledge.push(w);
                        }
                        cov.note("Replay");
                    }
                    (o, Err(Error::Refused(Refusal::NotWaking { .. }))) if o != Origin::Waking => {
                        cov.note(format!("Replay refused: {o}"))
                    }
                    (o, other) => return Err(format!("Replay of a {o} execution: {other:?}")),
                }
            }
            Action::Propose => {
                let execs = self.executions();
                let motive: Vec<Waking> = (0..1 + rng.below(3))
                    .filter_map(|_| rng.pick(&execs))
                    .filter_map(|id| Waking::check(self.w.practice.ledger(), id).ok())
                    .collect();
                if motive.is_empty() {
                    return Ok(());
                }
                let evidence: Vec<PracticeEvidence> = self
                    .records()
                    .iter()
                    .flat_map(|r| self.w.practice.store().evidence(r.id()).unwrap())
                    .filter(|_| rng.below(2) == 0)
                    .collect();
                self.imps.push(Imp {
                    motivated_by: motive,
                    practice: evidence,
                    gate: Vec::new(),
                    applied: false,
                });
                cov.note("Propose");
            }
            Action::GateRun => {
                let open: Vec<usize> = (0..self.imps.len())
                    .filter(|&i| !self.imps[i].applied)
                    .collect();
                let Some(i) = rng.pick(&open) else {
                    return Ok(());
                };
                // Practice is not gate evidence: every practice run is refused as one.
                let dream: Vec<ExecutionId> = self
                    .state()
                    .execs
                    .iter()
                    .filter(|e| e.origin == Origin::Dream)
                    .map(|e| e.id)
                    .collect();
                if let Some(p) = rng.pick(&dream) {
                    match GateRun::check(self.w.practice.ledger(), p) {
                        Err(Error::Refused(Refusal::NotGate { .. })) => {
                            cov.note("GateRun refused: practice")
                        }
                        other => {
                            return Err(format!(
                                "practice run {p} taken as gate evidence: {other:?}"
                            ));
                        }
                    }
                }
                let id = self.w.run("return 0;", Origin::Gate);
                let gate =
                    GateRun::check(self.w.practice.ledger(), id).map_err(|e| e.to_string())?;
                self.imps[i].gate.push(gate);
                cov.note("GateRun");
            }
            Action::Apply => {
                let ready: Vec<usize> = (0..self.imps.len())
                    .filter(|&i| !self.imps[i].applied && !self.imps[i].gate.is_empty())
                    .collect();
                let Some(i) = rng.pick(&ready) else {
                    return Ok(());
                };
                self.imps[i].applied = true;
                cov.note("Apply");
            }
        }
        Ok(())
    }

    /// Writes the mutant's forbidden state if the ledger holds what it needs. Returns whether it did.
    fn mutate(&mut self, m: Mutant) -> bool {
        let records = self.records();
        let execs = self.state().execs;
        let raw = |sql: &str| self.raw.execute_batch(sql).unwrap();
        match m {
            Mutant::AnchorOnDream => {
                let (Some(f), Some(d)) = (
                    records.first(),
                    execs.iter().find(|e| e.origin == Origin::Dream),
                ) else {
                    return false;
                };
                raw(&format!(
                    "DROP TRIGGER fantasies_anchor_is_real;
                     INSERT INTO fantasies (id, dream_id, kind, mech_level, anchor_execution, anchor_seq,
                       ledger_seq_hi, generator_hash, seed, fixture_ref, oracle_kind, oracle_hash, status)
                     SELECT '{}', dream_id, kind, mech_level, {d}, 1, max(ledger_seq_hi, {d}),
                            generator_hash, seed, fixture_ref, oracle_kind, oracle_hash, 'born'
                     FROM fantasies WHERE id = '{}';",
                    "d".repeat(64),
                    f.id().as_str(),
                    d = d.id.0
                ));
            }
            Mutant::AdmitWithoutDiscrimination => {
                let Some(f) = records.iter().find(|r| {
                    r.status == Status::Rejected
                        && r.check(CheckName::Discriminates)
                            .is_some_and(|c| c.result == Verdict::Fail)
                }) else {
                    return false;
                };
                raw(&format!(
                    "DROP TRIGGER fantasies_lifetime; DROP TRIGGER fantasies_admitted_discriminates;
                     UPDATE fantasies SET status = 'admitted' WHERE id = '{}';",
                    f.id().as_str()
                ));
            }
            Mutant::AttemptUnadmitted => {
                let Some(f) = records
                    .iter()
                    .find(|r| r.status != Status::Admitted && r.status != Status::Retired)
                else {
                    return false;
                };
                let id = self
                    .w
                    .awake
                    .start(theseus_host::Launch {
                        code: String::new(),
                        origin: Origin::Dream,
                        role: "Shipwright".into(),
                        model: None,
                        run_id: Some(format!("dream/{}", f.id())),
                    })
                    .unwrap();
                self.w.awake.run(id).unwrap();
                self.raw
                    .execute_batch(&format!(
                        "DROP TRIGGER rehearsals_attempt_only_admitted;
                         INSERT INTO rehearsals VALUES ('{}', 'mutant', {}, 'pass', '{}');",
                        f.id().as_str(),
                        id.0,
                        f.birth.oracle_hash
                    ))
                    .unwrap();
            }
            Mutant::RewriteAnchorOnRetire => {
                let Some(f) = records.iter().find(|r| r.status == Status::Admitted) else {
                    return false;
                };
                let Some(other) = execs
                    .iter()
                    .find(|e| e.origin == Origin::Waking && e.id != f.birth.anchor.execution)
                else {
                    return false;
                };
                raw(&format!(
                    "DROP TRIGGER fantasies_frozen;
                     UPDATE fantasies SET status = 'retired', retired_reason = 'stale',
                       anchor_execution = {} WHERE id = '{}';",
                    other.id.0,
                    f.id().as_str()
                ));
            }
        }
        true
    }
}

fn pick_action(rng: &mut Rng) -> Action {
    let total: usize = WEIGHTS.iter().map(|(_, w)| w).sum();
    let mut n = rng.below(total);
    for (a, w) in WEIGHTS {
        if n < w {
            return a;
        }
        n -= w;
    }
    unreachable!("n < total")
}

/// One random sequence. `Err((step, why))` at the first broken property. With a mutant, it is
/// injected at the first step from `at` on where the ledger holds what it needs.
fn run(
    seed: u64,
    steps: usize,
    mutant: Option<(Mutant, usize)>,
    cov: &mut Coverage,
) -> Result<(), (usize, String)> {
    let mut rng = Rng(seed);
    let mut sys = Sys::new();
    let mut fired = false;
    let mut before = sys.state();
    invariants(&before).map_err(|e| (0, e))?;
    for step in 1..=steps {
        let action = pick_action(&mut rng);
        let files = sys.w.files();
        sys.step(&mut rng, action, cov)
            .map_err(|e| (step, format!("guard: {e}")))?;
        if matches!(action, Action::Admit | Action::Attempt | Action::Generate)
            && sys.w.files() != files
        {
            return Err((
                step,
                format!("EffectIsolation: {action:?} changed the files"),
            ));
        }
        if let Some((m, at)) = mutant
            && !fired
            && step >= at
        {
            fired = sys.mutate(m);
        }
        let after = sys.state();
        invariants(&after).map_err(|e| (step, e))?;
        lineage(&before, &after).map_err(|e| (step, e))?;
        before = after;
    }
    if mutant.is_some() && !fired {
        return Err((steps, "the mutant never found what it needs".to_owned()));
    }
    Ok(())
}

fn env(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
fn every_invariant_of_fantasy_tla_holds_on_random_sequences() {
    let sequences = env("FANTASY_MODEL_SEQUENCES", 24);
    let steps = env("FANTASY_MODEL_STEPS", 50);
    let mut cov = Coverage::default();
    for seed in 0..sequences as u64 {
        if let Err((step, why)) = run(seed, steps, None, &mut cov) {
            panic!("seed {seed}, step {step}: {why}");
        }
    }
    eprintln!("{sequences} sequences × {steps} steps, all invariants held after every step:");
    for (what, n) in &cov.taken {
        eprintln!("  {n:>5}  {what}");
    }
    // The sequences reached the states that matter: otherwise the invariants held vacuously.
    for needed in [
        "Admit",
        "Reject",
        "Attempt: pass",
        "Attempt: fail",
        "Attempt refused: born",
        "Attempt refused: rejected",
        "Retire",
        "Generate refused: fantasy of a fantasy",
        "Generate refused: gate anchor",
        "Generate refused: nothing to perturb",
        "Replay refused: dream",
        "GateRun refused: practice",
        "Apply",
    ] {
        assert!(cov.taken.contains_key(needed), "never reached: {needed}");
    }
}

/// Runs sequences until the mutant finds what it needs, then expects `expected` to catch it.
fn caught(m: Mutant, expected: &str) {
    let mut cov = Coverage::default();
    for seed in 0..20 {
        match run(seed, 60, Some((m, 10)), &mut cov) {
            Err((_, why)) if why.starts_with("the mutant never") => continue,
            Err((step, why)) => {
                eprintln!("{m:?} (seed {seed}): caught at step {step}: {why}");
                assert!(
                    why.starts_with(expected),
                    "{m:?}: expected {expected}, got {why}"
                );
                return;
            }
            Ok(()) => panic!("{m:?} (seed {seed}) was not caught"),
        }
    }
    panic!("{m:?} never found what it needs in 20 sequences");
}

#[test]
fn mutant_anchor_on_a_dream_execution_is_caught_by_anchor_is_real() {
    caught(Mutant::AnchorOnDream, "AnchorIsReal");
}

#[test]
fn mutant_admit_without_discrimination_is_caught_by_admitted_discriminates() {
    caught(Mutant::AdmitWithoutDiscrimination, "AdmittedDiscriminates");
}

#[test]
fn mutant_attempt_unadmitted_is_caught_by_attempt_only_admitted() {
    caught(Mutant::AttemptUnadmitted, "AttemptOnlyAdmitted");
}

#[test]
fn mutant_rewrite_anchor_on_retire_is_caught_by_lineage_append_only() {
    caught(Mutant::RewriteAnchorOnRetire, "LineageAppendOnly");
}

/// The counterexample TLC found for a spec whose `Generate` drew its anchor from every execution,
/// replayed as a scenario against the implementation: it refuses the step that broke the spec.
#[test]
fn tlc_counterexample_replays_as_a_refused_scenario() {
    let scenario = Scenario::parse(include_str!("fixtures/anchor_is_real.tlc")).unwrap();
    let mut sys = Sys::new();
    let work = sys.w.work();
    let mut execs: Vec<ExecutionId> = Vec::new();
    for (i, action) in scenario.actions().into_iter().enumerate() {
        let state = &scenario.steps[i + 1].state;
        match action {
            "WakingRun" => execs.push(sys.w.run(&careless(&work, i as u32), Origin::Waking)),
            "Propose" => sys.imps.push(Imp {
                motivated_by: vec![Waking::check(sys.w.practice.ledger(), execs[0]).unwrap()],
                practice: Vec::new(),
                gate: Vec::new(),
                applied: false,
            }),
            "GateRun" => {
                let id = sys.w.run("return 0;", Origin::Gate);
                execs.push(id);
                let gate = GateRun::check(sys.w.practice.ledger(), id).unwrap();
                sys.imps[0].gate.push(gate);
            }
            "Generate" => {
                // The spec's anchor index, 1-based, from the state TLC printed.
                let fants = &state["fants"];
                let index: usize = fants
                    .split("anchor |-> ")
                    .nth(1)
                    .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
                    .and_then(|n| n.parse().ok())
                    .unwrap();
                let anchor = execs[index - 1];
                eprintln!(
                    "{:?} step: Generate anchored to {anchor} ({})",
                    scenario.violation,
                    sys.origin(anchor)
                );
                assert!(matches!(
                    sys.w.practice.anchor(anchor),
                    Err(Error::Refused(Refusal::NotWaking {
                        origin: Origin::Gate,
                        ..
                    }))
                ));
            }
            other => panic!("the scenario takes an action this test does not map: {other}"),
        }
        invariants(&sys.state()).unwrap();
    }
    assert!(sys.records().is_empty());
}
