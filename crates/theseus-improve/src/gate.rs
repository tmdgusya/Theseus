//! The gates between a proposal and its apply (architecture: self-improvement §2.3).

use std::path::Path;
use std::process::Output;
use std::time::Instant;

use serde_json::{Value, json};
use theseus_ledger::ExecutionId;
use theseus_shield::Shield;

use crate::exam::{Clean, ExamScore, ExamVerdict};
use crate::model::{ImprovementId, Layer, ModelRef};
use crate::{Error, Result};

string_enum!(
    /// One gate. Sovereign approval is not a gate here: it is a step of its own.
    GateKind { Canary = "canary", Exam = "exam", Tests = "tests", Tlc = "tlc", Auditor = "auditor" }
);

impl GateKind {
    /// The gates a layer must pass.
    pub fn required(layer: Layer) -> &'static [GateKind] {
        match layer {
            Layer::Rigging => &[GateKind::Canary, GateKind::Exam, GateKind::Auditor],
            Layer::Hull | Layer::Keel => &[
                GateKind::Canary,
                GateKind::Exam,
                GateKind::Tests,
                GateKind::Tlc,
                GateKind::Auditor,
            ],
        }
    }
}

/// A command a gate runs in the candidate's worktree, with a temp dir of its own. A relative
/// program path is taken from the worktree too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub program: String,
    pub args: Vec<String>,
}

impl Command {
    pub fn new(program: &str, args: &[&str]) -> Command {
        Command {
            program: program.to_owned(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
        }
    }

    /// The tests gate: `cargo test --workspace`.
    pub fn cargo_test() -> Command {
        Command::new("cargo", &["test", "--workspace"])
    }

    /// The TLC gate: `spec/check.sh` model-checks every spec.
    pub fn tlc() -> Command {
        Command::new("spec/check.sh", &[])
    }
}

/// What a command gate saw. Only running the command makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRun {
    kind: GateKind,
    command: String,
    code: Option<i32>,
    millis: u64,
    /// The end of its output, to say why it failed.
    tail: String,
}

impl CheckRun {
    pub fn tests(command: &Command, dir: &Path) -> CheckRun {
        run(GateKind::Tests, command, dir)
    }

    pub fn tlc(command: &Command, dir: &Path) -> CheckRun {
        run(GateKind::Tlc, command, dir)
    }

    pub fn kind(&self) -> GateKind {
        self.kind
    }

    pub fn pass(&self) -> bool {
        self.code == Some(0)
    }

    pub(crate) fn detail(&self) -> Value {
        json!({ "command": self.command, "code": self.code, "millis": self.millis, "tail": self.tail })
    }
}

fn run(kind: GateKind, command: &Command, dir: &Path) -> CheckRun {
    let program = if command.program.contains('/') && Path::new(&command.program).is_relative() {
        dir.join(&command.program)
    } else {
        command.program.clone().into()
    };
    let start = Instant::now();
    let (code, tail) = match output(&program, &command.args, dir) {
        Ok(o) => {
            let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&o.stderr));
            let cut = text.len().saturating_sub(2000);
            let cut = (cut..=text.len())
                .find(|&i| text.is_char_boundary(i))
                .unwrap_or(text.len());
            (o.status.code(), text[cut..].to_owned())
        }
        Err(e) => (None, format!("could not run {}: {e}", program.display())),
    };
    CheckRun {
        kind,
        command: std::iter::once(command.program.as_str())
            .chain(command.args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" "),
        code,
        millis: start.elapsed().as_millis() as u64,
        tail,
    }
}

/// Runs `program` in `dir` with a temp dir of its own, removed after, so nothing else running on
/// the machine shares its scratch files. A JVM ignores TMPDIR and is told through
/// JAVA_TOOL_OPTIONS: TLC copies each standard module it parses to `java.io.tmpdir/<Name>.tla`
/// and deletes it when it exits, so two TLCs sharing /tmp break each other's parse.
fn output(program: &Path, args: &[String], dir: &Path) -> std::io::Result<Output> {
    let tmp = tempfile::Builder::new().prefix("theseus-gate-").tempdir()?;
    let mut java = std::env::var_os("JAVA_TOOL_OPTIONS").unwrap_or_default();
    java.push(" -Djava.io.tmpdir=");
    java.push(tmp.path());
    // a crew wrote what is tried here
    Shield::ours()
        .check(program, dir)
        .args(args)
        .env("TMPDIR", tmp.path())
        .env("JAVA_TOOL_OPTIONS", java)
        .output()
}

/// The Auditor's verdict: a model of another provider than the author reviewed the candidate
/// (Charter Article 4). `execution` is the review run, when it ran in the ledger.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditorVerdict {
    pub auditor: ModelRef,
    pub approve: bool,
    pub note: String,
    pub execution: Option<ExecutionId>,
}

/// Everything the gates saw of one candidate. It needs a clean canary scan and an exam verdict,
/// which only [`crate::ExamSet`] makes: no other evidence can stand in for the exam.
#[derive(Debug, Clone)]
pub struct GateReport {
    pub canary: Clean,
    pub exam: ExamVerdict,
    /// The tests and TLC gates, for hull and keel.
    pub checks: Vec<CheckRun>,
    pub auditor: AuditorVerdict,
    /// The commit the checks ran on, for a patch.
    pub candidate: Option<String>,
}

impl GateReport {
    /// The gates `layer` requires that this report does not pass. A missing check fails.
    pub fn failed(&self, layer: Layer) -> Vec<GateKind> {
        let passed = |k: GateKind| match k {
            GateKind::Canary => true,
            GateKind::Exam => self.exam.pass(),
            GateKind::Auditor => self.auditor.approve,
            GateKind::Tests | GateKind::Tlc => {
                let mut runs = self.checks.iter().filter(|c| c.kind == k).peekable();
                runs.peek().is_some() && runs.all(CheckRun::pass)
            }
        };
        GateKind::required(layer)
            .iter()
            .copied()
            .filter(|&k| !passed(k))
            .collect()
    }

    pub fn pass(&self, layer: Layer) -> bool {
        self.failed(layer).is_empty()
    }

    pub(crate) fn belongs_to(&self, id: ImprovementId) -> Result<()> {
        if self.canary.improvement != id || self.exam.improvement != id {
            return Err(Error::Invalid(format!("the gate report is not {id}'s")));
        }
        Ok(())
    }
}

/// One gate an improvement went through, as recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct GateRun {
    pub id: i64,
    pub gate: GateKind,
    pub pass: bool,
    /// The exam gate: the candidate's score and the baseline's.
    pub exam: Option<(ExamScore, ExamScore)>,
    pub auditor: Option<ModelRef>,
    pub execution: Option<ExecutionId>,
    /// Scalars only: scores, exit codes, the auditor's note.
    pub detail: Value,
    pub at: String,
}
