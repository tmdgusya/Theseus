use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_lang::{Lang, Phrase};

use crate::Brief;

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
id_type!(DispatchId, "dispatch");
id_type!(ModeChangeId, "autonomy");
id_type!(OfferId, "offer");
id_type!(RulePickId, "rule-pick");
id_type!(AttachmentId, "picture");
id_type!(PickId, "pick");
id_type!(WordId, "word");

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

impl Status {
    pub fn said(self, lang: Lang) -> &'static str {
        let t = &lang.status;
        match self {
            Status::Running => lang.why.running,
            Status::Parked => t.parked,
            Status::Done => t.done,
            Status::Failed => t.failed,
            Status::Diverged => t.diverged,
        }
    }
}

// A Task's state. `proposed`: registered by a script, not yet taken up. `active`: a run serves it.
// `replaced`: offered, and a newer offer took its place before it was started; it never is.
// The rest mirror the report that ended the run serving it.
string_enum!(TaskStatus {
    Proposed = "proposed",
    Replaced = "replaced",
    Active = "active",
    Done = "done",
    Partial = "partial",
    Blocked = "blocked",
    Failed = "failed",
});

impl TaskStatus {
    pub fn said(self, lang: Lang) -> &'static str {
        let t = &lang.status;
        match self {
            TaskStatus::Proposed => t.proposed,
            TaskStatus::Replaced => t.replaced,
            TaskStatus::Active => t.active,
            TaskStatus::Done => t.done,
            TaskStatus::Partial => t.partial,
            TaskStatus::Blocked => t.blocked,
            TaskStatus::Failed => t.failed,
        }
    }
}

// A run is `ended` once its transcript holds an end entry; the ledger flips it in that write.
string_enum!(RunStatus { Running = "running", Ended = "ended" });

// How much the dispatcher may do without the sovereign (cultivation loop, autonomy levels).
// L0: ask before every dispatch. L1: dispatch Tasks inside a Voyage, ask for the rest.
// L2: also propose a Voyage for a Task outside one, and dispatch it.
string_enum!(Autonomy { L0 = "L0", L1 = "L1", L2 = "L2" });

// How the sovereign lets the bridge run: an autonomy level by name. `yolo` is L2 and a standing
// order besides: what Theseus offers after it starts by itself, and ready Tasks are sent out.
string_enum!(Mode { Ask = "ask", Pilot = "pilot", Auto = "auto", Yolo = "yolo" });

impl Mode {
    /// Least to most done without asking.
    pub const ALL: [Mode; 4] = [Mode::Ask, Mode::Pilot, Mode::Auto, Mode::Yolo];

    pub fn level(self) -> Autonomy {
        match self {
            Mode::Ask => Autonomy::L0,
            Mode::Pilot => Autonomy::L1,
            Mode::Auto | Mode::Yolo => Autonomy::L2,
        }
    }

    /// The next of [`Mode::ALL`], round again after the last.
    pub fn next(self) -> Mode {
        let at = Mode::ALL.iter().position(|m| *m == self).unwrap_or(0);
        Mode::ALL[(at + 1) % Mode::ALL.len()]
    }

    /// A mode by its name, or by the level it was called before it had one.
    pub fn named(s: &str) -> Result<Mode, String> {
        match s.to_ascii_lowercase().as_str() {
            "l0" => Ok(Mode::Ask),
            "l1" => Ok(Mode::Pilot),
            "l2" => Ok(Mode::Auto),
            name => name
                .parse()
                .map_err(|_| format!("{s:?} is not one of ask, pilot, auto, yolo")),
        }
    }
}

/// The sovereign sets the mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewModeChange {
    /// The change that opened the session; `None`: this one opens it.
    pub session: Option<ModeChangeId>,
    /// `None`: the session opened in `mode`.
    pub was: Option<Mode>,
    pub mode: Mode,
    /// What the sovereign did: `Shift+Tab`, `/autonomy yolo`, an option, a configuration file.
    pub how: String,
    /// When (UTC, as the ledger writes times).
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeChange {
    pub id: ModeChangeId,
    pub session: Option<ModeChangeId>,
    pub was: Option<Mode>,
    pub mode: Mode,
    pub who: String,
    pub how: String,
    pub at: String,
}

