//! The shipyard: the effects around the store. It runs the gates, lands changes (a plank text,
//! or a commit on the repository line), asks the sovereign where the layer and mode call for it,
//! watches real runs after an apply, and rolls back what regressed.
//!
//! Every effect outside the store (git, a petition) comes after the store says the step is
//! enabled, and every method can run again after a crash and converge.

use theseus_ledger::{Execution, ExecutionId, PetitionId, Status};

use crate::exam::{ExamScore, ExamSet, Examinee, Leak, Scan};
use crate::gate::{AuditorVerdict, CheckRun, Command, GateKind, GateReport};
use crate::model::{
    Change, Gates, Health, HullMode, Improvement, ImprovementId, Layer, Metrics, Purpose,
    Rejection, Roller, Stage, Step, layer_of,
};
use crate::petition;
use crate::repo::Repo;
use crate::store::{PlankRef, Store, approves};
use crate::{Error, Result};

/// When the watch decides: after `runs` finished real runs on the new plank, it regresses if
/// their success rate is more than `tolerance` below the rate of the last `runs` real runs on
/// the plank it replaced (`floor` when there were none).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WatchPolicy {
    pub runs: usize,
    pub tolerance: f64,
    pub floor: f64,
}

impl Default for WatchPolicy {
    fn default() -> Self {
        WatchPolicy {
            runs: 5,
            tolerance: 0.1,
            floor: 0.5,
        }
    }
}

/// What the gates said, in scalars only.
#[derive(Debug, Clone, PartialEq)]
pub enum GateOutcome {
    Passed {
        exam: ExamScore,
        baseline: ExamScore,
    },
    /// Rejected: the gates it failed.
    Failed {
        gates: Vec<GateKind>,
        exam: ExamScore,
        baseline: ExamScore,
    },
    /// An exam canary leaked into the candidate: rejected, and the sovereign asked to replace
    /// the exam item.
    Quarantined,
}

/// What [`Shipyard::advance`] did.
#[derive(Debug, Clone, PartialEq)]
pub enum Advance {
    /// Its gates have not run.
    AwaitingGates,
    Applied(PlankRef),
    /// Waiting for the sovereign's answer to this petition.
    Asked(PetitionId),
    Rejected(Rejection),
    /// The new plank version, if the old one had not already been replaced.
    RolledBack(Option<PlankRef>),
    /// Nothing for Theseus to do.
    Settled(Stage),
}

/// What [`Shipyard::watch`] saw.
#[derive(Debug, Clone, PartialEq)]
pub enum Watch {
    /// Fewer finished real runs on the new plank than the policy waits for.
    Waiting {
        seen: usize,
        needed: usize,
    },
    Kept {
        post: Metrics,
        baseline: Metrics,
    },
    RolledBack {
        post: Metrics,
        baseline: Metrics,
        plank: Option<PlankRef>,
    },
    /// A keel change regressed: the sovereign is asked to roll it back.
    Asked {
        post: Metrics,
        baseline: Metrics,
        petition: PetitionId,
    },
    /// Not under watch.
    Settled(Stage),
}

pub struct Shipyard {
    pub store: Store,
    pub exam: ExamSet,
    pub examinee: Box<dyn Examinee>,
    /// Where hull and keel changes land. Without it a patch cannot be gated.
    pub repo: Option<Repo>,
    pub tests: Command,
    pub tlc: Command,
    pub watch: WatchPolicy,
}

impl Shipyard {
    pub fn new(store: Store, exam: ExamSet, examinee: Box<dyn Examinee>) -> Shipyard {
        Shipyard {
            store,
            exam,
            examinee,
            repo: None,
            tests: Command::cargo_test(),
            tlc: Command::tlc(),
            watch: WatchPolicy::default(),
        }
    }

    fn repo(&self) -> Result<&Repo> {
        self.repo
            .as_ref()
            .ok_or_else(|| Error::Invalid("hull and keel changes need a repository".into()))
    }

