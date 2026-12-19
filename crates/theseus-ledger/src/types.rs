use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

macro_rules! id_type {
    ($name:ident, $prefix:literal) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub i64);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!($prefix, "/{}"), self.0)
            }
        }
    };
}

id_type!(ExecutionId, "exec");
id_type!(PetitionId, "petition");
id_type!(EntryId, "log");
id_type!(TaskId, "task");
id_type!(RunId, "run");
id_type!(ProposalId, "proposal");

/// Position of a host call within one execution. The first call is 1.
pub type Seq = u32;

/// Generates the `as_str`/`FromStr`/serde string forms of a fieldless enum from one table.
macro_rules! string_enum {
    ($name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

// Where an execution came from. Stamped by the engine when the execution is created; no host
// call can write it, and a trigger keeps it from changing.
string_enum!(Origin { Waking = "waking", Dream = "dream", Gate = "gate" });

// Effect grade of a host call: what replay may do when a call has an intent but no outcome.
string_enum!(Grade { Pure = "pure", Safe = "safe", Once = "once", Park = "park" });

string_enum!(JournalState { Intent = "intent", Done = "done" });

// `Running` also covers "down": a crashed or answered execution waiting for `resume`.
string_enum!(Status {
    Running = "running",
    Parked = "parked",
    Done = "done",
    Failed = "failed",
    Diverged = "diverged",
});

// A Task's state. `proposed`: registered by a script, not yet taken up. `active`: a run serves it.
// The rest mirror the report that ended the run serving it.
string_enum!(TaskStatus {
    Proposed = "proposed",
    Active = "active",
    Done = "done",
    Partial = "partial",
    Blocked = "blocked",
    Failed = "failed",
});

// A run is `ended` once its transcript holds an end entry; the ledger flips it in that write.
string_enum!(RunStatus { Running = "running", Ended = "ended" });

/// The planks an execution ran on: component name to version, sorted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlankSet(pub BTreeMap<String, String>);

/// A citation: something in the ledger a log entry or report points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ref {
    Exec(ExecutionId),
    Call(ExecutionId, Seq),
    Petition(PetitionId),
    Log(EntryId),
}

impl fmt::Display for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ref::Exec(id) => write!(f, "{id}"),
            Ref::Call(id, seq) => write!(f, "{id}#{seq}"),
            Ref::Petition(id) => write!(f, "{id}"),
            Ref::Log(id) => write!(f, "{id}"),
        }
    }
}

impl FromStr for Ref {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("not a ref (exec/N, exec/N#SEQ, petition/N, log/N): {s:?}");
        let (kind, rest) = s.split_once('/').ok_or_else(bad)?;
        match kind {
            "exec" => match rest.split_once('#') {
                Some((id, seq)) => Ok(Ref::Call(
                    ExecutionId(id.parse().map_err(|_| bad())?),
                    seq.parse().map_err(|_| bad())?,
                )),
                None => Ok(Ref::Exec(ExecutionId(rest.parse().map_err(|_| bad())?))),
            },
            "petition" => Ok(Ref::Petition(PetitionId(rest.parse().map_err(|_| bad())?))),
            "log" => Ok(Ref::Log(EntryId(rest.parse().map_err(|_| bad())?))),
            _ => Err(bad()),
        }
    }
}

impl Serialize for Ref {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Ref {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewExecution {
    pub run_id: Option<String>,
    pub code: String,
    pub origin: Origin,
    pub plank_set: PlankSet,
    pub role: String,
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Execution {
    pub id: ExecutionId,
    pub run_id: Option<String>,
    pub code: String,
    pub code_hash: String,
    pub status: Status,
    pub origin: Origin,
    pub plank_set: PlankSet,
    pub role: String,
    pub model: Option<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
    /// How a finished execution ended, as the engine recorded it.
    pub outcome: Option<Value>,
}

/// What a call was: the replay key checked for divergence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallKey {
    #[serde(rename = "fn")]
    pub name: String,
    pub args_hash: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JournalEntry {
    pub seq: Seq,
    pub key: CallKey,
    pub grade: Grade,
    pub state: JournalState,
    /// Present exactly when `state` is `Done`.
    pub result: Option<Value>,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Petition {
    pub id: PetitionId,
    pub execution: ExecutionId,
    pub seq: Seq,
    pub question: String,
    pub answer: Option<String>,
    pub answered_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewLogEntry {
    /// The call that wrote the entry. Writing the same call twice yields the first entry.
    pub execution: ExecutionId,
    pub seq: Seq,
    pub watch: String,
    pub kind: String,
    pub text: String,
    /// The text as the script wrote it, when the engine filled `{ref.field}` placeholders.
    pub template: Option<String>,
    pub cites: Vec<Ref>,
    pub signer: String,
    pub dream: bool,
    pub corrects: Option<EntryId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LogEntry {
    pub id: EntryId,
    pub at: String,
    pub watch: String,
    pub kind: String,
    pub text: String,
    pub template: Option<String>,
    pub cites: Vec<Ref>,
    pub signer: String,
    pub dream: bool,
    pub corrects: Option<EntryId>,
    /// The host call that wrote a crew entry; `None` for a captain entry, which the engine wrote.
    pub call: Option<(ExecutionId, Seq)>,
}

/// The signer of entries that carry the sovereign's decisions. Only the ledger writes it.
pub const CAPTAIN: &str = "captain";

#[derive(Debug, Clone, PartialEq)]
pub struct NewTask {
    pub title: String,
    /// The Canon concept this Task serves.
    pub serves: String,
    pub status: TaskStatus,
    pub parent: Option<TaskId>,
    /// The host call that proposed it, if a script did. Proposing again from the same call
    /// yields the same Task.
    pub created_by: Option<(ExecutionId, Seq)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: TaskId,
    pub title: String,
    pub serves: String,
    pub status: TaskStatus,
    pub parent: Option<TaskId>,
    pub created_by: Option<(ExecutionId, Seq)>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewRun {
    pub task: TaskId,
    pub origin: Origin,
    pub role: String,
    /// How the model was named when the run started (an alias, or `mock:<file>`).
    pub model: String,
    pub plank_set: PlankSet,
    /// The World (Canon root) the run reads.
    pub world: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub id: RunId,
    pub task: TaskId,
    pub origin: Origin,
    pub role: String,
    pub model: String,
    pub plank_set: PlankSet,
    pub world: Option<String>,
    pub status: RunStatus,
    /// The body of the run's end entry, once it has one.
    pub stop: Option<Value>,
    pub started_at: String,
    pub ended_at: Option<String>,
}

// A transcript entry: a message the model saw or said, or the end of the run.
string_enum!(EntryKind { Message = "message", End = "end" });

#[derive(Debug, Clone, PartialEq)]
pub struct SessionEntry {
    pub id: i64,
    pub parent: Option<i64>,
    pub kind: EntryKind,
    pub body: Value,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewProposal {
    pub execution: ExecutionId,
    pub seq: Seq,
    pub target: String,
    pub change: Value,
    pub rationale: String,
    /// Charter article 1 applies: the change touches Philosophy or the Vision.
    pub sovereign: bool,
}