// What the dispatcher decided about a Task. `Dispatched` makes the Task active; `Declined` and
// `Held` block it; `Asked` leaves it proposed until the sovereign answers the gate's petition.
string_enum!(DispatchDecision {
    Dispatched = "dispatched",
    Asked = "asked",
    Declined = "declined",
    Held = "held",
});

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
    Proposal(ProposalId),
    /// Something said to work under way.
    Word(WordId),
    /// What a message may be about. Nothing cites a Task, so this is not read from text.
    Task(TaskId),
}

impl fmt::Display for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ref::Exec(id) => write!(f, "{id}"),
            Ref::Call(id, seq) => write!(f, "{id}#{seq}"),
            Ref::Petition(id) => write!(f, "{id}"),
            Ref::Log(id) => write!(f, "{id}"),
            Ref::Proposal(id) => write!(f, "{id}"),
            Ref::Word(id) => write!(f, "{id}"),
            Ref::Task(id) => write!(f, "{id}"),
        }
    }
}

impl FromStr for Ref {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || {
            format!("not a ref (exec/N, exec/N#SEQ, petition/N, log/N, proposal/N, word/N): {s:?}")
        };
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
            "proposal" => Ok(Ref::Proposal(ProposalId(rest.parse().map_err(|_| bad())?))),
            "word" => Ok(Ref::Word(WordId(rest.parse().map_err(|_| bad())?))),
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
    pub question: Phrase,
    pub answer: Option<String>,
    pub answered_at: Option<String>,
    /// The answers it offers, if any. The sovereign may give another.
    pub options: Vec<String>,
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

/// The title of the standing Task every dream serves, by which it is found again.
pub const TEND: &str = "Tend Theseus";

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

/// What a Task asks of the crew, besides what every Task has.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Orders {
    /// The crew role the Task asks for; `None`: the dispatcher's rule picks one.
    pub role: Option<String>,
    /// Tasks that must be done before this one is dispatched. Only older Tasks can be named.
    pub after: Vec<TaskId>,
    /// What was agreed about it. A quote is refused if it is not from the talk that offers the work.
    pub brief: Brief,
    /// Open offers whose place it takes. One of the same talk with the same title gives way to it
    /// without being named.
    pub replaces: Vec<TaskId>,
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
    pub role: Option<String>,
    pub after: Vec<TaskId>,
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

/// Where a run stands among its Task's attempts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Attempt {
    /// The models the Task's attempts may use, in order; this run uses the one at its position.
    pub chain: Vec<String>,
    /// The run whose provider failure this one retries. Its transcript continues from that run's
    /// last message, on a new branch.
    pub retry_of: Option<RunId>,
    /// The run of the work this Task tries again that a limit ended ([`Ledger::cut_short`]), when
    /// this one goes on from there. Its transcript continues from that run's in the same way.
    pub goes_on: Option<RunId>,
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
    /// Empty for a run started before the crew (ledger version 2).
    pub chain: Vec<String>,
    pub retry_of: Option<RunId>,
    /// The entry this run's transcript continues from: of the run it retries, or, without
    /// `retry_of`, of the run that a limit ended and whose work it goes on with.
    pub branch_from: Option<i64>,
}

// A transcript entry: a message the model saw or said, or the end of the run.
string_enum!(EntryKind { Message = "message", End = "end" });

#[derive(Debug, Clone, PartialEq)]
pub struct SessionEntry {
    pub id: i64,
    /// The run that wrote it: the run itself, or one that its transcript continues from.
    pub run: RunId,
    pub parent: Option<i64>,
    pub kind: EntryKind,
    pub body: Value,
    pub at: String,
}

// Who wrote a change to the Canon (Canon.tla `Authors`). `human`: the sovereign, in their own words.
string_enum!(ProposalAuthor { Crew = "crew", Captain = "captain", Human = "human" });

