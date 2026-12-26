//! The improvement store: its own tables in the ledger file, migrated idempotently beside the
//! ledger's. Each write method is one SelfImprove.tla action, refused unless [`check`] enables it,
//! and commits in one transaction.

use std::cmp::Ordering;
use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};
use theseus_ledger::{
    ExecutionId, Ledger, NewExecution, PetitionId, PlankSet, Ref, Saw, Verdict, bring_up,
    content_hash,
};

use crate::exam::{ExamScore, Leak};
use crate::gate::{GateKind, GateReport, GateRun};
use crate::model::{
    Change, Event, EventBody, Health, HullMode, Improvement, ImprovementId, Layer, Metrics,
    ModelRef, Patch, Proposal, Purpose, Refusal, RejectReason, RiggingPlank, Roller, Stage, Step,
    check,
};
use crate::{Error, Result};

/// Migrations in order; a store at version `n` has applied the first `n`.
const MIGRATIONS: [&str; 1] = [include_str!("schema.sql")];

/// The sovereign's own act, the only thing that changes the hull mode (SelfImprove.tla
/// ModeOnlyByHuman).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SovereignAct {
    /// The sovereign did it at the console: the TUI's `/improve hull auto`, or the CLI applying
    /// `self_improve.hull` from the settings the sovereign edits. Only those entry points build
    /// this; no host function can. The text says which.
    Console(String),
    /// The sovereign approved a petition Theseus opened to ask for this mode.
    Petition(PetitionId),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlankRef {
    pub name: String,
    pub version: u32,
}

impl fmt::Display for PlankRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@v{}", self.name, self.version)
    }
}

/// One version of a plank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plank {
    pub name: String,
    pub version: u32,
    pub layer: Layer,
    /// Rigging: the text. Hull and keel: the commit the repository line moved to. `None`: retired.
    pub content: Option<String>,
    pub content_hash: Option<String>,
    /// The improvement that wrote it, applying or rolling back; `None` for a seed plank.
    pub improvement: Option<ImprovementId>,
    /// A rigging rollback: the version whose text it puts back.
    pub restores: Option<u32>,
    pub at: String,
}

impl Plank {
    pub fn at_ref(&self) -> PlankRef {
        PlankRef {
            name: self.name.clone(),
            version: self.version,
        }
    }
}

/// How many of [`MIGRATIONS`] the store that `conn` reads has applied.
fn applied(conn: &Connection) -> rusqlite::Result<usize> {
    let there = conn
        .prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'improve_schema'")?
        .exists([])?;
    match there {
        true => conn.query_row("SELECT count(*) FROM improve_schema", [], |r| r.get(0)),
        false => Ok(0),
    }
}

pub struct Store {
    path: PathBuf,
    ledger: Ledger,
    conn: Connection,
}

impl Store {
    /// Opens the ledger at `path` (migrating it first, since these tables cite its executions)
    /// and brings this crate's tables up to date. Safe to run from several processes at once.
    pub fn open(path: &Path) -> Result<Store> {
        let ledger = Ledger::open(path)?;
        let conn = theseus_ledger::connect(path)?;
        let store = Store {
            path: path.to_path_buf(),
            ledger,
            conn,
        };
        store.migrate()?;
        Ok(store)
    }

    /// The store at `path` for a caller that only reads: nothing is created or migrated. `None`
    /// when no improvement was ever kept there.
    pub fn open_read_only(path: &Path) -> Result<Option<Store>> {
        let conn = theseus_ledger::read_only_with(path, "planks")?;
        Ok(conn
            .zip(Ledger::open_existing(path)?)
            .map(|(conn, ledger)| Store {
                path: path.to_path_buf(),
                ledger,
                conn,
            }))
    }

    fn migrate(&self) -> Result<()> {
        let saw = bring_up(
            &self.conn,
            |conn| {
                Ok(match applied(conn)?.cmp(&MIGRATIONS.len()) {
                    Ordering::Less => Saw::Behind,
                    Ordering::Equal => Saw::Settled,
                    Ordering::Greater => Saw::Ahead,
                })
            },
            |tx| {
                tx.execute_batch(
                    "CREATE TABLE IF NOT EXISTS improve_schema (
                       version INTEGER PRIMARY KEY,
                       at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')))",
                )?;
                for (i, sql) in MIGRATIONS.iter().enumerate().skip(applied(tx)?) {
                    tx.execute_batch(sql)?;
                    tx.execute("INSERT INTO improve_schema (version) VALUES (?1)", [i + 1])?;
                }
                Ok(())
            },
        )?;
        if saw == Saw::Ahead {
            return Err(Error::Invalid(format!(
                "improve schema version {} is newer than this build",
                applied(&self.conn)?
            )));
        }
        Ok(())
    }

