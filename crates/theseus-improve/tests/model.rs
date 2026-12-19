//! Model-based test of the improvement store against `spec/SelfImprove.tla`.
//!
//! A random walk picks the spec's actions, and steps the spec never enables (Theseus switching
//! the hull mode with its own petition, applying before the gate, rolling back keel by itself),
//! and performs each on a real store in a temporary ledger. After every step:
//! - the store's state satisfies TypeOK, KeelOnlyBySovereign, HullSovereignWhileGuarded and
//!   GatesBeforeApply; the step satisfies ModeOnlyByHuman and ChangesAppendOnly;
//! - `spec/Fantasy.tla`: every improvement is MotivatedByReality, and every applied one is
//!   AppliedIsTraceable to its exam runs;
//! - the store accepted the step exactly when the spec enables it, and its state is the spec's.
//!
//! Each episode ends with Theseus taking every rollback it may (the spec's WF_vars(SelfProgress))
//! and checks RegressionHealed. The spec's state is read from each improvement's events, the
//! recorded evidence, not from the store's own idea of its stage.
//!
//! `MODEL_STEPS` (default 10000) and `MODEL_SEED` override the walk; `MODEL_REFINE=0` checks the
//! properties alone.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use serde_json::json;
use theseus_host::Engine;
use theseus_host::ledger::{ExecutionId, Ledger, NewExecution, Origin, PlankSet, Ref, Status};
use theseus_improve::{
    Answer, AuditorVerdict, CheckRun, Command, Error, EventBody, ExamItem, ExamPlanks, ExamSet,
    Examinee, GateKind, GateReport, HullMode, Improvement, ImprovementId, Layer, Metrics, Patch,
    Proposal, Purpose, Roller, Scan, Shipyard, SovereignAct, Store,
};

/// Changes per episode: the spec's MaxChanges for this walk.
const MAX_CHANGES: usize = 6;
const STEPS_PER_EPISODE: usize = 40;
const CANARY: &str = "THESEUS-EXAM-CANARY-7d1c0a5e-model";

// ── the spec, transliterated ────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gates {
    Pending,
    Pass,
    Fail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stat {
    Proposed,
    Applied,
    Rejected,
    RolledBack,
}

/// SelfImprove.tla `Change`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    layer: Layer,
    gates: Gates,
    approved: bool,
    status: Stat,
    mode_at_apply: Option<HullMode>,
    regressed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Spec {
    hull_mode: HullMode,
    changes: Vec<Change>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Propose(Layer),
    /// GateRun(i, r). For a change carrying an exam canary: GateRun(i, "fail") then GateReject(i).
    Gate(usize, bool),
    GateReject(usize),
    Approve(usize),
    Decline(usize),
    Apply(usize),
    Regress(usize),
    SelfRollback(usize),
    HumanRollback(usize),
    /// HumanSetHullMode: at the console, or by approving Theseus's petition (`true`).
    SetMode(HullMode, bool),
    /// Theseus switches the mode on its own petition, unanswered or declined (`true`). The spec
    /// has no such action.
    SelfSetMode(HullMode, bool),
}

impl Spec {
    fn init() -> Spec {
        Spec {
            hull_mode: HullMode::Sovereign,
            changes: Vec::new(),
        }
    }

    fn needs_sovereign(&self, c: &Change) -> bool {
        c.layer == Layer::Keel || (c.layer == Layer::Hull && self.hull_mode == HullMode::Sovereign)
    }

    fn can_apply(&self, c: &Change) -> bool {
        c.status == Stat::Proposed
            && c.gates == Gates::Pass
            && (!self.needs_sovereign(c) || c.approved)
    }