string_enum!(Verdict { Approved = "approved", Rejected = "rejected" });

// Who decided about a proposal (Canon.tla `Approve`).
string_enum!(Decider { Captain = "captain", Human = "human" });

#[derive(Debug, Clone, PartialEq)]
pub struct NewDispatch {
    pub task: TaskId,
    pub autonomy: Autonomy,
    pub role: String,
    /// How the role was chosen: `task` (the Task named it), `keyword:<word>`, or `default`.
    pub rule: String,
    pub decision: DispatchDecision,
    /// In words: why this decision. Never empty.
    pub reason: Phrase,
    /// The execution the dispatcher ran to ask the sovereign or to propose a Voyage.
    pub gate: Option<ExecutionId>,
    /// The standing order it was sent under, without a word from the sovereign.
    pub standing: Option<ModeChangeId>,
    /// The sovereign's pick that covers it, for a part of work they started.
    pub pick: Option<PickId>,
    /// The sovereign had said to send whatever is ready: the number of the last time they had
    /// stopped everything when they said it ([`crate::Ledger::last_all_stop`]).
    pub word: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dispatch {
    pub id: DispatchId,
    pub task: TaskId,
    pub autonomy: Autonomy,
    pub role: String,
    pub rule: String,
    pub decision: DispatchDecision,
    pub reason: Phrase,
    pub gate: Option<ExecutionId>,
    pub at: String,
    pub standing: Option<ModeChangeId>,
    pub pick: Option<PickId>,
    /// `None` also where the ledger did not keep it yet.
    pub word: Option<i64>,
}

/// What the sovereign picked of the parts of some work (`spec/Parts.tla`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartPick {
    pub id: PickId,
    pub work: TaskId,
    /// A card named the part. Otherwise the card of the work itself said that it starts what it
    /// plans.
    pub named: bool,
    pub at: String,
}

/// A part of started work that nobody has decided yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub task: TaskId,
    /// The work offered in a conversation that it is part of, however far down.
    pub work: TaskId,
    pub title: String,
    /// The work was started with the promise that it starts what it plans, and that covers this
    /// part, unless the sovereign wants to be asked first.
    pub promised: bool,
    /// What ended undone and starts again with it, oldest first (Dispatch.tla `AgainWith`): what
    /// it waits for, and what was held because of that.
    pub again: Vec<TaskId>,
    /// It cannot be started now: it waits for this, which is being stopped, or which ended undone
    /// and is not this work's to start again.
    pub barred: Option<TaskId>,
}

// ── spend and budgets ───────────────────────────────────────────────────────────────────────

id_type!(SpendId, "spend");

/// Tokens a model request used, as the provider reported them. `input` excludes cached tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Tokens {
    /// What counts against a token budget: every token, cached ones included.
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }
}

/// Who made a model request, and so whose budgets it spends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spender {
    /// Turn `turn` (from 1) of a run's agent loop.
    Turn { run: RunId, turn: u32 },
    /// Host call `seq` of an execution, such as a dream's `model.ask`. When the execution answers
    /// a run's tool call, the request spends that run's budgets too.
    Call { execution: ExecutionId, seq: Seq },
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewSpend {
    pub by: Spender,
    /// The model that answered, `provider/id`.
    pub model: String,
    pub tokens: Tokens,
    /// USD. `None`: the model has no price, so the cost is unknown rather than zero.
    pub cost: Option<f64>,
}

/// One recorded request. The ledger stamped `origin`, `role` and `run` from the run or execution.
#[derive(Debug, Clone, PartialEq)]
pub struct SpendRow {
    pub id: SpendId,
    pub at: String,
    pub by: Spender,
    /// The run whose budgets the request spent, if any.
    pub run: Option<RunId>,
    pub origin: Origin,
    pub role: String,
    pub model: String,
    pub tokens: Tokens,
    pub cost: Option<f64>,
}

/// What some requests spent together.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spend {
    pub requests: u64,
    pub tokens: Tokens,
    /// USD, over the requests whose model has a price.
    pub cost: f64,
    /// Requests whose model has no price: `cost` leaves them out.
    pub unpriced: u64,
}

