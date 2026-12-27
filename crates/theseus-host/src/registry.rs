//! The host API as one table: name → grade → handler. The engine dispatches from it and the
//! `.d.ts` the model sees is generated from it.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use serde_json::Value;
use theseus_canon::Canon;
use theseus_lang::Lang;
use theseus_ledger::{Execution, Grade, Ledger, ProposalAuthor, Seq};
use theseus_script::ScriptError;

use crate::{bridge, effects, listing, record, talk};

/// What a handler may touch: the ledger, the Canon (when the engine reads a World), and which
/// call it is.
pub struct Call<'a> {
    pub ledger: &'a Ledger,
    pub canon: Option<&'a Canon>,
    pub execution: &'a Execution,
    pub seq: Seq,
    /// Whose words a `canon.propose` carries.
    pub author: ProposalAuthor,
    /// What the bridge speaks to the sovereign.
    pub lang: Lang,
    /// Whether the run was stopped meanwhile. An effect that takes long asks, and cuts itself short.
    pub stopped: &'a dyn Fn() -> bool,
    /// The folder relative paths are in, when it is not this process's own.
    pub dir: Option<&'a Path>,
    pub(crate) shield: &'a theseus_shield::Shield,
    pub(crate) background: &'a effects::Background,
    /// What the model is told beside the result.
    pub(crate) note: Cell<Option<String>>,
}

impl Call<'_> {
    /// Tells the model `note` with what the script prints. The script itself gets the result alone.
    pub(crate) fn note(&self, note: String) {
        self.note.set(Some(note));
    }
}

