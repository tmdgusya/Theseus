//! The records of fantasy-tasks.md §3: what a fantasy poses, what grades it, and how it fared.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_ledger::{ExecutionId, Ref, Seq, content_hash};

/// `as_str`, `FromStr` and the serde string form of a fieldless enum, from one table.
macro_rules! string_enum {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $($(#[$vdoc])* #[serde(rename = $text)] $variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = String;
            fn from_str(s: &str) -> Result<Self, String> {
                match s {
                    $($text => Ok($name::$variant),)+
                    _ => Err(format!(concat!("unknown ", stringify!($name), " {:?}"), s)),
                }
            }
        }
    };
}

string_enum!(
    /// Where a fantasy comes from (§2), ordered from easiest to judge mechanically.
    Kind {
        JournalPerturb = "journal_perturb",
        SpecCex = "spec_cex",
        ProcBoundary = "proc_boundary",
        PlankDiff = "plank_diff",
        NextTask = "next_task",
    }
);

string_enum!(
    /// How mechanically a fantasy can be judged: M0 needs nothing but the records.
    MechLevel { M0 = "M0", M1 = "M1", M2 = "M2" }
);

impl Kind {
    pub fn mech_level(self) -> MechLevel {
        match self {
            Kind::JournalPerturb | Kind::SpecCex => MechLevel::M0,
            Kind::ProcBoundary | Kind::PlankDiff => MechLevel::M1,
            Kind::NextTask => MechLevel::M2,
        }
    }
}

string_enum!(OracleKind {
    Test = "test",
    Tlc = "tlc",
    JournalInvariant = "journal_invariant",
    Diff = "diff",
    Query = "query",
});

string_enum!(
    /// `born → admitted → retired`, or `born → rejected` (stillborn, kept). Nothing else.
    Status {
        Born = "born",
        Admitted = "admitted",
        Rejected = "rejected",
        Retired = "retired",
    }
);

string_enum!(
    /// Why an admitted fantasy stopped being practiced (§5).
    RetireReason {
        /// Every candidate keeps solving it: it no longer separates them.
        Saturated = "saturated",
        /// Its anchor or seed plank was deprecated; a rebuilt task follows via `superseded_by`.
        Stale = "stale",
        /// Its anchor is gone: a broken Thread, reported as such.
        Orphaned = "orphaned",
    }
);

string_enum!(Verdict { Pass = "pass", Fail = "fail" });

impl From<bool> for Verdict {
    fn from(pass: bool) -> Verdict {
        if pass { Verdict::Pass } else { Verdict::Fail }
    }
}

string_enum!(
    /// The admit checks of §4 this crate runs.
    CheckName {
        Regenerates = "regenerates_identically",
        Discriminates = "discriminates",
        DifficultyBand = "difficulty_band",
        EffectIsolation = "effect_isolation",
    }
);

string_enum!(
    /// What an admission run was for.
    RunRole {
        Reference = "reference",
        Empty = "empty",
        Identity = "identity",
        Solver = "solver",
    }
);

/// A fantasy's identity: the hash of what it poses and what grades it (§3 `id`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FantasyId(pub(crate) String);

impl FantasyId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FantasyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fantasy/{}", self.0)
    }
}

impl FromStr for FantasyId {
    type Err = String;
    /// `fantasy/<sha256 hex>` or the bare hex.
    fn from_str(s: &str) -> Result<Self, String> {
        let hex = s.strip_prefix("fantasy/").unwrap_or(s);
        if hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            Ok(FantasyId(hex.to_owned()))
        } else {
            Err(format!("not a fantasy id: {s:?}"))
        }
    }
}

/// The real call a fantasy is anchored to. Its execution must be `waking` (AnchorIsReal).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Anchor {
    pub execution: ExecutionId,
    pub seq: Seq,
}

impl fmt::Display for Anchor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Ref::Call(self.execution, self.seq).fmt(f)
    }
}

/// What a generator makes: everything a fantasy holds when it is born.
#[derive(Debug, Clone, PartialEq)]
pub struct Birth {
    pub id: FantasyId,
    /// The dream that made it.
    pub dream_id: String,
    /// The generator's own execution, for generators that run as scripts. `None`: a built-in
    /// generator, identified by `generator_hash` and reproducible from the records alone.
    pub gen_execution_id: Option<ExecutionId>,
    pub kind: Kind,
    pub anchor: Anchor,
    /// The input snapshot: the Canon commit and the newest execution the dream could see.
    pub canon_commit: Option<String>,
    pub ledger_seq_hi: i64,
    pub generator_hash: String,
    pub seed: u32,
    pub fixture_ref: Value,
    pub oracle_kind: OracleKind,
    pub oracle_hash: String,
}

impl Birth {
    /// The id its content hashes to. Provenance (dream, snapshot, generator, seed) is left out:
    /// the same task born in two dreams is one fantasy.
    pub fn content_id(&self) -> FantasyId {
        let content = serde_json::json!({
            "kind": self.kind,
            "mech_level": self.kind.mech_level(),
            "anchor": self.anchor,
            "fixture_ref": self.fixture_ref,
            "oracle_kind": self.oracle_kind,
            "oracle_hash": self.oracle_hash,
        });
        FantasyId(content_hash(canonical(&content).as_bytes()))
    }
}

/// A fantasy as the ledger holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct FantasyRecord {
    pub birth: Birth,
    pub status: Status,
    /// The reference solution's run, from admission.
    pub reference_exec: Option<ExecutionId>,
    /// Present once the fantasy left `born`.
    pub admit_checks: Option<Vec<AdmitCheck>>,
    pub retired_reason: Option<RetireReason>,
    pub superseded_by: Option<FantasyId>,
}

impl FantasyRecord {
    pub fn id(&self) -> &FantasyId {
        &self.birth.id
    }

    pub fn check(&self, name: CheckName) -> Option<&AdmitCheck> {
        self.admit_checks.as_ref()?.iter().find(|c| c.name == name)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdmitCheck {
    pub name: CheckName,
    pub result: Verdict,
    pub detail: String,
    /// The dream executions the check ran, each with the oracle's verdict on it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<CheckRun>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckRun {
    #[serde(rename = "as")]
    pub role: RunRole,
    pub execution: ExecutionId,
    pub verdict: Verdict,
}

/// The oracle's verdict on one execution, with its reason in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgement {
    pub verdict: Verdict,
    pub reason: String,
}

/// JSON with object keys sorted at every depth, whatever serde_json's map order.
pub(crate) fn canonical(v: &Value) -> String {
    fn sort(v: &Value) -> Value {
        match v {
            Value::Object(m) => {
                let sorted: std::collections::BTreeMap<_, _> =
                    m.iter().map(|(k, v)| (k.clone(), sort(v))).collect();
                Value::Object(sorted.into_iter().collect())
            }
            Value::Array(a) => Value::Array(a.iter().map(sort).collect()),
            v => v.clone(),
        }
    }
    sort(v).to_string()
}