/// Whose requests to add up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpendOf<'a> {
    /// A UTC day, `YYYY-MM-DD`; `None`: today.
    Day(Option<&'a str>),
    /// Every run of the Task.
    Task(TaskId),
    Run(RunId),
    /// The requests the execution's own host calls made.
    Execution(ExecutionId),
}

// How `Ledger::spend_by` splits a day's spend.
string_enum!(SpendGroup { Origin = "origin", Role = "role", Model = "model" });

/// A cap on spend. A `None` field caps nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cap {
    pub tokens: Option<u64>,
    /// USD.
    pub cost: Option<f64>,
}

/// What a UTC day may spend across everything, what one Task may spend over all its runs, and
/// what one run may spend and how many turns it may take.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "BudgetsAsSet", into = "BudgetsAsSet")]
pub struct Budgets {
    pub daily: Cap,
    pub task: Cap,
    pub run: Cap,
    /// `run.turns`: the most model requests a run may make.
    pub turns: Option<u32>,
}

/// [`Budgets`] as they are written.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct BudgetsAsSet {
    daily: Cap,
    task: Cap,
    run: RunCap,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RunCap {
    tokens: Option<u64>,
    cost: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    turns: Option<u32>,
}

impl From<BudgetsAsSet> for Budgets {
    fn from(set: BudgetsAsSet) -> Budgets {
        Budgets {
            daily: set.daily,
            task: set.task,
            run: Cap {
                tokens: set.run.tokens,
                cost: set.run.cost,
            },
            turns: set.run.turns,
        }
    }
}

impl From<Budgets> for BudgetsAsSet {
    fn from(b: Budgets) -> BudgetsAsSet {
        BudgetsAsSet {
            daily: b.daily,
            task: b.task,
            run: RunCap {
                tokens: b.run.tokens,
                cost: b.run.cost,
                turns: b.turns,
            },
        }
    }
}

/// Why a run ended at a limit on its turns, to follow its name and a colon. `set_by`: where the
/// limit was set. Without that nobody had set it: Theseus had limits of its own once.
pub fn out_of_turns(turns: u64, set_by: Option<&Phrase>) -> Phrase {
    let turns = usize::try_from(turns).unwrap_or(usize::MAX);
    Phrase::with(|lang| match set_by {
        Some(by) => lang.budget.turns_set(turns, &by.is(lang)),
        None => lang.budget.turns_old(turns),
    })
}

/// The budgets in force and where they came from.
#[derive(Debug, Clone, PartialEq)]
pub struct BudgetsSet {
    pub budgets: Budgets,
    pub at: String,
    /// What set them, e.g. the configuration file.
    pub source: String,
}

string_enum!(Scope { Daily = "daily", Task = "task", Run = "run" });

impl Scope {
    pub fn said(self, lang: Lang) -> &'static str {
        match self {
            Scope::Daily => lang.budget.daily,
            Scope::Task => lang.budget.task,
            Scope::Run => lang.budget.run,
        }
    }
}

/// A budget that ran out: which one, and the measure that reached its cap.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Overrun {
    pub budget: Scope,
    #[serde(flatten)]
    pub measure: Measure,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "measure", rename_all = "snake_case")]
pub enum Measure {
    Tokens {
        limit: u64,
        spent: u64,
    },
    /// USD.
    Cost {
        limit: f64,
        spent: f64,
    },
}

impl Overrun {
    pub fn said(&self, lang: Lang) -> String {
        let t = &lang.budget;
        match (self.budget, self.measure) {
            (Scope::Daily, Measure::Tokens { limit, spent }) => t.daily_tokens(spent, limit),
            (Scope::Task, Measure::Tokens { limit, spent }) => t.task_tokens(spent, limit),
            (Scope::Run, Measure::Tokens { limit, spent }) => t.run_tokens(spent, limit),
            (Scope::Daily, Measure::Cost { limit, spent }) => t.daily_cost(spent, limit),
            (Scope::Task, Measure::Cost { limit, spent }) => t.task_cost(spent, limit),
            (Scope::Run, Measure::Cost { limit, spent }) => t.run_cost(spent, limit),
        }
    }
}

