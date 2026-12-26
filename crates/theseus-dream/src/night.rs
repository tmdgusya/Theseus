//! One night's work: the dream as a Run of origin `dream` under the standing Task "Tend Theseus",
//! each phase in its own execution of that run, and the morning report the night always ends
//! with. The scheduler decides when; this decides nothing, it only does.

use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use theseus_ai::{CancellationToken, Message, ToolCallId};
use theseus_canon::Canon;
use theseus_host::{Completion, RunOutcome};
use theseus_ledger::{
    EntryKind, Execution, ExecutionId, Ledger, NewExecution, NewRun, NewTask, Origin, PlankSet,
    Ref, RunId, RunStatus, Status, TaskId, TaskStatus,
};
use theseus_loop::StopReason;

use crate::DreamError;
use crate::config::DreamConfig;
use crate::keeper::Applier;
use crate::spec::Phase;
use crate::step::{Cx, Done, DreamInfo, Mind, Step, StepEnd};
use crate::store::{Current, Cut, CutReason, DreamRecord, Outcome, PhaseRecord, Store, stamp};
use crate::view::LedgerView;

/// The standing Task every dream serves.
pub const TEND: &str = "Tend Theseus";

/// The role a dream's run sails under; each phase's execution has its own crew role.
const DREAMER: &str = "dreamer";
const HERALD: &str = "herald";

pub(crate) enum PhaseEnd {
    Done { cost: u64 },
    Yielded,
}

pub(crate) struct Night {
    pub ledger: Ledger,
    pub store: Store,
    pub view: LedgerView,
    pub world: PathBuf,
    pub mind: Option<Mind>,
    pub steps: BTreeMap<Phase, Box<dyn Step>>,
    pub config: DreamConfig,
}

/// What a finished phase execution stored as its outcome.
struct Finished {
    cost: u64,
    summary: Value,
    cut: Vec<Cut>,
}

fn finished(e: &Execution) -> Option<Finished> {
    let outcome: RunOutcome = serde_json::from_value(e.outcome.clone()?).ok()?;
    let RunOutcome::Done {
        completion: Completion::Return(v),
        ..
    } = outcome
    else {
        return None;
    };
    Some(Finished {
        cost: v["cost"].as_u64()?,
        summary: v["summary"].clone(),
        cut: serde_json::from_value(v["cut"].clone()).unwrap_or_default(),
    })
}

/// The refs a summary's `cites` names.
fn cites(summary: &Value) -> impl Iterator<Item = Ref> + '_ {
    summary["cites"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c.as_str()?.parse::<Ref>().ok())
}

/// Writes what a step's summary says to the night watch: each of its `lines` (`{text, cites}`)
/// if it has them, else its `line`; each cites `execution` besides its own citations. A summary
/// with neither writes nothing.
fn log_summary(
    cx: &mut Cx<'_>,
    label: &str,
    execution: ExecutionId,
    summary: &Value,
) -> Result<(), DreamError> {
    let lines: Vec<(String, &Value)> = match summary["lines"].as_array() {
        Some(lines) => lines
            .iter()
            .filter_map(|l| Some((l["text"].as_str()?.to_owned(), l)))
            .collect(),
        None => match summary["line"].as_str() {
            Some(line) => vec![(line.to_owned(), summary)],
            None => Vec::new(),
        },
    };
    let many = lines.len() > 1;
    for (i, (text, with)) in lines.into_iter().enumerate() {
        let mut all = vec![Ref::Exec(execution)];
        all.extend(cites(with));
        let label = if many {
            format!("{label}-{i}")
        } else {
            label.to_owned()
        };
        cx.log(&label, "note", &text, &all)?;
    }
    Ok(())
}

fn hhmm(time: &str) -> &str {
    time.get(11..16).unwrap_or(time)
}

impl Night {
    fn model(&self) -> Option<String> {
        self.mind.as_ref().map(|m| m.alias.clone())
    }

    fn planks(&self, role: &str) -> PlankSet {
        crate::step::planks(role, &self.model().unwrap_or_else(|| "none".into()))
    }