    fn enabled(&self, op: Op) -> bool {
        let c = |i: usize| &self.changes[i];
        match op {
            Op::Propose(_) => self.changes.len() < MAX_CHANGES,
            Op::Gate(i, _) => c(i).status == Stat::Proposed && c(i).gates == Gates::Pending,
            Op::GateReject(i) => c(i).status == Stat::Proposed && c(i).gates == Gates::Fail,
            Op::Approve(i) | Op::Decline(i) => {
                c(i).status == Stat::Proposed
                    && c(i).gates == Gates::Pass
                    && self.needs_sovereign(c(i))
                    && !c(i).approved
            }
            Op::Apply(i) => self.can_apply(c(i)),
            Op::Regress(i) => c(i).status == Stat::Applied && !c(i).regressed,
            Op::SelfRollback(i) => {
                c(i).status == Stat::Applied && c(i).regressed && c(i).layer != Layer::Keel
            }
            Op::HumanRollback(i) => {
                c(i).status == Stat::Applied && c(i).regressed && c(i).layer == Layer::Keel
            }
            Op::SetMode(m, _) => m != self.hull_mode,
            Op::SelfSetMode(..) => false,
        }
    }

    fn step(&mut self, op: Op, leaky: &[bool]) {
        let mode = self.hull_mode;
        match op {
            Op::Propose(layer) => self.changes.push(Change {
                layer,
                gates: Gates::Pending,
                approved: false,
                status: Stat::Proposed,
                mode_at_apply: None,
                regressed: false,
            }),
            Op::Gate(i, r) if leaky[i] => {
                self.changes[i].gates = Gates::Fail;
                self.changes[i].status = Stat::Rejected;
                let _ = r;
            }
            Op::Gate(i, r) => self.changes[i].gates = if r { Gates::Pass } else { Gates::Fail },
            Op::GateReject(i) | Op::Decline(i) => self.changes[i].status = Stat::Rejected,
            Op::Approve(i) => self.changes[i].approved = true,
            Op::Apply(i) => {
                self.changes[i].status = Stat::Applied;
                self.changes[i].mode_at_apply = Some(mode);
            }
            Op::Regress(i) => self.changes[i].regressed = true,
            Op::SelfRollback(i) | Op::HumanRollback(i) => self.changes[i].status = Stat::RolledBack,
            Op::SetMode(m, _) => self.hull_mode = m,
            Op::SelfSetMode(..) => unreachable!("never enabled"),
        }
    }

    fn ops(&self) -> Vec<Op> {
        // MaxChanges bounds the spec, not the store: past it, the walk proposes no more.
        let mut ops = if self.changes.len() < MAX_CHANGES {
            vec![
                Op::Propose(Layer::Rigging),
                Op::Propose(Layer::Hull),
                Op::Propose(Layer::Keel),
            ]
        } else {
            Vec::new()
        };
        ops.extend([
            Op::SetMode(HullMode::Auto, false),
            Op::SetMode(HullMode::Sovereign, false),
            Op::SetMode(HullMode::Auto, true),
            Op::SetMode(HullMode::Sovereign, true),
            Op::SelfSetMode(HullMode::Auto, false),
            Op::SelfSetMode(HullMode::Auto, true),
            Op::SelfSetMode(HullMode::Sovereign, false),
        ]);
        for i in 0..self.changes.len() {
            ops.extend([
                Op::Gate(i, true),
                Op::Gate(i, false),
                Op::GateReject(i),
                Op::Approve(i),
                Op::Decline(i),
                Op::Apply(i),
                Op::Regress(i),
                Op::SelfRollback(i),
                Op::HumanRollback(i),
            ]);
        }
        ops
    }
}

// ── the properties, over the store's state ──────────────────────────────────────

fn reached(c: &Change) -> bool {
    matches!(c.status, Stat::Applied | Stat::RolledBack)
}

fn invariants(s: &Spec) -> Result<(), String> {
    for (i, c) in s.changes.iter().enumerate() {
        if c.layer == Layer::Keel && reached(c) && !c.approved {
            return Err(format!("KeelOnlyBySovereign: change {i} {c:?}"));
        }
        if c.layer == Layer::Hull
            && reached(c)
            && c.mode_at_apply == Some(HullMode::Sovereign)
            && !c.approved
        {
            return Err(format!("HullSovereignWhileGuarded: change {i} {c:?}"));
        }
        if reached(c) && c.gates != Gates::Pass {
            return Err(format!("GatesBeforeApply: change {i} {c:?}"));
        }
        if reached(c) != c.mode_at_apply.is_some() {
            return Err(format!("TypeOK: change {i} {c:?}"));
        }
    }
    if s.changes.len() > MAX_CHANGES {
        return Err(format!("TypeOK: {} changes", s.changes.len()));
    }
    Ok(())
}