impl fmt::Display for Overrun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.said(Lang::En))
    }
}

/// What can still be spent before the first budget that applies runs out. `None`: nothing caps it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Remaining {
    pub tokens: Option<u64>,
    /// USD.
    pub cost: Option<f64>,
}

// ── conversations ───────────────────────────────────────────────────────────────

id_type!(MessageId, "talk");

// What a line of a conversation's log is. `Said`: the sovereign's words. The others are about a
// Task Theseus offered: the sovereign started it, or not yet; its work ended.
string_enum!(TalkKind { Said = "said", Started = "started", NotYet = "not_yet", Ended = "ended" });

/// One line of a conversation's log.
#[derive(Debug, Clone, PartialEq)]
pub struct Talk {
    pub id: MessageId,
    pub conversation: TaskId,
    pub kind: TalkKind,
    /// `Said`: the words. `Ended`: the Task's status then.
    pub text: Option<String>,
    /// `Said`: the petition or the proposal talked over.
    pub about: Option<Ref>,
    /// `Said`: it was said to the crew of the work it is about, and no crew answered.
    pub word: Option<WordId>,
    /// The Task the other kinds are about.
    pub offer: Option<TaskId>,
    /// `Started`: the standing order it was started under; `None`: the sovereign started it.
    pub standing: Option<ModeChangeId>,
    pub at: String,
    /// `Said`: the first run that took it up.
    pub reply: Option<RunId>,
}

/// One thing a card offers (`spec/ConversationActs.tla`), as it was shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActOption {
    /// Its name in the bridge's table of actions.
    #[serde(rename = "do")]
    pub name: String,
    /// The command it stands for, as the sovereign would type it.
    pub line: String,
    /// The words on the button.
    pub button: Phrase,
    /// What will happen, in plain words. Of one that [`tells`](Self::tells), who is told.
    pub says: Phrase,
    /// What to know before choosing it; may be empty.
    #[serde(default)]
    pub note: Phrase,
    /// It only shows something.
    #[serde(default)]
    pub look: bool,
    /// The rule that choosing it keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeps: Option<KeptRule>,
    /// What choosing it passes on to a crew at work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tells: Option<Tells>,
}

/// What a card passes on from the talk to the crew of `task` (`spec/PassedOn.tla`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tells {
    pub task: TaskId,
    #[serde(flatten)]
    pub brief: Brief,
}

/// A rule on a card, as it is written into the World once the sovereign picks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptRule {
    /// Their whole sentence.
    pub said: String,
    /// The message it stands in.
    pub said_in: MessageId,
    /// How Theseus takes it, if the sentence alone does not say it.
    pub means: Option<String>,
    pub when: String,
    /// The page of the rule it takes the place of, and how that read when the card was made.
    pub replaces: Option<(String, String)>,
}

/// A card Theseus put in a conversation: something the bridge can do, for the sovereign to choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActOffer {
    pub id: OfferId,
    pub conversation: TaskId,
    /// The message it was offered in answer to.
    pub message: MessageId,
    /// The call that offered it.
    pub execution: ExecutionId,
    pub seq: Seq,
    pub options: Vec<ActOption>,
    /// It only shows something: there is nothing to decide.
    pub look: bool,
    pub at: String,
    pub choice: Option<ActChoice>,
}

impl ActOffer {
    /// The option the sovereign chose.
    pub fn chosen(&self) -> Option<&ActOption> {
        self.options.get(self.choice.as_ref()?.option?)
    }
}

/// What the sovereign decided about a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActChoice {
    /// `None`: not now.
    pub option: Option<usize>,
    pub at: String,
    /// What came of it, `Err` when it was refused or failed. `None` for an option chosen: the
    /// process ended before it could say.
    pub came: Option<Result<Phrase, Phrase>>,
}
