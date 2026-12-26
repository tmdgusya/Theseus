//! The exam set: questions kept in the keel, sat only at the gate. Fantasy-tasks §6: the exam
//! speaks to the proposer in scalars only, and every question carries a canary string so that a
//! candidate that has seen it is caught.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use theseus_host::{Completion, Engine, Grant, Launch, RunOutcome};
use theseus_ledger::{ExecutionId, Ledger, Origin, PlankSet, content_hash, files};

use crate::model::{Change, Improvement, ImprovementId};
use crate::store::Store;
use crate::{Error, Result};

/// A canary shorter than this could turn up in a candidate by chance.
const MIN_CANARY: usize = 16;

/// One exam question. Its expected answer never leaves this module.
#[derive(Debug, Clone)]
pub struct ExamItem {
    id: String,
    canary: String,
    task: String,
    expect: Value,
}

impl ExamItem {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// What the examinee is asked to do: a script, or a prompt, as the examinee reads it.
    pub fn task(&self) -> &str {
        &self.task
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemFile {
    canary: String,
    task: String,
    expect: Value,
}

/// A score on the exam set: the only thing about the exam a caller learns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExamScore {
    pub passed: u32,
    pub total: u32,
}

impl fmt::Display for ExamScore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.passed, self.total)
    }
}

/// The exam gate's evidence: two exam runs, the candidate's and the baseline's (the planks in
/// force). Only [`ExamSet::sit`] makes one, so gate evidence is always exam runs.
#[derive(Debug, Clone, PartialEq)]
pub struct ExamVerdict {
    pub(crate) improvement: ImprovementId,
    pub(crate) candidate_run: i64,
    pub(crate) baseline_run: i64,
    pub candidate: ExamScore,
    pub baseline: ExamScore,
}

impl ExamVerdict {
    /// The candidate does no worse than the planks it would replace.
    pub fn pass(&self) -> bool {
        self.candidate.passed >= self.baseline.passed
    }
}

/// What a canary scan found.
#[derive(Debug, Clone)]
pub enum Scan {
    Clean(Clean),
    Leak(Leak),
}

/// No exam canary appears in the candidate. Needed to record its gates.
#[derive(Debug, Clone)]
pub struct Clean {
    pub(crate) improvement: ImprovementId,
}

/// An exam canary appears in the candidate. Which item leaked is for the sovereign only.
#[derive(Debug, Clone)]
pub struct Leak {
    pub(crate) improvement: ImprovementId,
    pub(crate) item: String,
}

/// The planks an exam is sat on: entries to stamp on its gate executions, the rigging texts in
/// force, and for a patch the candidate commit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExamPlanks {
    pub set: PlankSet,
    pub texts: BTreeMap<String, String>,
    pub commit: Option<String>,
}

impl ExamPlanks {
    /// The rigging planks in force.
    pub fn in_force(store: &Store) -> Result<ExamPlanks> {
        let mut planks = ExamPlanks::default();
        for p in store.active()? {
            planks
                .set
                .0
                .insert(p.name.clone(), format!("v{}", p.version));
            if let Some(text) = p.content {
                planks.texts.insert(p.name, text);
            }
        }
        Ok(planks)
    }

    /// These planks with `imp`'s candidate in place, stamped with its id.
    fn with(&self, imp: &Improvement, commit: Option<&str>) -> ExamPlanks {
        let mut planks = self.clone();
        match &imp.change {
            Change::Rigging { plank, text } => {
                planks.set.0.insert(plank.to_string(), imp.id.to_string());
                planks.texts.insert(plank.to_string(), text.clone());
            }
            Change::Patch(_) => planks.commit = commit.map(str::to_owned),
        }
        planks
    }
}

/// What sitting one item produced: the gate execution that did the work, and its answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub execution: ExecutionId,
    pub output: Value,
}

/// Whatever sits exam items: runs the task on the given planks in a gate execution of its own
/// (`origin = gate`) and returns that execution and its answer. Grading is not its job.
pub trait Examinee {
    fn sit(&mut self, item: &ExamItem, on: &ExamPlanks) -> Result<Answer>;
}

/// The exam set: `<dir>/*.json`, one item per file, its id the file name. A file holds
/// `{ "canary": "...", "task": "...", "expect": <answer> }`.
pub struct ExamSet {
    items: Vec<ExamItem>,
    hash: String,
}