    /// The standing Task, found or created.
    fn standing_task(&self, canon: &Canon) -> Result<TaskId, DreamError> {
        if let Some(task) = self.view.standing_task(TEND)? {
            return Ok(task);
        }
        let bundle = canon.bundle();
        let serves = bundle
            .concepts()
            .find(|c| c.is_type("World"))
            .or_else(|| bundle.concepts().find(|c| c.is_vision()))
            .map(|c| c.id.to_string())
            .ok_or_else(|| DreamError::NoVision(self.world.display().to_string()))?;
        Ok(self.ledger.create_task(&NewTask {
            title: TEND.into(),
            serves,
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })?)
    }

    /// The dream in progress, or a new one: its run is found (a run left open by a crash) or
    /// created, its window fixed, and the whole kept before any phase runs.
    pub fn open(
        &self,
        canon: &Canon,
        now: DateTime<Utc>,
        cap: Option<u64>,
    ) -> Result<Current, DreamError> {
        if let Some(current) = self.store.current()? {
            return Ok(current);
        }
        let task = self.standing_task(canon)?;
        let run = match self.view.open_dream_run(task)? {
            Some(run) => run,
            None => self.ledger.create_run(&NewRun {
                task,
                origin: Origin::Dream,
                role: DREAMER.into(),
                model: self.model().unwrap_or_else(|| "none".into()),
                plank_set: self.planks(DREAMER),
                world: Some(self.world.display().to_string()),
            })?,
        };
        let window_to = stamp(now);
        if self.ledger.session(run)?.is_empty() {
            let within = cap.map_or_else(String::new, |cap| format!(" within {cap} tokens,"));
            let brief = Message::user(format!(
                "Dream of {window_to}: digest waking experience that ended by then,{within} and end with the morning report."
            ));
            self.ledger
                .append_session(run, &[(EntryKind::Message, json!(brief))])?;
        }
        let current = Current {
            run,
            task,
            window_to: window_to.clone(),
            fell_asleep_at: window_to,
            cap,
            phase: Phase::Replay,
            spent: 0,
            cut: Vec::new(),
            yields: Vec::new(),
        };
        self.store.save_current(&current)?;
        Ok(current)
    }

    /// The execution of `call` (a phase, or `apply`) in the dream `run`: created on first use,
    /// the same one after.
    fn execution(&self, run: RunId, call: &str, role: &str) -> Result<Execution, DreamError> {
        let id = self.ledger.create_call_execution(
            run,
            call,
            &NewExecution {
                run_id: None,
                code: format!(
                    "// theseus-dream {}: the `{call}` step of a dream, run natively. Each call it makes is in the journal.\n",
                    env!("CARGO_PKG_VERSION")
                ),
                origin: Origin::Dream,
                plank_set: self.planks(role),
                role: role.into(),
                model: self.model(),
            },
        )?;
        Ok(self.ledger.execution(id)?)
    }

    /// The phases of this dream that have finished, in order.
    fn finished_phases(
        &self,
        current: &Current,
    ) -> Result<Vec<(PhaseRecord, Vec<Cut>)>, DreamError> {
        let mut out = Vec::new();
        for phase in Phase::ALL.into_iter().filter(|p| *p != Phase::Report) {
            let Some(id) = self.ledger.call_execution(current.run, phase.as_str())? else {
                continue;
            };
            let execution = self.ledger.execution(id)?;
            if let Some(f) = finished(&execution) {
                let record = PhaseRecord {
                    phase,
                    execution: id,
                    role: execution.role,
                    cost: f.cost,
                    summary: f.summary,
                };
                out.push((record, f.cut));
            }
        }
        Ok(out)
    }

    fn info(current: &Current) -> DreamInfo {
        DreamInfo {
            run: current.run,
            task: current.task,
            window_to: current.window_to.clone(),
        }
    }