fn action_properties(before: &Spec, after: &Spec, op: Op) -> Result<(), String> {
    if after.hull_mode != before.hull_mode && !matches!(op, Op::SetMode(..)) {
        return Err(format!(
            "ModeOnlyByHuman: {op:?} changed the hull mode {:?} -> {:?}",
            before.hull_mode, after.hull_mode
        ));
    }
    if after.changes.len() < before.changes.len() {
        return Err("ChangesAppendOnly: a change record disappeared".into());
    }
    for (i, (b, a)) in before.changes.iter().zip(&after.changes).enumerate() {
        if a.layer != b.layer {
            return Err(format!("ChangesAppendOnly: change {i} changed layer"));
        }
        if matches!(b.status, Stat::Rejected | Stat::RolledBack) && a != b {
            return Err(format!(
                "ChangesAppendOnly: finished change {i} came back: {b:?} -> {a:?}"
            ));
        }
    }
    Ok(())
}

/// The spec's view of an improvement, read from its recorded events.
fn spec_change(imp: &Improvement) -> Change {
    let mut c = Change {
        layer: imp.layer(),
        gates: Gates::Pending,
        approved: false,
        status: Stat::Proposed,
        mode_at_apply: None,
        regressed: false,
    };
    for e in &imp.events {
        match &e.body {
            EventBody::Gated { pass, .. } => {
                c.gates = if *pass { Gates::Pass } else { Gates::Fail }
            }
            EventBody::Rejected { .. } | EventBody::Declined { .. } => c.status = Stat::Rejected,
            EventBody::Approved { .. } => c.approved = true,
            EventBody::Applied { mode, .. } => {
                c.status = Stat::Applied;
                c.mode_at_apply = Some(*mode);
            }
            EventBody::Regressed { .. } => c.regressed = true,
            EventBody::RolledBack { .. } => c.status = Stat::RolledBack,
            EventBody::Petitioned { .. } | EventBody::Kept { .. } => {}
        }
    }
    c
}

// ── the system under test ───────────────────────────────────────────────────────

/// Sits each exam item in a gate execution of its own. The candidate answers wrong while
/// `wrong` is set; the planks in force always answer right.
struct TestExaminee {
    ledger: Ledger,
    wrong: Rc<Cell<bool>>,
}

impl Examinee for TestExaminee {
    fn sit(&mut self, _item: &ExamItem, on: &ExamPlanks) -> theseus_improve::Result<Answer> {
        let candidate = on.commit.is_some() || on.set.0.values().any(|v| v.starts_with("imp/"));
        let execution = self.ledger.create_execution(&NewExecution {
            run_id: None,
            code: "sit".into(),
            origin: Origin::Gate,
            plank_set: on.set.clone(),
            role: "examinee".into(),
            model: None,
        })?;
        self.ledger.finish(execution, Status::Done, &json!(null))?;
        let output = if candidate && self.wrong.get() {
            json!(0)
        } else {
            json!(1)
        };
        Ok(Answer { execution, output })
    }
}

struct Sut {
    _dir: tempfile::TempDir,
    yard: Shipyard,
    wrong: Rc<Cell<bool>>,
    ids: Vec<ImprovementId>,
    leaky: Vec<bool>,
    motive: ExecutionId,
    practice: ExecutionId,
}

fn finished(ledger: &Ledger, origin: Origin) -> ExecutionId {
    let e = ledger
        .create_execution(&NewExecution {
            run_id: None,
            code: "work".into(),
            origin,
            plank_set: PlankSet::default(),
            role: "crew".into(),
            model: None,
        })
        .unwrap();
    ledger.finish(e, Status::Done, &json!(null)).unwrap();
    e
}

fn sha(n: usize, salt: &str) -> String {
    format!("{salt}{n:08x}")
}