    /// Runs the gates its layer requires: the canary scan first, then the exam (candidate and
    /// baseline), tests and TLC in the candidate's worktree for a patch, and the auditor's
    /// verdict. A failed gate rejects it; a leaked canary quarantines it.
    pub fn gate(&mut self, id: ImprovementId, auditor: &AuditorVerdict) -> Result<GateOutcome> {
        let imp = self.store.check(id, Step::Gate)?;
        if auditor.auditor.provider() == imp.author.provider() {
            return Err(Error::Invalid(format!(
                "the auditor {} is of the author's provider",
                auditor.auditor
            )));
        }
        let clean = match self.exam.scan(&imp) {
            Scan::Clean(clean) => clean,
            Scan::Leak(leak) => {
                self.store.quarantine(id, &leak)?;
                self.ask_to_replace(&imp, &leak)?;
                return Ok(GateOutcome::Quarantined);
            }
        };
        let (candidate, checks) = match &imp.change {
            Change::Rigging { .. } => (None, Vec::new()),
            Change::Patch(patch) => {
                let repo = self.repo()?;
                let commit = repo.prepare(id, patch, &imp.title)?;
                // The layer was read off the diff; the commit says what it really touches.
                let touched = repo.touched(patch.base(), &commit)?;
                if layer_of(touched.iter().map(String::as_str)) == Layer::Keel
                    && imp.layer() != Layer::Keel
                {
                    return Err(Error::Invalid(format!(
                        "{id} reads as hull, but its commit touches the keel: {}",
                        touched.join(", ")
                    )));
                }
                let tree = repo.worktree(&commit)?;
                let checks = vec![
                    CheckRun::tests(&self.tests, tree.path()),
                    CheckRun::tlc(&self.tlc, tree.path()),
                ];
                (Some(commit), checks)
            }
        };
        let exam = self.exam.sit(
            &self.store,
            self.examinee.as_mut(),
            &imp,
            candidate.as_deref(),
        )?;
        let (score, baseline) = (exam.candidate, exam.baseline);
        let report = GateReport {
            canary: clean,
            exam,
            checks,
            auditor: auditor.clone(),
            candidate,
        };
        let failed = report.failed(imp.layer());
        if self.store.record_gates(id, &report)? {
            Ok(GateOutcome::Passed {
                exam: score,
                baseline,
            })
        } else {
            self.store.reject_failed(id)?;
            Ok(GateOutcome::Failed {
                gates: failed,
                exam: score,
                baseline,
            })
        }
    }

    /// Takes Theseus's next step for an improvement, whatever it is now: settle failed gates,
    /// ask the sovereign where the layer and mode require it, read its answer, land the change,
    /// roll back a regression. Running it again changes nothing until the world does.
    pub fn advance(&mut self, id: ImprovementId) -> Result<Advance> {
        let imp = self.store.improvement(id)?;
        match imp.stage {
            Stage::Proposed(Gates::Pending) => Ok(Advance::AwaitingGates),
            Stage::Proposed(Gates::Failed) => {
                self.store.reject_failed(id)?;
                Ok(Advance::Rejected(Rejection::GateFailed))
            }
            Stage::Proposed(Gates::Passed { approval }) => {
                let mode = self.store.hull_mode()?;
                if approval.is_none() && imp.layer().needs_sovereign(mode) {
                    let petition = self.petition(id, Purpose::Approval)?;
                    if self.store.ledger().petition(petition)?.answer.is_none() {
                        return Ok(Advance::Asked(petition));
                    }
                    let stage = self.store.decide(id, petition)?;
                    if let Some(execution) = self.store.improvement(id)?.petition(Purpose::Approval)
                    {
                        petition::close(self.store.path(), execution)?;
                    }
                    if let Stage::Rejected(r) = stage {
                        return Ok(Advance::Rejected(r));
                    }
                }
                self.land(&imp).map(Advance::Applied)
            }
            Stage::Applied {
                health: Health::Regressed,
                ..
            } => self.heal_regression(&imp),
            // Quarantined, but the process died before its gate asked to replace the leaked
            // item: before the gate was written down, or after.
            Stage::Rejected(Rejection::Quarantined) => {
                match imp.petition(Purpose::ReplaceExamItem) {
                    None => match self.exam.scan(&imp) {
                        Scan::Leak(leak) => self.ask_to_replace(&imp, &leak).map(Advance::Asked),
                        Scan::Clean(_) => Ok(Advance::Settled(imp.stage)),
                    },
                    Some(gate) if petition::opened(self.store.ledger(), gate)?.is_none() => {
                        petition::ask(self.store.path(), gate).map(Advance::Asked)
                    }
                    Some(_) => Ok(Advance::Settled(imp.stage)),
                }
            }
            stage => Ok(Advance::Settled(stage)),
        }
    }

    fn ask_to_replace(&self, imp: &Improvement, leak: &Leak) -> Result<PetitionId> {
        let question = format!(
            "The canary of exam item {} appeared in {} \"{}\", which is quarantined. \
             The item may have leaked; answer `approve` once it is replaced.",
            leak.item, imp.id, imp.title
        );
        self.open(imp.id, Purpose::ReplaceExamItem, &question)
    }