    /// Runs `phase` with what the sleep has left of its budget, if it has one, or reads what it
    /// cost if it already ran.
    pub async fn run_phase(
        &self,
        canon: &Canon,
        current: &Current,
        phase: Phase,
        preempt: &CancellationToken,
    ) -> Result<PhaseEnd, DreamError> {
        let step = self.steps.get(&phase).ok_or(DreamError::NoStep(phase))?;
        let execution = self.execution(current.run, phase.as_str(), step.role())?;
        if execution.status != Status::Running {
            let f = finished(&execution).ok_or_else(|| {
                DreamError::Call(format!("{} ended without a phase outcome", execution.id))
            })?;
            return Ok(PhaseEnd::Done { cost: f.cost });
        }
        let earlier: BTreeMap<Phase, Value> = self
            .finished_phases(current)?
            .into_iter()
            .map(|(p, _)| (p.phase, p.summary))
            .collect();
        let dream = Self::info(current);
        let mut cx = Cx::new(
            &self.ledger,
            &self.view,
            canon,
            &self.store,
            &self.config,
            &dream,
            &earlier,
            &execution,
            self.mind.as_ref(),
            preempt,
            current.cap.map(|cap| cap.saturating_sub(current.spent)),
        );
        if phase == Phase::Replay {
            let waiting = self.view.to_digest(&current.window_to, current.run)?.len();
            cx.log(
                "asleep",
                "event",
                &format!("Fell asleep. {waiting} waking executions to digest."),
                &[Ref::Exec(execution.id)],
            )?;
        }
        if cx.preempted() {
            return Ok(PhaseEnd::Yielded);
        }
        // A step that fails, or gives way with nobody aboard, costs the night that phase and
        // nothing more: the dream moves on toward its report with the failure on record.
        let failed = |what: String| Done {
            summary: json!({ "line": format!("{phase}: {what}; nothing from it was kept.") }),
            cut: vec![Cut {
                phase,
                what,
                reason: CutReason::Failed,
            }],
        };
        let done = match step.run(&mut cx).await {
            Ok(StepEnd::Yielded) if cx.preempted() => return Ok(PhaseEnd::Yielded),
            Ok(StepEnd::Yielded) => failed(format!("{phase} gave way with nobody aboard")),
            Ok(StepEnd::Done(done)) => done,
            Err(e) => failed(format!("{phase} failed: {e}")),
        };
        // Every phase costs at least one unit, so a dream always moves toward its report.
        let cost = cx.used().max(1);
        let outcome = RunOutcome::Done {
            completion: Completion::Return(json!({
                "cost": cost,
                "summary": done.summary,
                "cut": done.cut,
            })),
            console: Vec::new(),
        };
        self.ledger
            .finish(execution.id, Status::Done, &serde_json::to_value(&outcome)?)?;
        Ok(PhaseEnd::Done { cost })
    }

    /// Apply: hands what `record` staged to `applier` in the dream's own `apply` execution, and
    /// writes what it did to the night watch. Done once per dream: an `apply` that finished is
    /// not run again; one a failure or a crash left running is.
    pub fn apply(&self, applier: &mut dyn Applier, record: &DreamRecord) -> Result<(), DreamError> {
        let execution = self.execution(record.run, "apply", applier.role())?;
        if execution.status != Status::Running {
            return Ok(());
        }
        let canon = Canon::open(&self.world)?;
        let dream = DreamInfo {
            run: record.run,
            task: record.task,
            window_to: record.window_to.clone(),
        };
        let earlier: BTreeMap<Phase, Value> = record
            .phases
            .iter()
            .map(|p| (p.phase, p.summary.clone()))
            .collect();
        let never = CancellationToken::new();
        let mut cx = Cx::new(
            &self.ledger,
            &self.view,
            &canon,
            &self.store,
            &self.config,
            &dream,
            &earlier,
            &execution,
            self.mind.as_ref(),
            &never,
            Some(0),
        );
        // An applier that fails leaves its execution running: the next Apply runs it again, and
        // what it journaled the first time is not done twice.
        let done = applier.apply(&mut cx, record)?;
        log_summary(&mut cx, "apply", execution.id, &done.summary)?;
        let outcome = RunOutcome::Done {
            completion: Completion::Return(json!({ "summary": done.summary, "cut": done.cut })),
            console: Vec::new(),
        };
        self.ledger
            .finish(execution.id, Status::Done, &serde_json::to_value(&outcome)?)?;
        Ok(())
    }