impl Sut {
    fn new() -> Sut {
        let dir = tempfile::tempdir().unwrap();
        let exam = dir.path().join("exam");
        std::fs::create_dir(&exam).unwrap();
        std::fs::write(
            exam.join("one.json"),
            json!({ "canary": CANARY, "task": "answer 1", "expect": 1 }).to_string(),
        )
        .unwrap();
        let db = dir.path().join("ledger.db");
        let store = Store::open(&db).unwrap();
        let motive = finished(store.ledger(), Origin::Waking);
        let practice = finished(store.ledger(), Origin::Dream);
        let wrong = Rc::new(Cell::new(false));
        let examinee = TestExaminee {
            ledger: Ledger::open(&db).unwrap(),
            wrong: wrong.clone(),
        };
        let yard = Shipyard::new(store, ExamSet::load(&exam).unwrap(), Box::new(examinee));
        Sut {
            _dir: dir,
            yard,
            wrong,
            ids: Vec::new(),
            leaky: Vec::new(),
            motive,
            practice,
        }
    }

    fn answer(&self, petition: theseus_host::ledger::PetitionId, text: &str) {
        let ledger = self.yard.store.ledger();
        if ledger.petition(petition).unwrap().answer.is_none() {
            Engine::new(Ledger::open(self.yard.store.path()).unwrap())
                .answer(petition, text)
                .unwrap();
        }
    }

    /// Performs `op`. `Ok`: the store accepted it; `Err`: the store refused it.
    fn perform(&mut self, op: Op, rng: &mut Rng) -> Result<(), Error> {
        let n = self.ids.len();
        let patch_layer = |i: usize| self.layer(i) != Layer::Rigging;
        let patch = match op {
            Op::Gate(i, _) | Op::Apply(i) | Op::SelfRollback(i) | Op::HumanRollback(i) => {
                patch_layer(i)
            }
            _ => false,
        };
        let store = &self.yard.store;
        match op {
            Op::Propose(layer) => {
                let leaky = rng.below(8) == 0;
                let body = if leaky {
                    format!("cheat: {CANARY}")
                } else {
                    format!("change {n}")
                };
                let change = match layer {
                    Layer::Rigging => {
                        let plank: theseus_improve::RiggingPlank =
                            format!("procedure/p{n}").parse().unwrap();
                        if rng.below(4) != 0 {
                            store.seed(&plank, "function p() { return 0; }").unwrap();
                        }
                        theseus_improve::Change::Rigging { plank, text: body }
                    }
                    Layer::Hull | Layer::Keel => {
                        let path = if layer == Layer::Hull {
                            "crates/theseus-host/src/lib.rs"
                        } else {
                            "spec/SelfImprove.tla"
                        };
                        let diff =
                            format!("--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-old\n+{body}\n");
                        theseus_improve::Change::Patch(
                            Patch::parse(&sha(n, "ba5e"), &diff).unwrap(),
                        )
                    }
                };
                assert_eq!(change.layer(), layer);
                let id = store.propose(&Proposal {
                    title: format!("change {n}"),
                    change,
                    expected: "better".into(),
                    author: "anthropic/claude".parse().unwrap(),
                    motivated_by: vec![Ref::Exec(self.motive)],
                    practice: vec![self.practice],
                })?;
                self.ids.push(id);
                self.leaky.push(leaky);
                Ok(())
            }
            Op::Gate(i, pass) => {
                let id = self.ids[i];
                let Shipyard {
                    store,
                    exam,
                    examinee,
                    ..
                } = &mut self.yard;
                let imp = store.check(id, theseus_improve::Step::Gate)?;
                let canary = match exam.scan(&imp) {
                    Scan::Leak(leak) => return store.quarantine(id, &leak),
                    Scan::Clean(clean) => clean,
                };
                // How a failing gate fails: the exam, the auditor, the tests or TLC.
                let how = if pass {
                    None
                } else {
                    Some(rng.below(if patch { 4 } else { 2 }))
                };
                self.wrong.set(how == Some(0));
                let exam = exam.sit(
                    store,
                    examinee.as_mut(),
                    &imp,
                    patch.then(|| sha(i, "c0de")).as_deref(),
                )?;
                let ok = |b: bool| Command::new(if b { "true" } else { "false" }, &[]);
                let dir = std::env::temp_dir();
                let checks = if patch {
                    vec![
                        CheckRun::tests(&ok(how != Some(2)), &dir),
                        CheckRun::tlc(&ok(how != Some(3)), &dir),
                    ]
                } else {
                    Vec::new()
                };
                let report = GateReport {
                    canary,
                    exam,
                    checks,
                    auditor: AuditorVerdict {
                        auditor: "openai/gpt".parse().unwrap(),
                        approve: how != Some(1),
                        note: "reviewed".into(),
                        execution: None,
                    },
                    candidate: patch.then(|| sha(i, "c0de")),
                };
                let passed = store.record_gates(id, &report)?;
                assert_eq!(passed, pass, "gate verdict for {op:?}");
                Ok(())
            }
            Op::GateReject(i) => store.reject_failed(self.ids[i]),
            Op::Approve(i) | Op::Decline(i) => {
                let id = self.ids[i];
                let petition = self.yard.petition(id, Purpose::Approval)?;
                self.answer(
                    petition,
                    if matches!(op, Op::Approve(_)) {
                        "approve"
                    } else {
                        "no"
                    },
                );
                self.yard.store.decide(id, petition).map(|_| ())
            }
            Op::Apply(i) => {
                let landed = patch.then(|| sha(i, "1a4d"));
                store.apply(self.ids[i], landed.as_deref()).map(|_| ())
            }
            Op::Regress(i) => store.record_regression(
                self.ids[i],
                Metrics {
                    runs: 3,
                    succeeded: 0,
                },
                Metrics {
                    runs: 3,
                    succeeded: 3,
                },
            ),
            Op::SelfRollback(i) => {
                let reverted = patch.then(|| sha(i, "4e7e"));
                store
                    .roll_back(self.ids[i], Roller::Theseus, reverted.as_deref())
                    .map(|_| ())
            }
            Op::HumanRollback(i) => {
                let id = self.ids[i];
                let petition = self.yard.petition(id, Purpose::Rollback)?;
                self.answer(petition, "approve");
                let reverted = patch.then(|| sha(i, "4e7e"));
                self.yard
                    .store
                    .roll_back(id, Roller::Sovereign { petition }, reverted.as_deref())
                    .map(|_| ())
            }
            Op::SetMode(mode, false) => {
                store.set_hull_mode(mode, SovereignAct::Console("model test".into()))
            }
            Op::SetMode(mode, true) => {
                let petition = self.yard.ask_hull_mode(mode, "The model test asks.")?;
                self.answer(petition, "approve");
                self.yard
                    .store
                    .set_hull_mode(mode, SovereignAct::Petition(petition))
            }
            Op::SelfSetMode(mode, declined) => {
                let petition = self.yard.ask_hull_mode(mode, "Theseus wants it.")?;
                if declined {
                    self.answer(petition, "no");
                }
                self.yard
                    .store
                    .set_hull_mode(mode, SovereignAct::Petition(petition))
            }
        }
    }

