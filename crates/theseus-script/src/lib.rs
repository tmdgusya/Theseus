//! Generic script runtime. It knows nothing about Theseus.
//!
//! A script is TypeScript whose types are stripped ([`strip_types`]) and whose JavaScript then runs
//! in a [`ScriptRuntime`]. Everything outside pure computation goes through a [`Host`]: the bound
//! functions, and the deterministic shims behind `Date`, `Math.random` and `crypto.getRandomValues`
//! (see [`SHIM_CALLS`]). Host calls are synchronous; a bound function hands the script an
//! already-settled Promise, so calls happen in program order.

mod quickjs;
mod strip;

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use quickjs::QuickJs;
pub use strip::strip_types;

/// Host calls the shims make, in addition to the bound functions.
/// `Date.now` returns milliseconds since the epoch, `Math.random` returns four u32 seeds for the
/// script's PRNG (one call per run, made lazily), `crypto.getRandomValues` takes `[byteLength]`
/// and returns that many bytes.
pub const SHIM_CALLS: [&str; 3] = ["Date.now", "Math.random", "crypto.getRandomValues"];

/// An error as the script sees it: thrown into it, or thrown out of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptError {
    pub name: String,
    pub message: String,
}

impl ScriptError {
    pub fn new(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            message: message.into(),
        }
    }
}

/// What a host call hands back to the script.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// Resolve the call with this value.
    Return(Value),
    /// Reject the call with this error.
    Throw(ScriptError),
    /// Stop the script. Every later host call also halts, and the run ends as [`Ending::Halted`].
    Halt,
}

pub trait Host {
    /// `args` is the JSON array of the call's arguments.
    fn call(&mut self, name: &str, args: Value) -> Reply;

    /// Asked while the script computes between host calls: `true` stops it there, as
    /// [`Reply::Halt`] would at its next call.
    fn halted(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub memory_bytes: usize,
    pub stack_bytes: usize,
    /// Time spent running script code. Time spent inside host calls does not count.
    pub time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_bytes: 256 << 20,
            stack_bytes: 1 << 20,
            time: Duration::from_secs(60),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ending {
    /// The script's top level returned (or fell off the end: `null`).
    Returned(Value),
    /// The script threw, failed to compile, or hit a limit. Error names: `SyntaxError` and the
    /// other JS names, `TimeLimit`, `Stalled` (awaited a Promise that can never settle).
    Threw(ScriptError),
    /// The host answered [`Reply::Halt`].
    Halted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScriptRun {
    pub ending: Ending,
    /// `console.*` lines, capped at [`CONSOLE_CAP`] bytes.
    pub console: Vec<String>,
}

pub const CONSOLE_CAP: usize = 1 << 20;

/// A script backend. `js` is JavaScript whose top level may `await` and `return`;
/// `bindings` are dotted global names (`"fs.read"`, `"sh"`) bound to async host calls.
pub trait ScriptRuntime {
    fn run(&self, js: &str, bindings: &[&str], host: &mut dyn Host, limits: &Limits) -> ScriptRun;
}

/// Strip types, then run.
pub fn run_ts(
    runtime: &dyn ScriptRuntime,
    ts: &str,
    bindings: &[&str],
    host: &mut dyn Host,
    limits: &Limits,
) -> ScriptRun {
    match strip_types(ts) {
        Ok(js) => runtime.run(&js, bindings, host, limits),
        Err(error) => ScriptRun {
            ending: Ending::Threw(error),
            console: Vec::new(),
        },
    }
}
