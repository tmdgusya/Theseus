//! What an improvement is, and which steps `spec/SelfImprove.tla` allows it.
//!
//! An improvement's history is an append-only list of [`Event`]s. [`Stage`] is their fold:
//! [`Stage::after`] is the effect of each spec action, [`check`] its enabling condition. They are
//! kept apart on purpose: the fold records what happened, and only [`check`] decides what may.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use theseus_fantasy::{PracticeEvidence, Waking};
use theseus_lang::Lang;
use theseus_ledger::{ExecutionId, PetitionId, Ref};

use crate::Error;

/// The `as_str`/`FromStr`/serde string forms of a fieldless enum, from one table.
macro_rules! string_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
            ::serde::Serialize, ::serde::Deserialize,
        )]
        pub enum $name {
            $(#[serde(rename = $text)] $variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl ::std::str::FromStr for $name {
            type Err = $crate::Error;
            fn from_str(s: &str) -> ::std::result::Result<Self, $crate::Error> {
                match s {
                    $($text => Ok($name::$variant),)+
                    _ => Err($crate::Error::Invalid(format!(
                        concat!("unknown ", stringify!($name), " {:?}"), s
                    ))),
                }
            }
        }
    };
}

string_enum!(
    /// Which part of the ship a change replaces.
    Layer { Rigging = "rigging", Hull = "hull", Keel = "keel" }
);

string_enum!(
    /// How hull changes apply. Only the sovereign changes it ([`crate::SovereignAct`]).
    HullMode { Sovereign = "sovereign", Auto = "auto" }
);

string_enum!(
    /// Kinds of rigging plank.
    RiggingKind { Prompt = "prompt", HostApi = "host-api", Procedure = "procedure" }
);

string_enum!(
    /// What the sovereign is asked in an improvement's petition.
    Purpose { Approval = "approval", Rollback = "rollback", ReplaceExamItem = "replace_exam_item" }
);

impl Layer {
    /// SelfImprove.tla `NeedsSovereign`.
    pub fn needs_sovereign(self, mode: HullMode) -> bool {
        match self {
            #[cfg(not(feature = "mutant-keel-like-hull"))]
            Layer::Keel => true,
            #[cfg(feature = "mutant-keel-like-hull")]
            Layer::Keel => mode == HullMode::Sovereign,
            Layer::Hull => mode == HullMode::Sovereign,
            Layer::Rigging => false,
        }
    }
}

/// Repository paths whose change is a keel change: the Charter and philosophy, the specs, the
/// exam set, journal semantics, and this crate, which enforces Article 8. A patch touching any of
/// them is keel, whatever else it touches.
pub const KEEL_PATHS: [&str; 5] = [
    "spec/",
    "world/philosophy/",
    "keel/",
    "crates/theseus-improve/",
    "crates/theseus-ledger/src/schema",
];

/// The layer of a change to these repository paths: keel if any is under [`KEEL_PATHS`].
pub fn layer_of<'a>(paths: impl IntoIterator<Item = &'a str>) -> Layer {
    let keel = paths
        .into_iter()
        .any(|p| KEEL_PATHS.iter().any(|k| p.starts_with(k)));
    if keel { Layer::Keel } else { Layer::Hull }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ImprovementId(pub i64);

impl fmt::Display for ImprovementId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "imp/{}", self.0)
    }
}

/// A model named `provider/id`. Auditor independence compares providers.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ModelRef(String);