pub type Handler = fn(&Call<'_>, &[Value]) -> Result<Value, ScriptError>;

#[derive(Debug, Clone, Copy)]
pub enum GradeRule {
    Fixed(Grade),
    /// `sh`: once, unless the caller passes `{ idempotent: true }`.
    OnceUnlessIdempotent,
}

impl GradeRule {
    pub fn grade(self, args: &[Value]) -> Grade {
        match self {
            GradeRule::Fixed(g) => g,
            GradeRule::OnceUnlessIdempotent => {
                let idempotent = args
                    .get(1)
                    .and_then(|o| o.get("idempotent"))
                    .and_then(Value::as_bool);
                if idempotent == Some(true) {
                    Grade::Safe
                } else {
                    Grade::Once
                }
            }
        }
    }

    fn describe(self) -> &'static str {
        match self {
            GradeRule::Fixed(g) => g.as_str(),
            GradeRule::OnceUnlessIdempotent => "once (safe with idempotent: true)",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Kind {
    /// Journaled; replay follows the grade.
    Effect(GradeRule, Handler),
    /// Journaled with grade `park`: opens a petition and parks the execution; the answer is the result.
    Park,
    /// Ends the execution. Not journaled: it is the execution's outcome, not a call.
    Report,
}

pub struct HostFn {
    pub name: &'static str,
    /// TypeScript signature after the name. `None` for the shims behind JS builtins, which are
    /// never declared and always bound.
    pub sig: Option<&'static str>,
    pub kind: Kind,
}

impl HostFn {
    pub fn is_shim(&self) -> bool {
        self.sig.is_none()
    }

    fn grade_note(&self) -> &'static str {
        match self.kind {
            Kind::Effect(rule, _) => rule.describe(),
            Kind::Park => "park: waits for the sovereign's answer",
            Kind::Report => "ends the execution",
        }
    }
}

use Grade::{Once, Pure, Safe};
use GradeRule::Fixed;

pub static REGISTRY: &[HostFn] = &[
    HostFn {
        name: "canon.read",
        sig: Some("(id: ConceptId): Promise<Concept>"),
        kind: Kind::Effect(Fixed(Pure), effects::canon_read),
    },
    HostFn {
        name: "canon.search",
        sig: Some("(q: string, o?: { kind?: string; limit?: number }): Promise<Hit[]>"),
        kind: Kind::Effect(Fixed(Pure), effects::canon_search),
    },
    HostFn {
        name: "canon.related",
        sig: Some("(id: ConceptId, rel?: string): Promise<Edge[]>"),
        kind: Kind::Effect(Fixed(Pure), effects::canon_related),
    },
    HostFn {
        name: "canon.why",
        sig: Some("(id: ConceptId): Promise<ThreadPath>"),
        kind: Kind::Effect(Fixed(Pure), effects::canon_why),
    },
    HostFn {
        name: "canon.propose",
        sig: Some("(change: Change, rationale: string): Promise<ProposalId>"),
        kind: Kind::Effect(Fixed(Safe), effects::canon_propose),
    },
    HostFn {
        name: "thread.task",
        sig: Some("(): Promise<Task>"),
        kind: Kind::Effect(Fixed(Pure), effects::thread_task),
    },
    HostFn {
        name: talk::READ,
        sig: Some(
            "(o?: { before?: string; after?: string; limit?: number; search?: string }): Promise<TalkPage>",
        ),
        kind: Kind::Effect(Fixed(Pure), talk::read),
    },
    HostFn {
        name: "thread.propose",
        sig: Some(
            "(task: { title: string; brief: Brief; serves?: ConceptId; role?: string; after?: TaskId[]; replaces?: TaskId | TaskId[] }): Promise<TaskId>",
        ),
        kind: Kind::Effect(Fixed(Safe), effects::thread_propose),
    },
    HostFn {
        name: bridge::OFFER,
        sig: Some("(what: Action | Action[]): Promise<string>"),
        kind: Kind::Effect(Fixed(Safe), bridge::offer),
    },
    HostFn {
        name: "fs.read",
        sig: Some("(path: string): Promise<string>"),
        kind: Kind::Effect(Fixed(Pure), effects::fs_read),
    },
    HostFn {
        name: "fs.list",
        sig: Some("(glob: string): Promise<string[]>"),
        kind: Kind::Effect(Fixed(Pure), listing::fs_list),
    },
    HostFn {
        name: "fs.write",
        sig: Some("(path: string, text: string): Promise<void>"),
        kind: Kind::Effect(Fixed(Safe), effects::fs_write),
    },
    HostFn {
        name: "fs.edit",
        sig: Some("(path: string, edits: Edit[]): Promise<void>"),
        kind: Kind::Effect(Fixed(Once), effects::fs_edit),
    },
    HostFn {
        name: "sh",
        sig: Some(
            "(cmd: string, o?: { cwd?: string; timeout?: number; idempotent?: boolean }): Promise<ShResult>",
        ),
        kind: Kind::Effect(GradeRule::OnceUnlessIdempotent, effects::sh),
    },
    HostFn {
        name: record::READ,
        sig: Some(
            "(ref: string, o?: { find?: string; from?: number; lines?: number }): Promise<ExecRecord>",
        ),
        kind: Kind::Effect(Fixed(Pure), record::read),
    },
    HostFn {
        name: "memo.get",
        sig: Some("<T>(key: string): Promise<T | null>"),
        kind: Kind::Effect(Fixed(Pure), effects::memo_get),
    },
    HostFn {
        name: "memo.set",
        sig: Some("(key: string, value: unknown): Promise<void>"),
        kind: Kind::Effect(Fixed(Safe), effects::memo_set),
    },
    HostFn {
        name: "petition.ask",
        sig: Some("(p: { question: string; options?: string[] }): Promise<string>"),
        kind: Kind::Park,
    },
    HostFn {
        name: "log.write",
        sig: Some("(e: { kind: LogKind; text: string; cites: Ref[] }): Promise<EntryId>"),
        kind: Kind::Effect(Fixed(Safe), effects::log_write),
    },
    HostFn {
        name: "log.correct",
        sig: Some("(of: EntryId, e: { text: string; cites: Ref[] }): Promise<EntryId>"),
        kind: Kind::Effect(Fixed(Safe), effects::log_correct),
    },
    HostFn {
        name: "budget.remaining",
        sig: Some("(): Promise<Budget>"),
        kind: Kind::Effect(Fixed(Pure), effects::budget_remaining),
    },
    HostFn {
        name: "sleep",
        sig: Some("(ms: number): Promise<void>"),
        kind: Kind::Effect(Fixed(Pure), effects::sleep),
    },
    HostFn {
        name: "report",
        sig: Some(
            "(r: { status: \"done\" | \"partial\" | \"blocked\" | \"failed\"; summary: string; evidence?: Ref[] }): never",
        ),
        kind: Kind::Report,
    },
    HostFn {
        name: "Date.now",
        sig: None,
        kind: Kind::Effect(Fixed(Pure), effects::date_now),
    },
    HostFn {
        name: "Math.random",
        sig: None,
        kind: Kind::Effect(Fixed(Pure), effects::random_seed),
    },
    HostFn {
        name: "crypto.getRandomValues",
        sig: None,
        kind: Kind::Effect(Fixed(Pure), effects::random_bytes),
    },
];

pub fn lookup(name: &str) -> Option<&'static HostFn> {
    REGISTRY.iter().find(|f| f.name == name)
}

/// The declared host functions, in declaration order: every name a grant may list.
pub fn host_functions() -> impl Iterator<Item = &'static str> {
    REGISTRY.iter().filter(|f| !f.is_shim()).map(|f| f.name)
}

/// Which declared host functions an execution may call; `All` is every one but [`bridge::OFFER`],
/// which has to be named. The shims behind JS builtins and
/// `report` (charter article 5: an execution ends only by reporting) are always allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Grant {
    All,
    Only(BTreeSet<String>),
}

impl Grant {
    pub fn only<'a>(names: impl IntoIterator<Item = &'a str>) -> Grant {
        Grant::Only(names.into_iter().map(str::to_owned).collect())
    }

    pub fn allows(&self, f: &HostFn) -> bool {
        f.is_shim()
            || matches!(f.kind, Kind::Report)
            || match self {
                // offering a choice belongs to the one who talks with the sovereign
                Grant::All => f.name != bridge::OFFER,
                Grant::Only(names) => names.contains(f.name),
            }
    }

    /// The declared functions this grant allows, in declaration order.
    pub fn functions(&self) -> Vec<&'static str> {
        REGISTRY
            .iter()
            .filter(|f| !f.is_shim() && self.allows(f))
            .map(|f| f.name)
            .collect()
    }
}