impl ExamSet {
    pub fn load(dir: &Path) -> Result<ExamSet> {
        let mut paths: Vec<PathBuf> = fs::read_dir(dir)?
            .map(|e| e.map(|e| e.path()))
            .collect::<std::io::Result<_>>()?;
        paths.retain(|p| p.extension().is_some_and(|x| x == "json"));
        paths.sort();
        let mut items = Vec::new();
        let mut hashed = Vec::new();
        for path in paths {
            let id = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let bytes = files::read(&path)?;
            let file: ItemFile = serde_json::from_slice(&bytes)
                .map_err(|e| Error::Invalid(format!("exam item {id}: {e}")))?;
            if file.canary.trim().len() < MIN_CANARY {
                return Err(Error::Invalid(format!(
                    "exam item {id}: its canary must be at least {MIN_CANARY} characters"
                )));
            }
            hashed.extend_from_slice(id.as_bytes());
            hashed.push(0);
            hashed.extend_from_slice(&bytes);
            hashed.push(0);
            items.push(ExamItem {
                id,
                canary: file.canary.trim().to_owned(),
                task: file.task,
                expect: file.expect,
            });
        }
        if items.is_empty() {
            return Err(Error::Invalid(format!(
                "no exam items in {}",
                dir.display()
            )));
        }
        Ok(ExamSet {
            items,
            hash: content_hash(&hashed),
        })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The content hash of the set, as exam runs record it.
    pub fn hash(&self) -> &str {
        &self.hash
    }

    /// Whether any exam canary appears in `text`: for fantasy and procedure code, which is not
    /// an improvement. Yes or no, and nothing about which item.
    pub fn leaks(&self, text: &str) -> bool {
        self.items.iter().any(|i| text.contains(&i.canary))
    }

    /// Looks for any exam canary in the candidate: its title, expected effect and change.
    pub fn scan(&self, imp: &Improvement) -> Scan {
        let texts = [imp.title.as_str(), imp.expected.as_str(), imp.change.text()];
        match self
            .items
            .iter()
            .find(|i| texts.iter().any(|t| t.contains(&i.canary)))
        {
            Some(item) => Scan::Leak(Leak {
                improvement: imp.id,
                item: item.id.clone(),
            }),
            None => Scan::Clean(Clean {
                improvement: imp.id,
            }),
        }
    }

    /// Sits the whole set on the planks in force and again with the candidate in place, each
    /// item graded against its expected answer. Returns the two scores and nothing else.
    pub fn sit(
        &self,
        store: &Store,
        examinee: &mut dyn Examinee,
        imp: &Improvement,
        commit: Option<&str>,
    ) -> Result<ExamVerdict> {
        let baseline_planks = ExamPlanks::in_force(store)?;
        let candidate_planks = baseline_planks.with(imp, commit);
        let (baseline_run, baseline) = self.sit_once(store, examinee, &baseline_planks)?;
        let (candidate_run, candidate) = self.sit_once(store, examinee, &candidate_planks)?;
        Ok(ExamVerdict {
            improvement: imp.id,
            candidate_run,
            baseline_run,
            candidate,
            baseline,
        })
    }

    fn sit_once(
        &self,
        store: &Store,
        examinee: &mut dyn Examinee,
        on: &ExamPlanks,
    ) -> Result<(i64, ExamScore)> {
        let mut sittings = Vec::with_capacity(self.items.len());
        for item in &self.items {
            let answer = examinee.sit(item, on)?;
            let origin = store.ledger().execution(answer.execution)?.origin;
            if origin != Origin::Gate {
                return Err(Error::Invalid(format!(
                    "exam items are sat by gate executions; {} is {origin}",
                    answer.execution
                )));
            }
            sittings.push((
                item.id.clone(),
                answer.execution,
                answer.output == item.expect,
            ));
        }
        store.record_exam_run(&self.hash, &on.set, &sittings)
    }
}

/// The procedure planks among `texts`, declared ahead of a script that calls them.
pub fn procedures(texts: &BTreeMap<String, String>) -> String {
    texts
        .iter()
        .filter(|(name, _)| name.starts_with("procedure/"))
        .map(|(_, text)| format!("{text}\n"))
        .collect()
}

/// Sits script items: the task is a TypeScript script the host engine runs as a gate execution,
/// after the procedure planks; what it returns is its answer. `engine.grant` decides which host
/// functions the items may call (none by default).
pub struct ScriptExaminee {
    pub engine: Engine,
    /// Planks to stamp beside the exam's own (binary, model, role).
    pub base: PlankSet,
}

impl ScriptExaminee {
    pub fn open(ledger: &Path, base: PlankSet) -> Result<ScriptExaminee> {
        let mut engine = Engine::new(Ledger::open(ledger)?);
        engine.grant = Grant::only(std::iter::empty::<&str>());
        Ok(ScriptExaminee { engine, base })
    }
}

impl Examinee for ScriptExaminee {
    fn sit(&mut self, item: &ExamItem, on: &ExamPlanks) -> Result<Answer> {
        let mut planks = self.base.clone();
        planks.0.extend(on.set.0.clone());
        self.engine.planks = planks;
        let execution = self.engine.start(Launch {
            code: format!("{}{}", procedures(&on.texts), item.task),
            origin: Origin::Gate,
            role: "examinee".into(),
            model: None,
            run_id: None,
        })?;
        let output = match self.engine.run(execution)? {
            RunOutcome::Done {
                completion: Completion::Return(v),
                ..
            } => v,
            RunOutcome::Done {
                completion: Completion::Report(r),
                ..
            } => json!({ "report": r.status }),
            other => serde_json::to_value(&other)?,
        };
        Ok(Answer { execution, output })
    }
}