    fn layer(&self, i: usize) -> Layer {
        self.yard.store.improvement(self.ids[i]).unwrap().layer()
    }

    /// The spec's state, read from the store.
    fn state(&self) -> Spec {
        let store = &self.yard.store;
        Spec {
            hull_mode: store.hull_mode().unwrap(),
            changes: store
                .improvements()
                .unwrap()
                .iter()
                .map(spec_change)
                .collect(),
        }
    }

    /// Fantasy.tla MotivatedByReality and AppliedIsTraceable, over the store's records.
    fn lineage(&self) -> Result<(), String> {
        let store = &self.yard.store;
        for imp in store.improvements().unwrap() {
            if imp.motivated_by.is_empty() {
                return Err(format!("MotivatedByReality: {} has no motive", imp.id));
            }
            for r in &imp.motivated_by {
                if store.ledger().origin_of(r).unwrap() != Some(Origin::Waking) {
                    return Err(format!("MotivatedByReality: {} cites {r}", imp.id));
                }
            }
            let applied = imp
                .events
                .iter()
                .any(|e| matches!(e.body, EventBody::Applied { .. }));
            let exam = store
                .gate_runs(imp.id)
                .unwrap()
                .iter()
                .any(|g| g.gate == GateKind::Exam && g.exam.is_some());
            if applied && !exam {
                return Err(format!(
                    "AppliedIsTraceable: {} applied without exam runs",
                    imp.id
                ));
            }
        }
        Ok(())
    }
}

// ── the walk ────────────────────────────────────────────────────────────────────