    /// Holds the write lock from its first statement, like the ledger's own writes.
    fn write(&self) -> Result<Transaction<'_>> {
        Ok(Transaction::new_unchecked(
            &self.conn,
            TransactionBehavior::Immediate,
        )?)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    // ── reads ───────────────────────────────────────────────────────────────────

    pub fn improvement(&self, id: ImprovementId) -> Result<Improvement> {
        load(&self.conn, id)
    }

    pub fn improvements(&self) -> Result<Vec<Improvement>> {
        let ids: Vec<i64> = self
            .conn
            .prepare("SELECT id FROM improvements ORDER BY id")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        ids.into_iter()
            .map(|id| load(&self.conn, ImprovementId(id)))
            .collect()
    }

    pub fn hull_mode(&self) -> Result<HullMode> {
        hull_mode(&self.conn)
    }

    /// Whether `step` is enabled for `id` now. Shipyard asks before an effect outside this
    /// store (git) so that it never acts on a step the store would then refuse.
    pub fn check(&self, id: ImprovementId, step: Step) -> Result<Improvement> {
        let imp = load(&self.conn, id)?;
        check(imp.stage, imp.layer(), hull_mode(&self.conn)?, step)?;
        Ok(imp)
    }

    pub fn plank(&self, name: &str, version: u32) -> Result<Option<Plank>> {
        plank(&self.conn, name, version)
    }

    /// The newest version of a plank, retired or not.
    pub fn current(&self, name: &str) -> Result<Option<Plank>> {
        latest(&self.conn, name)
    }