const PREAMBLE: &str = "\
// Theseus host API. Every call is journaled; the comment after each function is its effect grade.
// pure: a read. safe: idempotent. once: never repeated after a crash; you get an `Interrupted` error
// instead and decide. park: the execution waits for the sovereign, who may pick one of the 2 to 6 short
// `options` of a question, or write another answer; either comes back as text.
type Ref = string; // \"exec/12\", \"exec/12#3\", \"petition/4\", \"log/7\", \"proposal/2\"
type EntryId = number;
// Log text may hold `{ref.field}` placeholders, e.g. `{exec/12.status}`; the engine fills them from
// the cited record (the ref must be cited). Never type a number or id you could cite instead.
type LogKind = \"position\" | \"event\" | \"decision\" | \"weather\" | \"note\";
type ConceptId = string; // a path in the World, \"goals/voyage.md\"
type TaskId = string; // \"task/3\"
type RuleId = string; // a rule they keep, as the notes name it
type ProposalId = string; // \"proposal/2\"
interface Concept { id: ConceptId; type: string | null; title: string | null; description: string | null; status: string | null; horizon: string | null; state: string | null; relations: { rel: string; to: ConceptId }[]; body: string }
interface Hit { id: ConceptId; type: string | null; title: string | null; description: string | null }
interface Edge { from: ConceptId; rel: string; to: ConceptId }
// Ariadne's thread from a concept up to the Vision. `end` says honestly where it stops.
interface ThreadPath { start: ConceptId; hops: { rel: string; to: ConceptId; type: string | null; title: string | null }[]; end: \"vision\" | \"unreached\" | \"no_vision\"; reachesVision: boolean }
// `role`: the crew role the Task asked for. `after`: the Tasks it waits for. `brief`: what was agreed about it; `planned`: what the crew added that split it off.
interface Task { id: TaskId; title: string; brief: { said: string[]; added: string[]; planned: string[] }; serves: ConceptId; status: string; parent: TaskId | null; role: string | null; after: TaskId[]; run: string; why: ThreadPath | null }
// What a Task is offered with: all that its crew is told besides the title. `said`: copied word for word from the person's messages in this talk, one condition each. `added`: what you add. A part of your own Task has the brief of the whole already: give it only `added`.
interface Brief { said?: string[]; added?: string[] }
// A proposal changes nothing by itself. It is what the sovereign is asked: they read it and pick, once, so do not ask about it as well, and do not wait for it. Report that you proposed it, never that it is changed.
type Change = { op: \"create\" | \"update\"; id: ConceptId; text: string } | { op: \"deprecate\"; id: ConceptId; supersededBy: ConceptId };
interface Edit { old: string; new: string }
interface ShResult { code: number | null; stdout: string; stderr: string; timedOut: boolean }
// What is left before a budget runs out: tokens and USD across today's, your run's and your Task's budgets. null: not capped.
interface Budget { tokens: number | null; cost: number | null; wallTimeMs: number | null; turns: number | null; hostCalls: number | null }
";

/// The host-api plank: a hash of the declarations `grant` shows the model. `world`: there is one.
pub fn host_api_hash(grant: &Grant, world: bool) -> String {
    theseus_ledger::content_hash(declarations(grant, world).as_bytes())[..16].into()
}

/// The declarations shown to the model: only what `grant` binds, and makes sense with or without
/// a `world`.
pub fn declarations(grant: &Grant, world: bool) -> String {
    let mut out = String::from(PREAMBLE);
    if matches!(grant, Grant::Only(names) if names.contains(bridge::OFFER)) {
        out.push_str(&bridge::declarations(world));
    }
    if lookup(talk::READ).is_some_and(|f| grant.allows(f)) {
        out.push_str(talk::TYPES);
    }
    if lookup(record::READ).is_some_and(|f| grant.allows(f)) {
        out.push_str(record::TYPES);
    }
    let mut namespace: Option<&str> = None;
    for f in REGISTRY.iter().filter(|f| !f.is_shim() && grant.allows(f)) {
        let sig = f.sig.unwrap_or_default();
        let (ns, member) = match f.name.split_once('.') {
            Some((ns, member)) => (Some(ns), member),
            None => (None, f.name),
        };
        if namespace != ns {
            if namespace.is_some() {
                out.push_str("};\n");
            }
            if let Some(ns) = ns {
                let _ = writeln!(out, "declare const {ns}: {{");
            }
            namespace = ns;
        }
        match ns {
            Some(_) => {
                let _ = writeln!(out, "  {member}{sig}; // {}", f.grade_note());
            }
            None => {
                let _ = writeln!(out, "declare function {member}{sig}; // {}", f.grade_note());
            }
        }
    }
    if namespace.is_some() {
        out.push_str("};\n");
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_call_the_runtime_shims_make_is_a_registered_shim() {
        for name in theseus_script::SHIM_CALLS {
            assert!(
                super::lookup(name).is_some_and(super::HostFn::is_shim),
                "{name}"
            );
        }
    }
}