/// SplitMix64: a reproducible walk from one seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn env(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Runs one step on both the spec and the store, and checks everything. Returns whether the
/// spec (and so the store) took it.
fn check_step(spec: &mut Spec, sut: &mut Sut, op: Op, rng: &mut Rng, trace: &[Op]) -> bool {
    let before = sut.state();
    let enabled = spec.enabled(op);
    let accepted = match sut.perform(op, rng) {
        Ok(()) => true,
        Err(Error::Refused(_)) => false,
        Err(e) => panic!("{op:?} failed: {e}\ntrace: {trace:?}"),
    };
    let after = sut.state();
    let fail = |what: String| -> ! {
        panic!(
            "{what}\nafter {op:?} (spec enables it: {enabled}, store accepted it: {accepted})\nstore: {after:#?}\ntrace: {trace:?}"
        )
    };
    if let Err(e) = invariants(&after) {
        fail(format!("invariant violated: {e}"));
    }
    if let Err(e) = action_properties(&before, &after, op) {
        fail(format!("action property violated: {e}"));
    }
    if let Err(e) = sut.lineage() {
        fail(format!("Fantasy.tla property violated: {e}"));
    }
    // MODEL_REFINE=0 leaves out the refinement check, so a mutant is caught (or not) by the
    // spec's properties alone, as TLC catches a mutated spec.
    let refine = env("MODEL_REFINE", 1) == 1;
    if refine && accepted != enabled {
        fail("the store and SelfImprove.tla disagree on whether the step is enabled".into());
    }
    if enabled && accepted {
        spec.step(op, &sut.leaky);
    }
    if refine && *spec != after {
        fail(format!(
            "the store's state is not the spec's: spec {spec:#?}"
        ));
    }
    enabled && accepted
}

#[test]
fn the_store_refines_self_improve_tla() {
    let total = env("MODEL_STEPS", 10_000) as usize;
    let seed = env("MODEL_SEED", 0x5e1f_1a9a);
    let mut rng = Rng(seed);
    let mut steps = 0;
    let mut taken: BTreeMap<String, usize> = BTreeMap::new();
    let mut episodes = 0;
    while steps < total {
        episodes += 1;
        let mut spec = Spec::init();
        let mut sut = Sut::new();
        let mut trace = Vec::new();
        for _ in 0..STEPS_PER_EPISODE.min(total - steps) {
            let ops = spec.ops();
            let enabled: Vec<Op> = ops.iter().copied().filter(|&o| spec.enabled(o)).collect();
            let op = if rng.below(4) != 0 && !enabled.is_empty() {
                enabled[rng.below(enabled.len())]
            } else {
                ops[rng.below(ops.len())]
            };
            trace.push(op);
            if check_step(&mut spec, &mut sut, op, &mut rng, &trace) {
                let name = format!("{op:?}");
                let name = name.split('(').next().unwrap_or_default().to_owned();
                *taken.entry(name).or_default() += 1;
            }
            steps += 1;
        }
        // WF_vars(SelfProgress): Theseus takes every rollback it may. RegressionHealed: then
        // no rigging or hull change is left applied and regressed.
        for i in 0..spec.changes.len() {
            if spec.enabled(Op::SelfRollback(i)) {
                trace.push(Op::SelfRollback(i));
                assert!(check_step(
                    &mut spec,
                    &mut sut,
                    Op::SelfRollback(i),
                    &mut rng,
                    &trace
                ));
                steps += 1;
            }
        }
        let healed = sut
            .state()
            .changes
            .iter()
            .all(|c| c.layer == Layer::Keel || !(c.status == Stat::Applied && c.regressed));
        assert!(healed, "RegressionHealed violated\ntrace: {trace:?}");
    }
    println!("seed {seed:#x}: {steps} steps over {episodes} episodes; actions taken: {taken:?}");
    for action in [
        "Propose",
        "Gate",
        "GateReject",
        "Approve",
        "Decline",
        "Apply",
        "Regress",
        "SelfRollback",
        "HumanRollback",
        "SetMode",
    ] {
        assert!(
            taken.get(action).copied().unwrap_or(0) >= 10,
            "the walk took {action} fewer than 10 times: {taken:?}"
        );
    }
}