    /// ⑤ Report: the Dream record and the morning report, written by the Herald in the report's
    /// execution. It spends nothing and runs whatever was cut. The record is journaled, so a report
    /// that gives way and runs again writes the same record and the same lines.
    pub fn report(
        &self,
        canon: &Canon,
        current: &Current,
        now: DateTime<Utc>,
    ) -> Result<DreamRecord, DreamError> {
        let execution = self.execution(current.run, Phase::Report.as_str(), HERALD)?;
        let dream = Self::info(current);
        let earlier = BTreeMap::new();
        let never = CancellationToken::new();
        let mut cx = Cx::new(
            &self.ledger,
            &self.view,
            canon,
            &self.store,
            &self.config,
            &dream,
            &earlier,
            &execution,
            self.mind.as_ref(),
            &never,
            Some(0),
        );
        let finished = self.finished_phases(current)?;
        let mut cut = current.cut.clone();
        cut.extend(finished.iter().flat_map(|(_, c)| c.iter().cloned()));
        // In the order of the night: what each phase left undone, then the phases that never ran.
        cut.sort_by_key(|c| c.phase);
        let phases: Vec<PhaseRecord> = finished.into_iter().map(|(p, _)| p).collect();
        let fresh = DreamRecord {
            run: current.run,
            task: current.task,
            window_to: current.window_to.clone(),
            fell_asleep_at: current.fell_asleep_at.clone(),
            woke_at: stamp(now.max(Utc::now())),
            spent: phases.iter().map(|p| p.cost).sum(),
            cap: current.cap,
            digested: self.store.digested_by(current.run)?,
            outcome: if cut.is_empty() {
                Outcome::Complete
            } else {
                Outcome::Cut
            },
            cut,
            phases,
            yields: current.yields.clone(),
        };
        let (_, value) = cx.call(
            "dream.record",
            &json!({ "run": current.run.to_string() }),
            |_| Ok(serde_json::to_value(&fresh)?),
        )?;
        let record: DreamRecord = serde_json::from_value(value)?;

        let me = Ref::Exec(execution.id);
        let mut all = vec![me];
        all.extend(record.phases.iter().map(|p| Ref::Exec(p.execution)));
        let spent = match record.cap {
            Some(cap) => {
                let percent = record.spent as f64 * 100.0 / cap.max(1) as f64;
                let spent = record.spent;
                format!("spent {spent} of {cap} tokens ({percent:.1}% of the sleep's budget)")
            }
            None => format!("spent {} tokens; no limit is set", record.spent),
        };
        cx.log(
            "summary",
            "event",
            &format!(
                "Last night's dream ({}–{} UTC): {spent}.",
                hhmm(&record.fell_asleep_at),
                hhmm(&record.woke_at),
            ),
            &all,
        )?;
        for p in &record.phases {
            log_summary(&mut cx, p.phase.as_str(), p.execution, &p.summary)?;
        }
        if !record.yields.is_empty() {
            let gave: Vec<String> = record
                .yields
                .iter()
                .map(|y| {
                    let who = match y.to {
                        crate::store::Sailor::User => "the captain",
                        crate::store::Sailor::Crew => "a Crew",
                    };
                    format!("to {who} during {} at {}", y.phase, hhmm(&y.at))
                })
                .collect();
            cx.log(
                "yields",
                "note",
                &format!("Gave way {}; resumed where it stopped.", gave.join(", ")),
                &[me],
            )?;
        }
        if !record.cut.is_empty() {
            let items: Vec<String> = record
                .cut
                .iter()
                .map(|c| {
                    let why = serde_json::to_value(c.reason)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_default();
                    format!("{} ({why})", c.what)
                })
                .collect();
            cx.log(
                "cut",
                "note",
                &format!("Cut off: {}.", items.join("; ")),
                &[me],
            )?;
        }
        cx.log(
            "woke",
            "event",
            &format!(
                "Woke at {} UTC. What the dream prepared is applied once nobody is sailing.",
                hhmm(&record.woke_at)
            ),
            &[me],
        )?;

        if self.ledger.execution(execution.id)?.status == Status::Running {
            let outcome = RunOutcome::Done {
                completion: Completion::Return(json!({ "record": record.run.to_string() })),
                console: Vec::new(),
            };
            self.ledger
                .finish(execution.id, Status::Done, &serde_json::to_value(&outcome)?)?;
        }
        if self.ledger.run(current.run)?.status == RunStatus::Running {
            let end = StopReason::Concluded {
                call: ToolCallId(Phase::Report.as_str().into()),
                value: json!({ "record": &record }),
            };
            self.ledger
                .append_session(current.run, &[(EntryKind::End, json!(end))])?;
        }
        Ok(record)
    }
}