impl ModelRef {
    pub fn provider(&self) -> &str {
        self.0.split_once('/').map_or("", |(p, _)| p)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ModelRef {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self, Error> {
        match s.split_once('/') {
            Some((p, id)) if !p.is_empty() && !id.is_empty() => Ok(ModelRef(s.to_owned())),
            _ => Err(Error::Invalid(format!("a model is provider/id, not {s:?}"))),
        }
    }
}

impl TryFrom<String> for ModelRef {
    type Error = Error;
    fn try_from(s: String) -> Result<Self, Error> {
        s.parse()
    }
}

impl From<ModelRef> for String {
    fn from(m: ModelRef) -> String {
        m.0
    }
}

impl fmt::Display for ModelRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A rigging plank: `prompt/<role>`, `host-api/<function>`, `procedure/<name>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RiggingPlank {
    kind: RiggingKind,
    name: String,
}

impl RiggingPlank {
    pub fn kind(&self) -> RiggingKind {
        self.kind
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

impl FromStr for RiggingPlank {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self, Error> {
        let bad = || {
            Error::Invalid(format!(
                "not a rigging plank (prompt/.., host-api/.., procedure/..): {s:?}"
            ))
        };
        let (kind, name) = s.split_once('/').ok_or_else(bad)?;
        if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c == '"') {
            return Err(bad());
        }
        Ok(RiggingPlank {
            kind: kind.parse().map_err(|_| bad())?,
            name: name.to_owned(),
        })
    }
}

impl fmt::Display for RiggingPlank {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.kind, self.name)
    }
}

/// A unified diff against the Theseus repository line, written on commit `base`. Its layer
/// follows the paths it touches ([`KEEL_PATHS`]); the proposer cannot choose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    base: String,
    diff: String,
    paths: Vec<String>,
}

impl Patch {
    /// Reads the files a diff touches the way `git apply -p1` does: one leading component off
    /// `diff --git`, `---` and `+++` paths, whatever the prefix (`a/`, `i/`, none), and rename and
    /// copy lines as they are. Over-reading can only make a patch keel, never hull; the gate
    /// checks the commit's real paths as well.
    pub fn parse(base: &str, diff: &str) -> Result<Patch, Error> {
        let strip = |p: &str| -> Option<String> {
            let p = p.trim().trim_matches('"');
            (p != "/dev/null")
                .then(|| p.split_once('/').map(|(_, rest)| rest.to_owned()))
                .flatten()
                .filter(|rest| !rest.is_empty())
        };
        let mut paths: Vec<String> = Vec::new();
        for line in diff.lines() {
            if let Some(rest) = line.strip_prefix("diff --git ") {
                paths.extend(rest.split_whitespace().filter_map(strip));
            } else if let Some(p) = line
                .strip_prefix("--- ")
                .or_else(|| line.strip_prefix("+++ "))
            {
                paths.extend(strip(p.split('\t').next().unwrap_or(p)));
            } else if let Some(p) = ["rename from ", "rename to ", "copy from ", "copy to "]
                .iter()
                .find_map(|k| line.strip_prefix(k))
            {
                paths.push(p.trim().trim_matches('"').to_owned());
            }
        }
        paths.sort();
        paths.dedup();
        if paths.is_empty() {
            return Err(Error::Invalid("a patch names no file".into()));
        }
        if base.is_empty() || !base.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(Error::Invalid(format!("not a commit: {base:?}")));
        }
        Ok(Patch {
            base: base.to_owned(),
            diff: diff.to_owned(),
            paths,
        })
    }

    pub fn layer(&self) -> Layer {
        layer_of(self.paths.iter().map(String::as_str))
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn diff(&self) -> &str {
        &self.diff
    }

    pub fn paths(&self) -> &[String] {
        &self.paths
    }
}

/// What an improvement changes. The layer is a function of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The full new text of a rigging plank.
    Rigging { plank: RiggingPlank, text: String },
    /// Engine code, or a keel file, through the repository.
    Patch(Patch),
}

impl Change {
    pub fn layer(&self) -> Layer {
        match self {
            Change::Rigging { .. } => Layer::Rigging,
            Change::Patch(p) => p.layer(),
        }
    }

    /// The plank it replaces: the rigging plank's name, or `hull` / `keel` for the repository.
    pub fn plank(&self) -> String {
        match self {
            Change::Rigging { plank, .. } => plank.to_string(),
            Change::Patch(p) => p.layer().to_string(),
        }
    }

    /// The text a canary scan reads.
    pub fn text(&self) -> &str {
        match self {
            Change::Rigging { text, .. } => text,
            Change::Patch(p) => &p.diff,
        }
    }
}

/// What Theseus proposes. Fantasy.tla, in the types: the motive is real executions, never empty,
/// and only a [`Waking`] is one; practice evidence is what a rehearsal recorded, and only the
/// fantasy crate makes a [`PracticeEvidence`]; gate evidence comes later and only from exam runs.
///
/// An execution id is no practice evidence, and no motive:
///
/// ```compile_fail,E0308
/// fn practice(p: &mut theseus_improve::Proposal, run: theseus_ledger::ExecutionId) {
///     p.practice.push(run);
/// }
/// ```
///
/// ```compile_fail,E0308
/// fn motive(p: &mut theseus_improve::Proposal, run: theseus_ledger::ExecutionId) {
///     p.motivated_by.push(run);
/// }
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub title: String,
    pub change: Change,
    /// The effect it should have, in words.
    pub expected: String,
    /// The model that wrote the candidate.
    pub author: ModelRef,
    /// The real executions that motivated it. At least one.
    pub motivated_by: Vec<Waking>,
    /// What rehearsing it showed. May be empty.
    pub practice: Vec<PracticeEvidence>,
}

/// Success over a set of finished real executions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metrics {
    pub runs: u32,
    pub succeeded: u32,
}