    /// Every version of a plank, oldest first.
    pub fn history(&self, name: &str) -> Result<Vec<Plank>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {PLANK_COLUMNS} FROM planks WHERE name = ?1 ORDER BY version"
        ))?;
        let rows = stmt.query_map([name], |r| Ok(plank_row(r)))?;
        rows.map(|r| r?).collect()
    }

    /// The rigging planks in force: the newest version of each, retired ones left out.
    pub fn active(&self) -> Result<Vec<Plank>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {PLANK_COLUMNS} FROM planks p WHERE layer = 'rigging' AND content IS NOT NULL
               AND version = (SELECT max(version) FROM planks WHERE name = p.name)
             ORDER BY name"
        ))?;
        let rows = stmt.query_map([], |r| Ok(plank_row(r)))?;
        rows.map(|r| r?).collect()
    }

    /// The rigging planks in force as plank-set entries (`procedure/slug` → `v3`), for whoever
    /// launches executions to stamp beside its own.
    pub fn active_planks(&self) -> Result<PlankSet> {
        let mut set = PlankSet::default();
        for p in self.active()? {
            set.0.insert(p.name, format!("v{}", p.version));
        }
        Ok(set)
    }

    /// The gates an improvement went through, in order.
    pub fn gate_runs(&self, id: ImprovementId) -> Result<Vec<GateRun>> {
        let mut stmt = self.conn.prepare(
            "SELECT g.id, g.gate, g.pass, g.auditor, g.execution_id, g.detail, g.at,
                    c.passed, c.total, b.passed, b.total
             FROM gate_runs g
             LEFT JOIN exam_runs c ON c.id = g.exam_run_id
             LEFT JOIN exam_runs b ON b.id = g.baseline_run_id
             WHERE g.improvement_id = ?1 ORDER BY g.id",
        )?;
        let rows = stmt.query_map([id.0], |r| Ok(gate_row(r)))?;
        rows.map(|r| r?).collect()
    }

    // ── SelfImprove.tla actions ─────────────────────────────────────────────────

    /// SelfPropose. Fantasy.tla MotivatedByReality: there is at least one motive; that each is
    /// a waking execution, and each piece of practice a recorded rehearsal, the types already say.
    pub fn propose(&self, p: &Proposal) -> Result<ImprovementId> {
        if p.title.trim().is_empty() {
            return Err(Error::Invalid("an improvement needs a title".into()));
        }
        if p.motivated_by.is_empty() {
            return Err(Error::Invalid(
                "an improvement needs at least one real execution that motivated it".into(),
            ));
        }
        let tx = self.write()?;
        let name = p.change.plank();
        let (text, base_commit, base_version) = match &p.change {
            Change::Rigging { text, .. } => (
                text.as_str(),
                None,
                latest(&tx, &name)?.map(|pl| pl.version),
            ),
            Change::Patch(patch) => (patch.diff(), Some(patch.base()), None),
        };
        tx.execute(
            "INSERT INTO improvements (layer, plank, title, change, base_commit, base_version, expected, author)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                p.change.layer().as_str(),
                name,
                p.title,
                text,
                base_commit,
                base_version,
                p.expected,
                p.author.as_str(),
            ],
        )?;
        let id = tx.last_insert_rowid();
        for w in &p.motivated_by {
            tx.execute(
                "INSERT OR IGNORE INTO improvement_motives (improvement_id, execution_id, seq) VALUES (?1, ?2, 0)",
                params![id, w.id().0],
            )?;
        }
        for e in &p.practice {
            tx.execute(
                "INSERT OR IGNORE INTO improvement_practice (improvement_id, execution_id) VALUES (?1, ?2)",
                params![id, e.execution().0],
            )?;
        }
        tx.commit()?;
        Ok(ImprovementId(id))
    }

    /// GateRun: the gate report becomes the improvement's gate evidence. Returns whether it
    /// passed. The auditor must be of another provider than the author.
    pub fn record_gates(&self, id: ImprovementId, report: &GateReport) -> Result<bool> {
        self.step(id, Step::Gate, |tx, imp, _| {
            report.belongs_to(id)?;
            let auditor = &report.auditor;
            if auditor.auditor.provider() == imp.author.provider() {
                return Err(Error::Invalid(format!(
                    "the auditor {} is of the author's provider ({})",
                    auditor.auditor,
                    imp.author.provider()
                )));
            }
            if matches!(imp.change, Change::Patch(_)) != report.candidate.is_some() {
                return Err(Error::Invalid(
                    "a patch is gated on its candidate commit, and only a patch".into(),
                ));
            }
            let mut runs = vec![insert_gate(
                tx,
                id,
                GateKind::Canary,
                true,
                None,
                json!({ "leaked": false }),
            )?];
            let exam = &report.exam;
            runs.push(insert_gate(
                tx,
                id,
                GateKind::Exam,
                exam.pass(),
                Some(GateExtra::Exam(exam.candidate_run, exam.baseline_run)),
                json!({ "candidate": exam.candidate, "baseline": exam.baseline }),
            )?);
            for c in &report.checks {
                runs.push(insert_gate(tx, id, c.kind(), c.pass(), None, c.detail())?);
            }
            runs.push(insert_gate(
                tx,
                id,
                GateKind::Auditor,
                auditor.approve,
                Some(GateExtra::Auditor(&auditor.auditor, auditor.execution)),
                json!({ "note": auditor.note }),
            )?);
            let pass = report.pass(imp.layer());
            let body = EventBody::Gated {
                pass,
                runs,
                candidate: report.candidate.clone(),
            };
            Ok((body, pass))
        })
    }

    /// GateRun (fail) and GateReject at once: an exam canary leaked into the candidate. The gate
    /// record says only that it leaked, never which item.
    pub fn quarantine(&self, id: ImprovementId, leak: &Leak) -> Result<()> {
        if leak.improvement != id {
            return Err(Error::Invalid(format!(
                "the leak was found in {}, not {id}",
                leak.improvement
            )));
        }
        let tx = self.write()?;
        let imp = load(&tx, id)?;
        let mode = hull_mode(&tx)?;
        check(imp.stage, imp.layer(), mode, Step::Gate)?;
        let run = insert_gate(
            &tx,
            id,
            GateKind::Canary,
            false,
            None,
            json!({ "leaked": true }),
        )?;
        let gated = EventBody::Gated {
            pass: false,
            runs: vec![run],
            candidate: None,
        };
        let failed = imp
            .stage
            .after(&gated)
            .ok_or_else(|| Error::Invalid("unreachable".into()))?;
        check(failed, imp.layer(), mode, Step::RejectFailed)?;
        insert_event(&tx, id, &gated)?;
        insert_event(
            &tx,
            id,
            &EventBody::Rejected {
                reason: RejectReason::Quarantined,
            },
        )?;
        tx.commit()?;
        Ok(())
    }

    /// GateReject.
    pub fn reject_failed(&self, id: ImprovementId) -> Result<()> {
        self.step(id, Step::RejectFailed, |_, _, _| {
            Ok((
                EventBody::Rejected {
                    reason: RejectReason::GateFailed,
                },
                (),
            ))
        })
    }

    /// Records that Theseus asks the sovereign `purpose` in `gate` (its petition is that
    /// execution's first call), creating `gate` in the same transaction: no gate exists without
    /// the improvement that owns it. One petition per purpose.
    pub fn record_petition(
        &self,
        id: ImprovementId,
        purpose: Purpose,
        gate: &NewExecution,
    ) -> Result<ExecutionId> {
        self.step(id, Step::Petition(purpose), |tx, imp, _| {
            if let Some(asked) = imp.petition(purpose) {
                return Err(Error::Invalid(format!(
                    "{id} already asked for {purpose} in {asked}"
                )));
            }
            let execution = Ledger::create_execution_in(tx, gate)?;
            Ok((EventBody::Petitioned { purpose, execution }, execution))
        })
    }

    /// HumanApprove or HumanReject, read from the sovereign's answer to the improvement's
    /// approval petition: `approve` approves, any other answer declines.
    pub fn decide(&self, id: ImprovementId, petition: PetitionId) -> Result<Stage> {
        self.step(id, Step::Decide, |_, imp, _| {
            let body = if self.sovereign_approved(imp, Purpose::Approval, petition)? {
                EventBody::Approved { petition }
            } else {
                EventBody::Declined { petition }
            };
            let next = imp
                .stage
                .after(&body)
                .ok_or_else(|| Error::Invalid("unreachable".into()))?;
            Ok((body, next))
        })
    }

    /// Apply: writes the next version of the plank and records the hull mode in force. A
    /// rigging change writes its text, and is refused if the plank moved since it was written or
    /// another change to it is still under watch. A patch records the commit the repository
    /// line landed on (`landed`).
    pub fn apply(&self, id: ImprovementId, landed: Option<&str>) -> Result<PlankRef> {
        self.step(id, Step::Apply, |tx, imp, mode| {
            let name = imp.plank();
            let version = match (&imp.change, landed) {
                (Change::Rigging { text, .. }, None) => {
                    let current = latest(tx, &name)?.map(|p| p.version);
                    if current != imp.base {
                        return Err(Refusal::Stale {
                            base: imp.base,
                            current,
                        }
                        .into());
                    }
                    if let Some(other) = under_watch(tx, &name, id)? {
                        return Err(Refusal::UnderWatch(other).into());
                    }
                    insert_plank(tx, &name, Layer::Rigging, Some(text), Some(id), None)?
                }
                (Change::Patch(p), Some(commit)) => {
                    insert_plank(tx, &name, p.layer(), Some(commit), Some(id), None)?
                }
                _ => {
                    return Err(Error::Invalid(
                        "a rigging change applies as its text, a patch as the commit it landed on"
                            .into(),
                    ));
                }
            };
            Ok((
                EventBody::Applied { mode, version },
                PlankRef { name, version },
            ))
        })
    }

    /// Regress: the watch saw real runs on the new plank do worse than on the old one.
    pub fn record_regression(
        &self,
        id: ImprovementId,
        post: Metrics,
        baseline: Metrics,
    ) -> Result<()> {
        self.step(id, Step::Regress, |_, _, _| {
            Ok((EventBody::Regressed { post, baseline }, ()))
        })
    }

    /// The watch ended without a regression.
    pub fn keep(&self, id: ImprovementId, post: Metrics, baseline: Metrics) -> Result<()> {
        self.step(id, Step::Keep, |_, _, _| {
            Ok((EventBody::Kept { post, baseline }, ()))
        })
    }

    /// SelfRollback (`by` Theseus: rigging and hull) or HumanRollback (`by` the sovereign, who
    /// approved the improvement's rollback petition: keel). A rollback is a new plank version:
    /// a rigging plank gets back the text it had before (or retires, if it was new), unless a
    /// later version already replaced it; a patch records the revert commit (`reverted`).
    pub fn roll_back(
        &self,
        id: ImprovementId,
        by: Roller,
        reverted: Option<&str>,
    ) -> Result<Option<PlankRef>> {
        let sovereign = matches!(by, Roller::Sovereign { .. });
        self.step(id, Step::RollBack { sovereign }, |tx, imp, _| {
            if let Roller::Sovereign { petition } = by
                && !self.sovereign_approved(imp, Purpose::Rollback, petition)?
            {
                return Err(Refusal::NotApproved(petition).into());
            }
            let Stage::Applied { version, .. } = imp.stage else {
                return Err(Error::Invalid(format!("{id} is not applied")));
            };
            let name = imp.plank();
            let restored = match (&imp.change, reverted) {
                (Change::Rigging { .. }, None) => {
                    if latest(tx, &name)?.map(|p| p.version) == Some(version) {
                        let text = match imp.base {
                            Some(b) => plank(tx, &name, b)?.and_then(|p| p.content),
                            None => None,
                        };
                        Some(insert_plank(tx, &name, Layer::Rigging, text.as_deref(), Some(id), imp.base)?)
                    } else {
                        None
                    }
                }
                (Change::Patch(p), Some(commit)) => {
                    Some(insert_plank(tx, &name, p.layer(), Some(commit), Some(id), None)?)
                }
                _ => {
                    return Err(Error::Invalid(
                        "a rigging rollback restores a text, a patch rollback records its revert commit".into(),
                    ));
                }
            };
            let body = EventBody::RolledBack {
                version: restored,
                by,
            };
            Ok((body, restored.map(|version| PlankRef { name, version })))
        })
    }

    /// HumanSetHullMode. Only a [`SovereignAct`] changes the mode. A petition counts only if
    /// Theseus opened it to ask for exactly this mode, the sovereign answered `approve`, and no
    /// earlier change cited it.
    pub fn set_hull_mode(&self, mode: HullMode, act: SovereignAct) -> Result<()> {
        let tx = self.write()?;
        if hull_mode(&tx)? == mode {
            return Err(Refusal::SameMode.into());
        }
        let (act, note) = match act {
            SovereignAct::Console(note) => ("console".to_owned(), note),
            SovereignAct::Petition(p) => {
                let petition = self.ledger.petition(p)?;
                let asked: Option<String> = tx
                    .query_row(
                        "SELECT mode FROM mode_requests WHERE execution_id = ?1",
                        [petition.execution.0],
                        |r| r.get(0),
                    )
                    .optional()?;
                let used: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM hull_modes WHERE act = ?1)",
                    [p.to_string()],
                    |r| r.get(0),
                )?;
                #[cfg(not(feature = "mutant-self-promote"))]
                let answered = approves(petition.answer.as_deref());
                #[cfg(feature = "mutant-self-promote")]
                let answered = true;
                if asked.as_deref() != Some(mode.as_str()) || used || !answered {
                    return Err(Refusal::NotApproved(p).into());
                }
                (p.to_string(), petition.question.en().to_owned())
            }
        };
        tx.execute(
            "INSERT INTO hull_modes (mode, act, note) VALUES (?1, ?2, ?3)",
            params![mode.as_str(), act, note],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The gate that asks the sovereign for `mode`: one still waiting for the answer, or else
    /// `gate`, created together with its request in one transaction, so that no gate asks for a
    /// mode without its request. Refused if `mode` is in force.
    pub fn request_mode(&self, gate: &NewExecution, mode: HullMode) -> Result<ExecutionId> {
        let tx = self.write()?;
        if hull_mode(&tx)? == mode {
            return Err(Refusal::SameMode.into());
        }
        let waiting = tx
            .query_row(
                "SELECT r.execution_id FROM mode_requests r
                   JOIN executions e ON e.id = r.execution_id
                 WHERE r.mode = ?1 AND e.status IN ('running', 'parked')
                   AND NOT EXISTS (SELECT 1 FROM petitions p
                                   WHERE p.execution_id = r.execution_id AND p.answer IS NOT NULL)
                 ORDER BY r.execution_id LIMIT 1",
                [mode.as_str()],
                |r| r.get(0).map(ExecutionId),
            )
            .optional()?;
        let execution = match waiting {
            Some(asking) => asking,
            None => {
                let execution = Ledger::create_execution_in(&tx, gate)?;
                tx.execute(
                    "INSERT INTO mode_requests (execution_id, mode) VALUES (?1, ?2)",
                    params![execution.0, mode.as_str()],
                )?;
                execution
            }
        };
        tx.commit()?;
        Ok(execution)
    }

    /// The first version of a rigging plank, as the ship was built. Seeding the same text again
    /// is a no-op; a plank that already has history cannot be reseeded.
    pub fn seed(&self, plank: &RiggingPlank, text: &str) -> Result<PlankRef> {
        let tx = self.write()?;
        let name = plank.to_string();
        match self::plank(&tx, &name, 1)? {
            Some(p) if p.improvement.is_none() && p.content.as_deref() == Some(text) => {
                return Ok(p.at_ref());
            }
            Some(_) => return Err(Error::Invalid(format!("{name} already has a history"))),
            None => {}
        }
        let version = insert_plank(&tx, &name, Layer::Rigging, Some(text), None, None)?;
        tx.commit()?;
        Ok(PlankRef { name, version })
    }

    // ── for the gate harness and the watch ──────────────────────────────────────

    /// One exam run and its sittings, in one transaction. The trigger refuses a sitting whose
    /// execution is not a gate execution (Fantasy.tla FantasyNeverGates).
    pub(crate) fn record_exam_run(
        &self,
        exam_set: &str,
        planks: &PlankSet,
        sittings: &[(String, ExecutionId, bool)],
    ) -> Result<(i64, ExamScore)> {
        let score = ExamScore {
            passed: sittings.iter().filter(|s| s.2).count() as u32,
            total: sittings.len() as u32,
        };
        let tx = self.write()?;
        tx.execute(
            "INSERT INTO exam_runs (exam_set, planks, passed, total) VALUES (?1, ?2, ?3, ?4)",
            params![
                exam_set,
                serde_json::to_string(planks)?,
                score.passed,
                score.total
            ],
        )?;
        let run = tx.last_insert_rowid();
        for (item, execution, passed) in sittings {
            tx.execute(
                "INSERT INTO exam_sittings (exam_run_id, item, execution_id, passed) VALUES (?1, ?2, ?3, ?4)",
                params![run, item, execution.0, passed],
            )?;
        }
        tx.commit()?;
        Ok((run, score))
    }

    /// The hull or keel plank version whose landed commit starts with `commit` (a `binary`
    /// plank is 12 hex digits).
    pub(crate) fn landed_at(&self, commit: &str) -> Result<Option<Plank>> {
        if commit.len() < 7 || !commit.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(None);
        }
        self.conn
            .query_row(
                &format!(
                    "SELECT {PLANK_COLUMNS} FROM planks WHERE layer <> 'rigging'
                       AND substr(content, 1, length(?1)) = ?1
                     ORDER BY at DESC LIMIT 1"
                ),
                [commit],
                |r| Ok(plank_row(r)),
            )
            .optional()?
            .transpose()
    }

    /// Finished real executions, but for those the sovereign stopped, whose plank set has `key` =
    /// `value`, oldest first or newest first. Reads the ledger's `executions` table directly: the
    /// ledger has no query by plank.
    pub(crate) fn finished_real_runs(
        &self,
        key: &str,
        value: &str,
        newest_first: bool,
        limit: usize,
    ) -> Result<Vec<ExecutionId>> {
        let order = if newest_first { "DESC" } else { "ASC" };
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id FROM executions
             WHERE origin = 'waking' AND status IN ('done', 'failed', 'diverged')
               AND json_extract(plank_set, ?1) = ?2
               AND json_extract(outcome, '$.error.name') IS NOT 'Stopped'
             ORDER BY id {order} LIMIT ?3"
        ))?;
        let path = format!("$.\"{key}\"");
        let ids = stmt
            .query_map(params![path, value, limit as i64], |r| {
                r.get(0).map(ExecutionId)
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    fn step<T>(
        &self,
        id: ImprovementId,
        step: Step,
        write: impl FnOnce(&Transaction<'_>, &Improvement, HullMode) -> Result<(EventBody, T)>,
    ) -> Result<T> {
        let tx = self.write()?;
        let imp = load(&tx, id)?;
        let mode = hull_mode(&tx)?;
        check(imp.stage, imp.layer(), mode, step)?;
        let (body, out) = write(&tx, &imp, mode)?;
        insert_event(&tx, id, &body)?;
        tx.commit()?;
        Ok(out)
    }

    /// Whether `petition` is the improvement's `purpose` petition and the sovereign answered
    /// it `approve`. Refused while it is unanswered, or if it is another petition.
    fn sovereign_approved(
        &self,
        imp: &Improvement,
        purpose: Purpose,
        petition: PetitionId,
    ) -> Result<bool> {
        let p = self.ledger.petition(petition)?;
        if imp.petition(purpose) != Some(p.execution) || p.answer.is_none() {
            return Err(Refusal::NotApproved(petition).into());
        }
        Ok(approves(p.answer.as_deref()))
    }
}

/// Whether the sovereign said yes.
pub(crate) fn approves(answer: Option<&str>) -> bool {
    matches!(answer.and_then(Verdict::said), Some((Verdict::Approved, _)))
}

fn hull_mode(conn: &Connection) -> Result<HullMode> {
    let mode: Option<String> = conn
        .query_row(
            "SELECT mode FROM hull_modes ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    mode.map_or(Ok(HullMode::Sovereign), |m| m.parse())
}

fn load(conn: &Connection, id: ImprovementId) -> Result<Improvement> {
    let row = conn
        .query_row(
            "SELECT layer, plank, title, change, base_commit, base_version, expected, author, at
             FROM improvements WHERE id = ?1",
            [id.0],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<u32>>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| Error::Invalid(format!("no {id}")))?;
    let (layer, name, title, text, base_commit, base, expected, author, proposed_at) = row;
    let layer: Layer = layer.parse()?;
    let change = match base_commit {
        None => Change::Rigging {
            plank: name.parse()?,
            text,
        },
        Some(commit) => Change::Patch(Patch::parse(&commit, &text)?),
    };
    if change.layer() != layer {
        return Err(Error::Invalid(format!(
            "{id}: recorded as {layer}, reads as {}",
            change.layer()
        )));
    }
    let motivated_by = conn
        .prepare(
            "SELECT execution_id, seq FROM improvement_motives WHERE improvement_id = ?1
             ORDER BY execution_id, seq",
        )?
        .query_map([id.0], |r| {
            let (e, seq): (i64, u32) = (r.get(0)?, r.get(1)?);
            Ok(if seq == 0 {
                Ref::Exec(ExecutionId(e))
            } else {
                Ref::Call(ExecutionId(e), seq)
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let practice = conn
        .prepare("SELECT execution_id FROM improvement_practice WHERE improvement_id = ?1 ORDER BY execution_id")?
        .query_map([id.0], |r| r.get(0).map(ExecutionId))?
        .collect::<rusqlite::Result<_>>()?;
    let events: Vec<Event> = conn
        .prepare("SELECT body, at FROM improvement_events WHERE improvement_id = ?1 ORDER BY id")?
        .query_map([id.0], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .map(|row| {
            let (body, at) = row?;
            Ok(Event {
                at,
                body: serde_json::from_str(&body)?,
            })
        })
        .collect::<Result<_>>()?;
    let mut stage = Stage::START;
    for e in &events {
        stage = stage
            .after(&e.body)
            .ok_or_else(|| Error::Invalid(format!("{id}: {:?} cannot follow {stage}", e.body)))?;
    }
    Ok(Improvement {
        id,
        title,
        change,
        base,
        expected,
        author: author.parse::<ModelRef>()?,
        motivated_by,
        practice,
        proposed_at,
        events,
        stage,
    })
}

fn insert_event(tx: &Transaction<'_>, id: ImprovementId, body: &EventBody) -> Result<()> {
    let json = serde_json::to_value(body)?;
    let kind = json["kind"].as_str().unwrap_or_default().to_owned();
    tx.execute(
        "INSERT INTO improvement_events (improvement_id, kind, body) VALUES (?1, ?2, ?3)",
        params![id.0, kind, json.to_string()],
    )?;
    Ok(())
}

enum GateExtra<'a> {
    Exam(i64, i64),
    Auditor(&'a ModelRef, Option<ExecutionId>),
}

fn insert_gate(
    tx: &Transaction<'_>,
    id: ImprovementId,
    gate: GateKind,
    pass: bool,
    extra: Option<GateExtra<'_>>,
    detail: Value,
) -> Result<i64> {
    let (exam, baseline, auditor, execution) = match extra {
        Some(GateExtra::Exam(c, b)) => (Some(c), Some(b), None, None),
        Some(GateExtra::Auditor(m, e)) => (None, None, Some(m.as_str()), e.map(|e| e.0)),
        None => (None, None, None, None),
    };
    tx.execute(
        "INSERT INTO gate_runs (improvement_id, gate, pass, exam_run_id, baseline_run_id, auditor, execution_id, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![id.0, gate.as_str(), pass, exam, baseline, auditor, execution, detail.to_string()],
    )?;
    Ok(tx.last_insert_rowid())
}

fn gate_row(r: &Row<'_>) -> Result<GateRun> {
    let score = |p: usize, t: usize| -> rusqlite::Result<Option<ExamScore>> {
        Ok(
            match (r.get::<_, Option<u32>>(p)?, r.get::<_, Option<u32>>(t)?) {
                (Some(passed), Some(total)) => Some(ExamScore { passed, total }),
                _ => None,
            },
        )
    };
    let exam = score(7, 8)?.zip(score(9, 10)?);
    Ok(GateRun {
        id: r.get(0)?,
        gate: r.get::<_, String>(1)?.parse()?,
        pass: r.get(2)?,
        auditor: r
            .get::<_, Option<String>>(3)?
            .map(|m| m.parse())
            .transpose()?,
        execution: r.get::<_, Option<i64>>(4)?.map(ExecutionId),
        detail: serde_json::from_str(&r.get::<_, String>(5)?)?,
        at: r.get(6)?,
        exam,
    })
}

const PLANK_COLUMNS: &str =
    "name, version, layer, content, content_hash, improvement_id, restores, at";

fn plank_row(r: &Row<'_>) -> Result<Plank> {
    Ok(Plank {
        name: r.get(0)?,
        version: r.get(1)?,
        layer: r.get::<_, String>(2)?.parse()?,
        content: r.get(3)?,
        content_hash: r.get(4)?,
        improvement: r.get::<_, Option<i64>>(5)?.map(ImprovementId),
        restores: r.get(6)?,
        at: r.get(7)?,
    })
}

fn plank(conn: &Connection, name: &str, version: u32) -> Result<Option<Plank>> {
    conn.query_row(
        &format!("SELECT {PLANK_COLUMNS} FROM planks WHERE name = ?1 AND version = ?2"),
        params![name, version],
        |r| Ok(plank_row(r)),
    )
    .optional()?
    .transpose()
}

fn latest(conn: &Connection, name: &str) -> Result<Option<Plank>> {
    conn.query_row(
        &format!(
            "SELECT {PLANK_COLUMNS} FROM planks WHERE name = ?1 ORDER BY version DESC LIMIT 1"
        ),
        [name],
        |r| Ok(plank_row(r)),
    )
    .optional()?
    .transpose()
}

fn insert_plank(
    tx: &Transaction<'_>,
    name: &str,
    layer: Layer,
    content: Option<&str>,
    improvement: Option<ImprovementId>,
    restores: Option<u32>,
) -> Result<u32> {
    let version = latest(tx, name)?.map_or(1, |p| p.version + 1);
    tx.execute(
        "INSERT INTO planks (name, version, layer, content, content_hash, improvement_id, restores)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            name,
            version,
            layer.as_str(),
            content,
            content.map(|c| content_hash(c.as_bytes())),
            improvement.map(|i| i.0),
            restores,
        ],
    )?;
    Ok(version)
}

/// Another applied change to the same plank whose watch has not ended.
fn under_watch(
    conn: &Connection,
    name: &str,
    except: ImprovementId,
) -> Result<Option<ImprovementId>> {
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM improvements WHERE plank = ?1 AND id <> ?2")?
        .query_map(params![name, except.0], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in ids {
        let imp = load(conn, ImprovementId(id))?;
        if matches!(
            imp.stage,
            Stage::Applied {
                health: Health::Watching | Health::Regressed,
                ..
            }
        ) {
            return Ok(Some(imp.id));
        }
    }
    Ok(None)
}
