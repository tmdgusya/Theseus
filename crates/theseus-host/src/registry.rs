//! The host API as one table: name → grade → handler. The engine dispatches from it and the
//! `.d.ts` the model sees is generated from it.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde_json::Value;
use theseus_ledger::{Execution, Grade, Ledger, Seq};
use theseus_script::ScriptError;

use crate::effects;

/// What a handler may touch: the ledger, and which call it is.
pub struct Call<'a> {
    pub ledger: &'a Ledger,
    pub execution: &'a Execution,
    pub seq: Seq,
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
        name: "fs.read",
        sig: Some("(path: string): Promise<string>"),
        kind: Kind::Effect(Fixed(Pure), effects::fs_read),
    },
    HostFn {
        name: "fs.list",
        sig: Some("(glob: string): Promise<string[]>"),
        kind: Kind::Effect(Fixed(Pure), effects::fs_list),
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
        sig: Some("(p: { question: string }): Promise<string>"),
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

/// Which declared host functions an execution may call. Shims are always bound.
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
            || match self {
                Grant::All => true,
                Grant::Only(names) => names.contains(f.name),
            }
    }

    /// The declared functions this grant binds into a script.
    pub fn bindings(&self) -> Vec<&'static str> {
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
// instead and decide. park: the execution waits for the sovereign.
type Ref = string; // \"exec/12\", \"exec/12#3\", \"petition/4\"
type EntryId = number;
type LogKind = \"position\" | \"event\" | \"decision\" | \"weather\" | \"note\";
interface Edit { old: string; new: string }
interface ShResult { code: number | null; stdout: string; stderr: string; timedOut: boolean }
interface Budget { tokens: number | null; cost: number | null; wallTimeMs: number | null; turns: number | null; hostCalls: number | null } // null: unlimited
";

/// The declarations shown to the model: only what `grant` binds.
pub fn declarations(grant: &Grant) -> String {
    let mut out = String::from(PREAMBLE);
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