impl Metrics {
    pub fn rate(self) -> Option<f64> {
        (self.runs > 0).then(|| f64::from(self.succeeded) / f64::from(self.runs))
    }
}

impl fmt::Display for Metrics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.succeeded, self.runs)
    }
}

/// Who rolled a change back. SelfImprove.tla: Theseus for rigging and hull, the sovereign for keel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Roller {
    Theseus,
    Sovereign { petition: PetitionId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    GateFailed,
    /// An exam canary appeared in the candidate.
    Quarantined,
}

/// One fact in an improvement's history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventBody {
    /// GateRun. `runs`: the `gate_runs` rows that are its evidence. `candidate`: the commit the
    /// checks ran on, for a patch.
    Gated {
        pass: bool,
        runs: Vec<i64>,
        candidate: Option<String>,
    },
    /// GateReject.
    Rejected { reason: RejectReason },
    /// The sovereign was asked (no spec variable changes).
    Petitioned {
        purpose: Purpose,
        execution: ExecutionId,
    },
    /// HumanApprove.
    Approved { petition: PetitionId },
    /// HumanReject.
    Declined { petition: PetitionId },
    /// Apply: the plank version it wrote, and the hull mode in force.
    Applied { mode: HullMode, version: u32 },
    /// Regress.
    Regressed { post: Metrics, baseline: Metrics },
    /// The watch ended without a regression (no spec variable changes).
    Kept { post: Metrics, baseline: Metrics },
    /// SelfRollback / HumanRollback. `version`: the plank version that puts the previous one back;
    /// `None` when a later change had already replaced the plank.
    RolledBack { version: Option<u32>, by: Roller },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub at: String,
    pub body: EventBody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gates {
    Pending,
    Failed,
    Passed { approval: Option<PetitionId> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    GateFailed,
    Quarantined,
    Declined(PetitionId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    /// Applied, and the watch has not ended.
    Watching,
    /// The watch ended without a regression.
    Kept,
    Regressed,
}

/// Where an improvement stands: the fold of its events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Proposed(Gates),
    Rejected(Rejection),
    Applied {
        version: u32,
        mode: HullMode,
        health: Health,
    },
    RolledBack {
        version: u32,
        restored: Option<u32>,
        by: Roller,
    },
}

impl Stage {
    pub const START: Stage = Stage::Proposed(Gates::Pending);

    /// The effect of one event, or `None` if the event cannot follow this stage at all.
    pub fn after(self, e: &EventBody) -> Option<Stage> {
        use EventBody as E;
        Some(match (self, e) {
            (s, E::Petitioned { .. }) => s,
            (Stage::Proposed(_), E::Gated { pass: true, .. }) => {
                Stage::Proposed(Gates::Passed { approval: None })
            }
            (Stage::Proposed(_), E::Gated { pass: false, .. }) => Stage::Proposed(Gates::Failed),
            (Stage::Proposed(_), E::Rejected { reason }) => Stage::Rejected(match reason {
                RejectReason::GateFailed => Rejection::GateFailed,
                RejectReason::Quarantined => Rejection::Quarantined,
            }),
            (Stage::Proposed(Gates::Passed { .. }), E::Approved { petition }) => {
                Stage::Proposed(Gates::Passed {
                    approval: Some(*petition),
                })
            }
            (Stage::Proposed(_), E::Declined { petition }) => {
                Stage::Rejected(Rejection::Declined(*petition))
            }
            (Stage::Proposed(_), E::Applied { mode, version }) => Stage::Applied {
                version: *version,
                mode: *mode,
                health: Health::Watching,
            },
            (Stage::Applied { version, mode, .. }, E::Regressed { .. }) => Stage::Applied {
                version,
                mode,
                health: Health::Regressed,
            },
            (
                Stage::Applied {
                    version,
                    mode,
                    health: Health::Watching,
                },
                E::Kept { .. },
            ) => Stage::Applied {
                version,
                mode,
                health: Health::Kept,
            },
            (
                Stage::Applied { version, .. },
                E::RolledBack {
                    version: restored,
                    by,
                },
            ) => Stage::RolledBack {
                version,
                restored: *restored,
                by: *by,
            },
            _ => return None,
        })
    }

    /// Finished changes never come back (SelfImprove.tla ChangesAppendOnly).
    pub fn is_final(self) -> bool {
        matches!(self, Stage::Rejected(_) | Stage::RolledBack { .. })
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.said(Lang::En))
    }
}