    /// [`Shipyard::advance`] for every improvement still in motion (SelfImprove.tla
    /// SelfProgress): a regressed rigging or hull change is rolled back by the time it returns.
    pub fn heal(&mut self) -> Vec<(ImprovementId, Result<Advance>)> {
        let in_motion = |i: &Improvement| match i.stage {
            Stage::Proposed(Gates::Pending) => false,
            // Until its gate asks to replace the leaked item; `advance` settles it after.
            Stage::Rejected(Rejection::Quarantined) => true,
            stage => !stage.is_final(),
        };
        let ids = match self.store.improvements() {
            Ok(all) => all
                .into_iter()
                .filter(in_motion)
                .map(|i| i.id)
                .collect::<Vec<_>>(),
            Err(e) => return vec![(ImprovementId(0), Err(e))],
        };
        ids.into_iter()
            .map(|id| (id, self.advance(id)))
            .filter(|(_, r)| !matches!(r, Ok(Advance::Settled(_))))
            .collect()
    }

    /// Compares the real runs on an applied change's plank with the runs before it. Kept, or
    /// regressed: rigging and hull roll back on their own, keel goes to the sovereign.
    pub fn watch(&mut self, id: ImprovementId) -> Result<Watch> {
        let imp = self.store.improvement(id)?;
        let Stage::Applied {
            version,
            health: Health::Watching,
            ..
        } = imp.stage
        else {
            return Ok(Watch::Settled(imp.stage));
        };
        let (key, now, before) = self.stamps(&imp, version)?;
        let policy = self.watch;
        let runs = self
            .store
            .finished_real_runs(&key, &now, false, policy.runs)?;
        if runs.len() < policy.runs {
            return Ok(Watch::Waiting {
                seen: runs.len(),
                needed: policy.runs,
            });
        }
        let earlier = match before {
            Some(b) => self.store.finished_real_runs(&key, &b, true, policy.runs)?,
            None => Vec::new(),
        };
        let post = self.metrics(&runs)?;
        let baseline = self.metrics(&earlier)?;
        let after = post.rate().unwrap_or(0.0);
        if after + policy.tolerance >= baseline.rate().unwrap_or(policy.floor) {
            self.store.keep(id, post, baseline)?;
            return Ok(Watch::Kept { post, baseline });
        }
        self.store.record_regression(id, post, baseline)?;
        let imp = self.store.improvement(id)?;
        match self.heal_regression(&imp)? {
            Advance::RolledBack(plank) => Ok(Watch::RolledBack {
                post,
                baseline,
                plank,
            }),
            Advance::Asked(petition) => Ok(Watch::Asked {
                post,
                baseline,
                petition,
            }),
            other => Err(Error::Invalid(format!("{id} regressed, then {other:?}"))),
        }
    }

    /// The improvement's `purpose` petition: the one it has (asked now if the process died
    /// before its gate ran), or a new one if the store enables asking now. For
    /// [`Purpose::Approval`] and [`Purpose::Rollback`].
    pub fn petition(&mut self, id: ImprovementId, purpose: Purpose) -> Result<PetitionId> {
        let imp = self.store.improvement(id)?;
        if let Some(gate) = imp.petition(purpose) {
            return self.asked(gate);
        }
        let exam = self
            .store
            .gate_runs(id)?
            .into_iter()
            .find_map(|g| g.exam)
            .map(|(c, b)| format!("exam {c}, baseline {b}"))
            .unwrap_or_else(|| "no exam".into());
        let layer = imp.layer();
        let question = match purpose {
            Purpose::Approval => {
                let place = match (&imp.change, self.repo.as_ref()) {
                    (Change::Patch(_), Some(repo)) => format!(
                        " It is branch {} ({}); approving lands it on {}.",
                        Repo::branch(id),
                        imp.gate_runs().and_then(|(_, c)| c).unwrap_or("?"),
                        repo.line()
                    ),
                    _ => String::new(),
                };
                format!(
                    "{layer} change {id} \"{}\" passed its gates ({exam}).{place} Expected: {} \
                     Answer `approve` to apply it.",
                    imp.title, imp.expected
                )
            }
            Purpose::Rollback => format!(
                "{layer} change {id} \"{}\" regressed on real runs. Answer `approve` to roll it back.",
                imp.title
            ),
            Purpose::ReplaceExamItem => {
                return Err(Error::Invalid(
                    "the gate asks to replace an exam item".into(),
                ));
            }
        };
        self.open(id, purpose, &question)
    }