impl Stage {
    /// In the user's language.
    pub fn said(&self, lang: Lang) -> String {
        let t = &lang.lineage;
        match self {
            Stage::Proposed(Gates::Pending) => t.gates_pending.into(),
            Stage::Proposed(Gates::Failed) => t.gates_failed.into(),
            Stage::Proposed(Gates::Passed { approval: None }) => t.gates_passed.into(),
            Stage::Proposed(Gates::Passed { approval: Some(p) }) => t.gates_approved(p),
            Stage::Rejected(Rejection::GateFailed) => t.at_gate.into(),
            Stage::Rejected(Rejection::Quarantined) => t.quarantined.into(),
            Stage::Rejected(Rejection::Declined(p)) => t.declined(p),
            Stage::Applied {
                version,
                mode,
                health,
            } => {
                let health = match health {
                    Health::Watching => t.watching,
                    Health::Kept => t.kept,
                    Health::Regressed => t.unwell,
                };
                t.applied(version, mode, &health)
            }
            Stage::RolledBack {
                version,
                restored,
                by,
            } => {
                let mut out = t.rolled_back(version);
                if let Some(r) = restored {
                    out.push_str(&t.to(r));
                }
                match by {
                    Roller::Theseus => out.push_str(t.by_itself),
                    Roller::Sovereign { petition } => out.push_str(&t.by_you(petition)),
                }
                out
            }
        }
    }
}

/// A step Theseus or the sovereign asks for: the SelfImprove.tla actions that act on one change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Gate,
    RejectFailed,
    Petition(Purpose),
    /// HumanApprove or HumanReject.
    Decide,
    Apply,
    Regress,
    Keep,
    /// SelfRollback (`sovereign: false`) or HumanRollback.
    RollBack {
        sovereign: bool,
    },
}

/// Why a step was refused. The spec does not enable it now, or the plank moved under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The improvement is not at a stage that allows the step.
    Stage { step: Step, stage: Stage },
    /// Keel, or hull in sovereign mode, without the sovereign's approval.
    NeedsSovereign,
    /// The sovereign is asked only about keel changes, and hull changes in sovereign mode.
    NoSovereignNeeded,
    /// Theseus rolls back rigging and hull; only the sovereign rolls back keel.
    WrongRoller,
    /// The rigging plank changed since the improvement was written.
    Stale {
        base: Option<u32>,
        current: Option<u32>,
    },
    /// Another improvement on the same plank is still under watch.
    UnderWatch(ImprovementId),
    /// The repository line moved since the patch was written on `base`.
    LineMoved { base: String, head: String },
    /// The petition is unanswered, did not approve, or asked something else.
    NotApproved(PetitionId),
    /// The hull mode is already that.
    SameMode,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Stage { step, stage } => write!(f, "{step:?} is not allowed: {stage}"),
            Refusal::NeedsSovereign => f.write_str("the sovereign has not approved it"),
            Refusal::NoSovereignNeeded => f.write_str("this change does not go to the sovereign"),
            Refusal::WrongRoller => f.write_str(
                "Theseus rolls back rigging and hull; only the sovereign rolls back keel",
            ),
            Refusal::Stale { base, current } => write!(
                f,
                "the plank moved since the change was written (base {base:?}, now {current:?})"
            ),
            Refusal::UnderWatch(id) => write!(f, "{id} on the same plank is still under watch"),
            Refusal::LineMoved { base, head } => {
                write!(
                    f,
                    "the line moved since the patch was written on {base}; it is at {head}"
                )
            }
            Refusal::NotApproved(p) => write!(f, "{p} did not approve this"),
            Refusal::SameMode => f.write_str("the hull mode is already that"),
        }
    }
}

/// SelfImprove.tla: the enabling condition of `step` on a change at `stage` in `layer`, under
/// `mode`. The one place that decides what may happen.
pub fn check(stage: Stage, layer: Layer, mode: HullMode, step: Step) -> Result<(), Refusal> {
    let refuse = || Err(Refusal::Stage { step, stage });
    let sovereign_decides = |approval: Option<PetitionId>| {
        if !layer.needs_sovereign(mode) {
            Err(Refusal::NoSovereignNeeded)
        } else if approval.is_some() {
            Err(Refusal::Stage { step, stage })
        } else {
            Ok(())
        }
    };
    match (step, stage) {
        (Step::Gate, Stage::Proposed(Gates::Pending)) => Ok(()),
        (Step::RejectFailed, Stage::Proposed(Gates::Failed)) => Ok(()),
        (
            Step::Decide | Step::Petition(Purpose::Approval),
            Stage::Proposed(Gates::Passed { approval }),
        ) => sovereign_decides(approval),
        (Step::Apply, Stage::Proposed(gates)) => {
            let approval = match gates {
                Gates::Passed { approval } => approval,
                #[cfg(feature = "mutant-skip-gates")]
                Gates::Pending | Gates::Failed => None,
                #[cfg(not(feature = "mutant-skip-gates"))]
                Gates::Pending | Gates::Failed => return refuse(),
            };
            if layer.needs_sovereign(mode) && approval.is_none() {
                Err(Refusal::NeedsSovereign)
            } else {
                Ok(())
            }
        }
        (
            Step::Regress,
            Stage::Applied {
                health: Health::Watching | Health::Kept,
                ..
            },
        ) => Ok(()),
        (
            Step::Keep,
            Stage::Applied {
                health: Health::Watching,
                ..
            },
        ) => Ok(()),
        (
            Step::RollBack { .. } | Step::Petition(Purpose::Rollback),
            Stage::Applied {
                health: Health::Regressed,
                ..
            },
        ) => {
            let by_sovereign = match step {
                Step::RollBack { sovereign } => sovereign,
                _ => true,
            };
            if by_sovereign == (layer == Layer::Keel) {
                Ok(())
            } else {
                Err(Refusal::WrongRoller)
            }
        }
        (Step::Petition(Purpose::ReplaceExamItem), Stage::Rejected(Rejection::Quarantined)) => {
            Ok(())
        }
        _ => refuse(),
    }
}

/// An improvement as recorded: what was proposed, and everything that happened to it since.
#[derive(Debug, Clone, PartialEq)]
pub struct Improvement {
    pub id: ImprovementId,
    pub title: String,
    pub change: Change,
    /// For a rigging change, the plank version its text replaces (`None`: a new plank).
    pub base: Option<u32>,
    pub expected: String,
    pub author: ModelRef,
    /// Never empty; every ref points into a waking execution.
    pub motivated_by: Vec<Ref>,
    /// Dream executions only.
    pub practice: Vec<ExecutionId>,
    pub proposed_at: String,
    pub events: Vec<Event>,
    pub stage: Stage,
}