    /// Asks the sovereign to switch the hull mode. Only its approval of this petition can
    /// switch it ([`crate::SovereignAct::Petition`]); Theseus can do no more than ask, and asks
    /// once: while the sovereign has not answered a request for `mode`, it is that petition.
    pub fn ask_hull_mode(&self, mode: HullMode, why: &str) -> Result<PetitionId> {
        let question = format!(
            "Theseus asks to switch the hull mode to {mode}. {why} Answer `approve` to switch."
        );
        let gate = petition::gate(self.store.path(), &question, "improve/hull-mode")?;
        self.asked(self.store.request_mode(&gate, mode)?)
    }

    /// The gate that asks is written down with the improvement's `petitioned` event, then run.
    fn open(&self, id: ImprovementId, purpose: Purpose, question: &str) -> Result<PetitionId> {
        let gate = petition::gate(self.store.path(), question, &id.to_string())?;
        self.asked(self.store.record_petition(id, purpose, &gate)?)
    }

    /// The petition `gate` opened, or opens now if it has not run yet.
    fn asked(&self, gate: ExecutionId) -> Result<PetitionId> {
        match petition::opened(self.store.ledger(), gate)? {
            Some(petition) => Ok(petition),
            None => petition::ask(self.store.path(), gate),
        }
    }

    fn land(&self, imp: &Improvement) -> Result<PlankRef> {
        match &imp.change {
            Change::Rigging { .. } => self.store.apply(imp.id, None),
            Change::Patch(patch) => {
                self.store.check(imp.id, Step::Apply)?;
                let candidate = imp
                    .gate_runs()
                    .and_then(|(_, c)| c)
                    .ok_or_else(|| Error::Invalid(format!("{} has no candidate commit", imp.id)))?;
                self.repo()?.land(patch.base(), candidate)?;
                self.store.apply(imp.id, Some(candidate))
            }
        }
    }

    fn heal_regression(&mut self, imp: &Improvement) -> Result<Advance> {
        if imp.layer() != Layer::Keel {
            return self
                .roll_back(imp, Roller::Theseus)
                .map(Advance::RolledBack);
        }
        let petition = self.petition(imp.id, Purpose::Rollback)?;
        match self.store.ledger().petition(petition)?.answer {
            None => Ok(Advance::Asked(petition)),
            Some(a) if approves(Some(&a)) => {
                let plank = self.roll_back(imp, Roller::Sovereign { petition })?;
                if let Some(execution) = imp.petition(Purpose::Rollback) {
                    petition::close(self.store.path(), execution)?;
                }
                Ok(Advance::RolledBack(plank))
            }
            Some(_) => Ok(Advance::Settled(imp.stage)),
        }
    }

    fn roll_back(&self, imp: &Improvement, by: Roller) -> Result<Option<PlankRef>> {
        let sovereign = matches!(by, Roller::Sovereign { .. });
        self.store.check(imp.id, Step::RollBack { sovereign })?;
        let reverted = match (&imp.change, imp.stage) {
            (Change::Patch(_), Stage::Applied { version, .. }) => {
                let landed = self.landed(imp, version)?;
                Some(self.repo()?.revert(&landed)?)
            }
            _ => None,
        };
        self.store.roll_back(imp.id, by, reverted.as_deref())
    }

    /// The commit a patch's plank version moved the line to.
    fn landed(&self, imp: &Improvement, version: u32) -> Result<String> {
        self.store
            .plank(&imp.plank(), version)?
            .and_then(|p| p.content)
            .ok_or_else(|| Error::Invalid(format!("{} has no landed commit", imp.id)))
    }

    /// The plank-set entry that marks real runs on this change, and on what it replaced: a
    /// rigging plank's version, or for a patch the `binary` the engine was built from.
    fn stamps(&self, imp: &Improvement, version: u32) -> Result<(String, String, Option<String>)> {
        let short = |sha: &str| sha.chars().take(12).collect::<String>();
        Ok(match &imp.change {
            Change::Rigging { plank, .. } => (
                plank.to_string(),
                format!("v{version}"),
                imp.base.map(|b| format!("v{b}")),
            ),
            Change::Patch(patch) => (
                "binary".into(),
                short(&self.landed(imp, version)?),
                Some(short(patch.base())),
            ),
        })
    }

    fn metrics(&self, runs: &[ExecutionId]) -> Result<Metrics> {
        let mut m = Metrics {
            runs: 0,
            succeeded: 0,
        };
        for &id in runs {
            m.runs += 1;
            if succeeded(&self.store.ledger().execution(id)?) {
                m.succeeded += 1;
            }
        }
        Ok(m)
    }
}

/// A real run succeeded: it finished, and if it reported, it reported done.
fn succeeded(e: &Execution) -> bool {
    e.status == Status::Done
        && e.outcome
            .as_ref()
            .and_then(|o| o.pointer("/completion/report/status"))
            .is_none_or(|s| s == "done")
}