impl Improvement {
    pub fn layer(&self) -> Layer {
        self.change.layer()
    }

    pub fn plank(&self) -> String {
        self.change.plank()
    }

    /// The petition in which the sovereign approved the change, if one did.
    pub fn approval(&self) -> Option<PetitionId> {
        self.events.iter().find_map(|e| match e.body {
            EventBody::Approved { petition } => Some(petition),
            _ => None,
        })
    }

    /// The execution that asks the sovereign `purpose`, if Theseus asked.
    pub fn petition(&self, purpose: Purpose) -> Option<ExecutionId> {
        self.events.iter().find_map(|e| match e.body {
            EventBody::Petitioned {
                purpose: p,
                execution,
            } if p == purpose => Some(execution),
            _ => None,
        })
    }

    /// The gate evidence: the `gate_runs` rows of the gate verdict, and the commit they ran on.
    pub fn gate_runs(&self) -> Option<(&[i64], Option<&str>)> {
        self.events.iter().find_map(|e| match &e.body {
            EventBody::Gated {
                runs, candidate, ..
            } => Some((runs.as_slice(), candidate.as_deref())),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_touching_any_keel_path_is_keel() {
        let diff = |path: &str| format!("--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-a\n+b\n");
        let hull = Patch::parse("abc123", &diff("crates/theseus-host/src/lib.rs")).unwrap();
        assert_eq!(hull.layer(), Layer::Hull);
        for keel in [
            "spec/SelfImprove.tla",
            "world/philosophy/charter.md",
            "keel/exam/a.json",
            "crates/theseus-improve/src/model.rs",
        ] {
            let both = format!("{}{}", diff("crates/theseus-host/src/lib.rs"), diff(keel));
            assert_eq!(
                Patch::parse("abc123", &both).unwrap().layer(),
                Layer::Keel,
                "{keel}"
            );
        }
    }

    #[test]
    fn any_diff_prefix_reads_as_git_apply_reads_it() {
        // `diff.mnemonicPrefix` writes i/ and w/; `diff.noprefix` writes none.
        let mnemonic = "diff --git i/spec/X.tla w/spec/X.tla\n--- i/spec/X.tla\n+++ w/spec/X.tla\n@@ -1 +1 @@\n-a\n+b\n";
        assert_eq!(Patch::parse("abc", mnemonic).unwrap().layer(), Layer::Keel);
        // A binary hunk has only its `diff --git` header.
        let binary = "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-a\n+b\ndiff --git a/keel/exam/q.bin b/keel/exam/q.bin\nGIT binary patch\nliteral 1\nIcmZ?d00001\n";
        assert_eq!(Patch::parse("abc", binary).unwrap().layer(), Layer::Keel);
        let renamed = "diff --git a/x b/y\nsimilarity index 100%\nrename from crates/x.rs\nrename to spec/y.tla\n";
        assert_eq!(Patch::parse("abc", renamed).unwrap().layer(), Layer::Keel);
    }

    #[test]
    fn a_new_file_counts_by_its_new_path() {
        let p = Patch::parse(
            "abc",
            "--- /dev/null\n+++ b/spec/New.tla\n@@ -0,0 +1 @@\n+x\n",
        )
        .unwrap();
        assert_eq!(p.paths(), ["spec/New.tla"]);
        assert_eq!(p.layer(), Layer::Keel);
    }

    #[test]
    fn rigging_planks_name_their_kind() {
        let p: RiggingPlank = "procedure/slug".parse().unwrap();
        assert_eq!((p.kind(), p.name()), (RiggingKind::Procedure, "slug"));
        assert!("engine/core".parse::<RiggingPlank>().is_err());
        assert!("prompt/".parse::<RiggingPlank>().is_err());
    }

    #[test]
    fn models_need_a_provider() {
        let m: ModelRef = "anthropic/claude".parse().unwrap();
        assert_eq!(m.provider(), "anthropic");
        assert!("claude".parse::<ModelRef>().is_err());
    }
}
