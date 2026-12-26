//! Host function handlers. Each runs after its intent is committed and before its outcome is.

use std::cell::{OnceCell, RefCell};
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use theseus_canon::{Bundle, Canon, Change, Concept, Status, ThreadEnd, Why};
use theseus_ledger::{
    Brief, EntryId, Ledger, NewChange, NewLogEntry, NewProposal, NewTask, Orders, Origin,
    ProposalAuthor, Quoted, Ref, Task, TaskId, TaskStatus,
};
use theseus_script::ScriptError;

use crate::folder;
use crate::quote;
use crate::registry::Call;

const SH_TIMEOUT: Duration = Duration::from_secs(600);
const SLEEP_CAP: Duration = Duration::from_secs(600);
const RANDOM_BYTES_CAP: usize = 65_536;
const LOG_KINDS: [&str; 5] = ["position", "event", "decision", "weather", "note"];

pub(crate) fn type_error(message: impl Into<String>) -> ScriptError {
    ScriptError::new("TypeError", message)
}

fn ledger_error(e: theseus_ledger::Error) -> ScriptError {
    ScriptError::new("LedgerError", e.to_string())
}

fn io_error(path: &str, e: std::io::Error) -> ScriptError {
    ScriptError::new("IoError", format!("{path}: {e}"))
}

pub(crate) fn str_arg<'a>(args: &'a [Value], i: usize, what: &str) -> Result<&'a str, ScriptError> {
    args.get(i)
        .and_then(Value::as_str)
        .ok_or_else(|| type_error(format!("{what} must be a string")))
}

/// A path a script named: relative ones are in the folder its work began in.
fn at(call: &Call<'_>, path: &str) -> PathBuf {
    match call.dir {
        Some(dir) => dir.join(path),
        None => path.into(),
    }
}

fn shielded(e: impl std::fmt::Display) -> ScriptError {
    ScriptError::new("Shielded", e.to_string())
}

/// The text of a file that a script named, unless the shield keeps it from being read.
fn read(call: &Call<'_>, path: &str) -> Result<String, ScriptError> {
    let named = at(call, path);
    let mut file = std::fs::File::open(&named).map_err(|e| io_error(path, e))?;
    call.shield.may_read(&named, &file).map_err(shielded)?;
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|e| io_error(path, e))?;
    Ok(text)
}

/// Puts `text` in the file. What it held and what comes are on record first (Changes.tla
/// `ChangeRecord`); then a sibling temp file is written and renamed, so a crash leaves the old
/// file or the new one.
fn write_recorded(path: &str, text: &str, call: &Call<'_>) -> Result<(), ScriptError> {
    // what is Theseus's own no crew writes while the shield is on; the way stays the one looked at
    let way = call.shield.may_write(&at(call, path)).map_err(shielded)?;
    let target = way.path();
    let name = target
        .file_name()
        .ok_or_else(|| type_error(format!("{path} is not a file path")))?;
    let meta = std::fs::metadata(target);
    let size = meta.as_ref().map_or(0, |m| m.len());
    // nothing is read of a pipe or a device, nor all of a file too big to be kept
    let small = size <= folder::TEXT || size == text.len() as u64;
    let was = (small && meta.as_ref().is_ok_and(|m| m.is_file())).then(|| std::fs::read(target));
    let was = was.and_then(Result::ok);
    let change = NewChange {
        path: &folder::called(&home(call), Path::new(path)),
        new: meta.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        was: was.as_deref(),
        becomes: text,
        left_out: folder::left_out(target, size, text),
    };
    call.ledger
        .record_change(call.execution.id, call.seq, &change)
        .map_err(ledger_error)?;
    let tmp = target.with_file_name(format!(
        ".{}.theseus-{}-{}.tmp",
        name.to_string_lossy(),
        call.execution.id.0,
        call.seq
    ));
    std::fs::write(&tmp, text).map_err(|e| io_error(path, e))?;
    std::fs::rename(&tmp, target).map_err(|e| io_error(path, e))
}

/// The folder its work is in.
fn home(call: &Call<'_>) -> PathBuf {
    let here = || std::env::current_dir().unwrap_or_default();
    call.dir.map_or_else(here, Path::to_path_buf)
}

pub fn fs_read(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let path = str_arg(args, 0, "fs.read(path)")?;
    read(call, path).map(Value::String)
}

pub fn fs_write(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let path = str_arg(args, 0, "fs.write(path)")?;
    let text = str_arg(args, 1, "fs.write(_, text)")?;
    write_recorded(path, text, call)?;
    Ok(Value::Null)
}

pub fn fs_edit(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let path = str_arg(args, 0, "fs.edit(path)")?;
    let edits = args
        .get(1)
        .and_then(Value::as_array)
        .ok_or_else(|| type_error("fs.edit(_, edits) must be an array"))?;
    (call.shield.may_write(&at(call, path))).map_err(shielded)?;
    let mut text = read(call, path)?;
    for (i, edit) in edits.iter().enumerate() {
        let old = edit
            .get("old")
            .and_then(Value::as_str)
            .ok_or_else(|| type_error(format!("edits[{i}].old must be a string")))?;
        let new = edit
            .get("new")
            .and_then(Value::as_str)
            .ok_or_else(|| type_error(format!("edits[{i}].new must be a string")))?;
        match text.matches(old).count() {
            1 => text = text.replacen(old, new, 1),
            n => {
                return Err(ScriptError::new(
                    "EditMismatch",
                    format!("edits[{i}].old occurs {n} times in {path}; it must occur once"),
                ));
            }
        }
    }
    write_recorded(path, &text, call)?;
    Ok(Value::Null)
}

/// Holds on to the process group of a command: dropped, it ends whatever is left in it.
///
/// The group is not this process's own, so neither quitting nor a closed terminal reaches it, and
/// it would work on while a resume begins the same work again. So the guard is a process that waits
/// on a pipe from this one; the system closes that pipe however this process ends, and then the
/// guard kills the group. It is a member of the group itself: while it is not waited for, the
/// number of the group cannot come to mean another one.
#[cfg(unix)]
pub(crate) struct Guard {
    process: Child,
    group: u32,
}

#[cfg(unix)]
impl Guard {
    /// Fails when nobody is left in `group`.
    fn over(group: u32) -> std::io::Result<Guard> {
        let mut command = Command::new("sh");
        command
            .args([
                "-c",
                // A command may end its own group politely, and leave some of it running.
                // The shell's own `kill`: the program of that name in procps takes `-KILL -<group>`
                // without a word and kills nothing.
                "trap '' HUP INT QUIT TERM; read -r _ || kill -KILL \"-$1\"",
                "sh",
            ])
            .arg(group.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let number = i32::try_from(group).map_err(std::io::Error::other)?;
        std::os::unix::process::CommandExt::process_group(&mut command, number);
        command.spawn().map(|process| Guard { process, group })
    }

    /// The command is over. What it left running in the background, if anything, stays under a
    /// guard until the run is over.
    fn dismiss(mut self) -> Option<Guard> {
        if let Some(mut pipe) = self.process.stdin.take() {
            let _ = pipe.write_all(b"\n");
        }
        let _ = self.process.wait();
        let group = self.group;
        std::mem::forget(self);
        Guard::over(group).ok()
    }
}

#[cfg(unix)]
impl Drop for Guard {
    fn drop(&mut self) {
        // It reads the end of the pipe, and kills its group and itself.
        drop(self.process.stdin.take());
        let _ = self.process.wait();
    }
}

/// What the commands of an engine left running in the background.
#[derive(Default)]
pub(crate) struct Background {
    #[cfg(unix)]
    left: RefCell<Vec<Guard>>,
    /// Where those behind the shield run.
    behind: OnceCell<theseus_shield::Run>,
}

/// Ends a command that is still running, with what it started.
enum Hold {
    /// Behind the shield, [`theseus_shield::Run`] sees to it however this process ends.
    Behind,
    #[cfg(unix)]
    Plain(Guard),
    #[cfg(not(unix))]
    Plain,
}

/// Reads a pipe to its end on a thread of its own; what came so far can be had before that.
struct Drain {
    read: Arc<Mutex<Vec<u8>>>,
    thread: thread::JoinHandle<()>,
}

impl Drain {
    fn of(pipe: Option<impl Read + Send + 'static>) -> Drain {
        let read = Arc::new(Mutex::new(Vec::new()));
        let into = read.clone();
        let thread = thread::spawn(move || {
            let Some(mut pipe) = pipe else { return };
            let mut chunk = [0; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => return,
                    Ok(n) => into
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .extend_from_slice(&chunk[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => return,
                }
            }
        });
        Drain { read, thread }
    }

    fn done(&self) -> bool {
        self.thread.is_finished()
    }

    fn text(&self) -> String {
        let read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&read).into_owned()
    }
}

/// The command `cmd` behind the shield, and on record whether it is. `None`: the shield is off, or
/// it cannot be had here, and the command runs plainly. One that is up and fails for this command
/// is an error: nothing runs without the shield because of that.
fn shield(
    call: &Call<'_>,
    cmd: &str,
    cwd: Option<&Path>,
) -> Result<Option<theseus_shield::Joined>, ScriptError> {
    use theseus_shield::State;
    let without = match call.shield.settle() {
        State::Off => return Ok(None),
        State::Up => None,
        State::Down(why) => Some(why.to_string()),
        State::Trying => Some("It is still being tried.".to_owned()),
    };
    let record = |without: Option<&str>| {
        (call
            .ledger
            .record_shield(call.execution.id, call.seq, without))
        .map_err(ledger_error)
    };
    if let Some(why) = without {
        record(Some(&why))?;
        return Ok(None);
    }
    let home = home(call);
    let cwd = cwd.unwrap_or(&home);
    // said as it is without the shield
    let folder = std::fs::metadata(cwd).map_err(|e| io_error("sh", e))?;
    if !folder.is_dir() {
        return Err(io_error("sh", std::io::ErrorKind::NotADirectory.into()));
    }
    let run = (call.background.behind).get_or_init(|| theseus_shield::Run::with(call.shield));
    match run.sh(cmd, cwd, &home) {
        Some(Ok(joined)) => {
            record(None)?;
            Ok(Some(joined))
        }
        Some(Err(why)) => Err(not_begun(&why)),
        // turned off just now
        None => Ok(None),
    }
}

fn not_begun(why: &str) -> ScriptError {
    shielded(format!(
        "the command was not started, for the shield could not be raised over it: {}",
        why.trim_start_matches("bwrap: ")
    ))
}

pub fn sh(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let cmd = str_arg(args, 0, "sh(cmd)")?;
    let opts = args.get(1).cloned().unwrap_or(Value::Null);
    let timeout = opts
        .get("timeout")
        .and_then(Value::as_u64)
        .map_or(SH_TIMEOUT, Duration::from_millis);
    let given = opts.get("cwd").and_then(Value::as_str).map(|c| at(call, c));
    let cwd = given.or_else(|| call.dir.map(Path::to_path_buf));
    call.shield.make_ready();
    let before = folder::Before::of(&home(call));
    let mut behind = shield(call, cmd, cwd.as_deref())?;
    let mut plain = Command::new("sh");
    let command = match &mut behind {
        Some(joined) => &mut joined.command,
        None => {
            plain.arg("-c").arg(cmd).stdin(Stdio::null());
            if let Some(dir) = &cwd {
                plain.current_dir(dir);
            }
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut plain, 0);
            &mut plain
        }
    };
    command
        .env(crate::UNDER, call.execution.id.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| io_error("sh", e))?;
    let hold = match &behind {
        Some(_) => Hold::Behind,
        #[cfg(unix)]
        None => match Guard::over(child.id()) {
            Ok(guard) => Hold::Plain(guard),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io_error("sh", e));
            }
        },
        #[cfg(not(unix))]
        None => Hold::Plain,
    };
    let stdout = Drain::of(child.stdout.take());
    let stderr = Drain::of(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let mut pause = Duration::from_millis(1);
    let mut ended = None;
    // The shell may be done while something it left in the background still holds the pipes.
    let (timed_out, stopped) = loop {
        if ended.is_none() {
            ended = child.try_wait().map_err(|e| io_error("sh", e))?;
        }
        if ended.is_some() && stdout.done() && stderr.done() {
            break (false, false);
        }
        let stopped = (call.stopped)();
        if stopped || Instant::now() >= deadline {
            break (!stopped, stopped);
        }
        thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    };
    if timed_out || stopped {
        match hold {
            Hold::Behind => theseus_shield::kill(&mut child),
            #[cfg(unix)]
            Hold::Plain(guard) => drop(guard),
            #[cfg(not(unix))]
            Hold::Plain => {}
        }
        let _ = child.kill();
        let _ = child.wait();
        // A process that left the group may still hold the pipes; nobody waits for that one.
        let grace = Instant::now() + Duration::from_millis(500);
        while !(stdout.done() && stderr.done()) && Instant::now() < grace {
            thread::sleep(Duration::from_millis(5));
        }
    } else {
        #[cfg(unix)]
        if let Hold::Plain(guard) = hold {
            call.background.left.borrow_mut().extend(guard.dismiss());
        }
        if let Some(joined) = behind
            && !joined.began()
        {
            let said = stderr.text();
            return Err(not_begun(
                said.lines().last().unwrap_or("it does not say why"),
            ));
        }
    }
    // nobody saw what it changed: the files that changed or went meanwhile are named (CommandBack)
    let look = before.look(call.ledger, &home(call));
    call.ledger
        .record_look(call.execution.id, call.seq, &look)
        .map_err(ledger_error)?;
    let code = ended.and_then(|status| status.code());
    let (stdout, stderr) = (stdout.text(), stderr.text());
    if stopped {
        // The script never reads this: it is the journal's word on what the command came to.
        let mut said =
            "the command was killed when its run was stopped; what it did until then stands"
                .to_owned();
        for (pipe, text) in [("stdout", stdout), ("stderr", stderr)] {
            if !text.trim().is_empty() {
                said.push_str(&format!("; {pipe}: {}", text.trim_end()));
            }
        }
        return Err(ScriptError::new(crate::STOPPED, said));
    }
    Ok(json!({ "code": code, "stdout": stdout, "stderr": stderr, "timedOut": timed_out }))
}

pub fn memo_get(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let key = str_arg(args, 0, "memo.get(key)")?;
    Ok(call
        .ledger
        .memo_get(key)
        .map_err(ledger_error)?
        .unwrap_or(Value::Null))
}

pub fn memo_set(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let key = str_arg(args, 0, "memo.set(key)")?;
    let value = args.get(1).cloned().unwrap_or(Value::Null);
    call.ledger
        .memo_set(key, &value, call.execution.id, call.seq)
        .map_err(ledger_error)?;
    Ok(Value::Null)
}

/// Parses and checks citations. Every cite must parse and exist. Returns whether any cited
/// record comes from a dream.
fn check_cites(call: &Call<'_>, entry: &Value) -> Result<(Vec<Ref>, bool), ScriptError> {
    let raw = entry
        .get("cites")
        .and_then(Value::as_array)
        .ok_or_else(|| type_error("cites must be an array of refs"))?;
    if raw.is_empty() {
        return Err(ScriptError::new(
            "Uncited",
            "a log entry must cite at least one record",
        ));
    }
    let mut cites = Vec::with_capacity(raw.len());
    let mut dream = false;
    for c in raw {
        let r: Ref = c
            .as_str()
            .ok_or_else(|| type_error("each cite must be a string ref"))?
            .parse()
            .map_err(type_error)?;
        match call.ledger.origin_of(&r).map_err(ledger_error)? {
            None => return Err(ScriptError::new("Uncited", format!("{r} does not exist"))),
            Some(origin) => dream |= origin == Origin::Dream,
        }
        cites.push(r);
    }
    Ok((cites, dream))
}

fn append_log(
    call: &Call<'_>,
    kind: &str,
    entry: &Value,
    corrects: Option<EntryId>,
) -> Result<Value, ScriptError> {
    let text = entry
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| type_error("text must be a string"))?;
    if text.trim().is_empty() {
        return Err(type_error("text must not be empty"));
    }
    let (cites, dream) = check_cites(call, entry)?;
    let filled = fill_placeholders(call.ledger, text, &cites)?;
    let e = call.execution;
    let id = call
        .ledger
        .append_log(&NewLogEntry {
            execution: e.id,
            seq: call.seq,
            watch: if e.origin == Origin::Dream {
                "night"
            } else {
                "day"
            }
            .to_owned(),
            kind: kind.to_owned(),
            template: (filled != text).then(|| text.to_owned()),
            text: filled,
            cites,
            signer: match &e.model {
                Some(model) => format!("{} ({model})", e.role),
                None => e.role.clone(),
            },
            dream,
            corrects,
        })
        .map_err(ledger_error)?;
    Ok(json!(id.0))
}

/// Replaces each `{ref.field.path}` whose `ref` parses as a [`Ref`] with that field of the cited
/// record. Braces around anything that is not a ref stay as written. A placeholder naming an
/// uncited record or a missing field refuses the whole entry: a line is never half filled.
fn fill_placeholders(ledger: &Ledger, text: &str, cites: &[Ref]) -> Result<String, ScriptError> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            rest = &rest[open..];
            break;
        };
        let inner = &after[..close];
        let placeholder = inner
            .split_once('.')
            .and_then(|(r, path)| Some((r.parse::<Ref>().ok()?, path)));
        match placeholder {
            None => out.push_str(&rest[open..open + close + 2]),
            Some((r, path)) => {
                if !cites.contains(&r) {
                    return Err(ScriptError::new(
                        "Uncited",
                        format!("placeholder {{{inner}}} reads {r}, which the entry does not cite"),
                    ));
                }
                let record = ledger
                    .record(&r)
                    .map_err(ledger_error)?
                    .ok_or_else(|| ScriptError::new("Uncited", format!("{r} does not exist")))?;
                let value = path
                    .split('.')
                    .try_fold(&record, |v, key| match v {
                        Value::Array(items) => key.parse::<usize>().ok().and_then(|i| items.get(i)),
                        _ => v.get(key),
                    })
                    .ok_or_else(|| {
                        ScriptError::new("NoField", format!("{r} has no field {path:?}"))
                    })?;
                match value {
                    Value::String(s) => out.push_str(s),
                    other => out.push_str(&other.to_string()),
                }
            }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

pub fn log_write(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let entry = args.first().cloned().unwrap_or(Value::Null);
    let kind = entry
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !LOG_KINDS.contains(&kind) {
        return Err(type_error(format!("kind must be one of {LOG_KINDS:?}")));
    }
    append_log(call, kind, &entry, None)
}

pub fn log_correct(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let of = args
        .first()
        .and_then(Value::as_i64)
        .map(EntryId)
        .ok_or_else(|| type_error("log.correct(of) must be an entry id"))?;
    let original = call
        .ledger
        .log_entry(of)
        .map_err(ledger_error)?
        .ok_or_else(|| ScriptError::new("NotFound", format!("{of} does not exist")))?;
    append_log(
        call,
        &original.kind,
        &args.get(1).cloned().unwrap_or(Value::Null),
        Some(of),
    )
}

/// What is left before a budget binding this execution runs out: today's, and when it answers a
/// run's tool call, that run's and its Task's. The ledger meters tokens and money; the turn
/// budget is the loop's own, and wall time and host calls are not capped.
pub fn budget_remaining(call: &Call<'_>, _: &[Value]) -> Result<Value, ScriptError> {
    let run = call
        .ledger
        .run_of(call.execution.id)
        .map_err(ledger_error)?;
    let left = call.ledger.remaining(run).map_err(ledger_error)?;
    Ok(
        json!({ "tokens": left.tokens, "cost": left.cost, "wallTimeMs": null, "turns": null, "hostCalls": null }),
    )
}

pub fn sleep(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let ms = args
        .first()
        .and_then(Value::as_f64)
        .ok_or_else(|| type_error("sleep(ms) must be a number"))?;
    let until = Instant::now()
        + Duration::from_secs_f64((ms.max(0.0) / 1000.0).min(SLEEP_CAP.as_secs_f64()));
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(Value::Null);
        }
        if (call.stopped)() {
            return Err(ScriptError::new(
                crate::STOPPED,
                "woken when the run was stopped",
            ));
        }
        thread::sleep(left.min(Duration::from_millis(20)));
    }
}

pub fn date_now(_: &Call<'_>, _: &[Value]) -> Result<Value, ScriptError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Ok(json!(u64::try_from(now.as_millis()).unwrap_or(u64::MAX)))
}

fn random(len: usize) -> Result<Vec<u8>, ScriptError> {
    let mut bytes = vec![0u8; len];
    getrandom::fill(&mut bytes).map_err(|e| ScriptError::new("InternalError", e.to_string()))?;
    Ok(bytes)
}

pub fn random_seed(_: &Call<'_>, _: &[Value]) -> Result<Value, ScriptError> {
    let bytes = random(16)?;
    let words: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect();
    Ok(json!(words))
}

pub fn random_bytes(_: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let len = args
        .first()
        .and_then(Value::as_u64)
        .ok_or_else(|| type_error("byteLength must be a number"))?;
    let len = usize::try_from(len).unwrap_or(usize::MAX);
    if len > RANDOM_BYTES_CAP {
        return Err(ScriptError::new(
            "QuotaExceededError",
            format!("at most {RANDOM_BYTES_CAP} bytes"),
        ));
    }
    Ok(json!(random(len)?))
}

// ── canon ───────────────────────────────────────────────────────────────────────

fn canon<'a>(call: &Call<'a>) -> Result<&'a Canon, ScriptError> {
    call.canon.ok_or_else(|| {
        ScriptError::new(
            "NoCanon",
            "this execution reads no World; the engine was started without one",
        )
    })
}

fn concept<'a>(bundle: &'a Bundle, id: &str) -> Result<&'a Concept, ScriptError> {
    bundle
        .read(id)
        .ok_or_else(|| ScriptError::new("NotFound", format!("{id} is not a concept")))
}

fn status_name(status: Option<Status>) -> Option<&'static str> {
    status.map(|s| match s {
        Status::Draft => "draft",
        Status::Stable => "stable",
        Status::Deprecated => "deprecated",
    })
}

fn hit(c: &Concept) -> Value {
    json!({ "id": c.id.as_str(), "type": c.ty, "title": c.title, "description": c.description })
}

/// A concept a Task may serve: a Goal, or the Vision itself (charter article 2).
pub fn servable(c: &Concept) -> bool {
    (c.is_type("Goal") || c.is_vision()) && c.status != Some(Status::Deprecated)
}

/// The thread from a concept up to the Vision, as the script and `theseus why` see it.
pub fn thread_path(bundle: &Bundle, why: &Why) -> Value {
    let hops: Vec<Value> = why
        .hops
        .iter()
        .map(|hop| {
            let c = bundle.read(hop.to.as_str());
            json!({
                "rel": hop.rel,
                "to": hop.to.as_str(),
                "type": c.and_then(|c| c.ty.clone()),
                "title": c.and_then(|c| c.title.clone()),
            })
        })
        .collect();
    let end = match why.end {
        ThreadEnd::Vision => "vision",
        ThreadEnd::Unreached => "unreached",
        ThreadEnd::NoVision => "no_vision",
    };
    json!({
        "start": why.start.as_str(),
        "hops": hops,
        "end": end,
        "reachesVision": why.end == ThreadEnd::Vision,
    })
}

pub fn canon_read(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let id = str_arg(args, 0, "canon.read(id)")?;
    let c = concept(canon(call)?.bundle(), id)?;
    let relations: Vec<Value> = c
        .relations
        .iter()
        .map(|r| json!({ "rel": r.rel, "to": r.to.as_str() }))
        .collect();
    Ok(json!({
        "id": c.id.as_str(),
        "type": c.ty,
        "title": c.title,
        "description": c.description,
        "status": status_name(c.status),
        "horizon": c.horizon,
        "state": c.state,
        "relations": relations,
        "body": c.body(),
    }))
}

pub fn canon_search(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let q = str_arg(args, 0, "canon.search(q)")?;
    let opts = args.get(1).cloned().unwrap_or(Value::Null);
    let kind = opts.get("kind").and_then(Value::as_str);
    let limit = opts.get("limit").and_then(Value::as_u64).unwrap_or(20);
    let hits: Vec<Value> = canon(call)?
        .bundle()
        .search(q)
        .into_iter()
        .filter(|c| kind.is_none_or(|k| c.is_type(k)))
        .take(usize::try_from(limit).unwrap_or(usize::MAX))
        .map(hit)
        .collect();
    Ok(json!(hits))
}

pub fn canon_related(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let id = str_arg(args, 0, "canon.related(id)")?;
    let rel = args.get(1).and_then(Value::as_str);
    let bundle = canon(call)?.bundle();
    concept(bundle, id)?;
    let edges: Vec<Value> = bundle
        .related(id, rel)
        .into_iter()
        .map(|e| json!({ "from": e.from.as_str(), "rel": e.rel, "to": e.to.as_str() }))
        .collect();
    Ok(json!(edges))
}

pub fn canon_why(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let id = str_arg(args, 0, "canon.why(id)")?;
    let bundle = canon(call)?.bundle();
    let why = bundle
        .why(id)
        .ok_or_else(|| ScriptError::new("NotFound", format!("{id} is not a concept")))?;
    Ok(thread_path(bundle, &why))
}

/// Parses the `Change` a script passes to `canon.propose`.
fn parse_change(v: Option<&Value>) -> Result<Change, ScriptError> {
    let v = v.ok_or_else(|| type_error("canon.propose(change) needs a change"))?;
    Change::from_fields(|name| v.get(name).and_then(Value::as_str)).map_err(type_error)
}

pub fn canon_propose(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let change = parse_change(args.first())?;
    let rationale = str_arg(args, 1, "canon.propose(_, rationale)")?;
    let canon = canon(call)?;
    let checked = canon
        .check(&change)
        .map_err(|e| ScriptError::new("Rejected", e.to_string()))?;
    // by the record too: a page that no longer reads as a rule is still the page of one
    let rules = crate::keep::rules(call).map_err(|e| ScriptError::new("Rejected", e))?;
    let way = checked.way || rules.is_some_and(|r| r.get(change.target().as_str()).is_some());
    if way && call.author != ProposalAuthor::Captain {
        return Err(ScriptError::new(
            "Rejected",
            "how work is to be done from now on is for the person to say: only their own pick in a talk makes or drops a rule. Say in your report what you would keep",
        ));
    }
    let id = call
        .ledger
        .record_proposal(&NewProposal {
            execution: call.execution.id,
            seq: call.seq,
            target: change.target().to_string(),
            change: args[0].clone(),
            rationale: rationale.to_owned(),
            sovereign: checked.sovereign,
            author: call.author,
            // what this execution's `canon.*` reads, and so what the change was made against
            base: canon
                .bundle()
                .markdown(change.target().as_str())
                .map(str::to_owned),
        })
        .map_err(ledger_error)?;
    Ok(json!(id.to_string()))
}

// ── thread ──────────────────────────────────────────────────────────────────────

/// The Task the calling execution serves: execution → run → task.
fn current_task(
    call: &Call<'_>,
) -> Result<(theseus_ledger::Run, theseus_ledger::Task), ScriptError> {
    let id = call.execution.id;
    let run = call
        .ledger
        .run_of(id)
        .map_err(ledger_error)?
        .ok_or_else(|| {
            ScriptError::new(
                "Orphan",
                format!("{id} was not started by a run, so it serves no Task"),
            )
        })?;
    let run = call.ledger.run(run).map_err(ledger_error)?;
    let task = call.ledger.task(run.task).map_err(ledger_error)?;
    Ok((run, task))
}

pub fn thread_task(call: &Call<'_>, _: &[Value]) -> Result<Value, ScriptError> {
    let (run, task) = current_task(call)?;
    let why = call.canon.and_then(|canon| {
        let bundle = canon.bundle();
        bundle
            .why(&task.serves)
            .map(|why| thread_path(bundle, &why))
    });
    let agreed = call.ledger.agreed(task.id).map_err(ledger_error)?;
    let said: Vec<_> = agreed.brief.said.into_iter().map(|q| q.words).collect();
    Ok(json!({
        "id": task.id.to_string(),
        "title": task.title,
        "brief": { "said": said, "added": agreed.brief.added, "planned": agreed.planned },
        "serves": task.serves,
        "status": task.status.as_str(),
        "parent": task.parent.map(|p| p.to_string()),
        "role": task.role,
        "after": task.after.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "run": run.id.to_string(),
        "why": why,
    }))
}

/// `"task/N"` as a [`TaskId`].
fn task_ref(v: &Value) -> Option<TaskId> {
    v.as_str()?.strip_prefix("task/")?.parse().ok().map(TaskId)
}

/// Longest brief a Task may be offered with, in characters. Its crew is told all of it, so what
/// does not fit is refused here and never cut there.
pub const MAX_BRIEF: usize = 6_000;

/// The `brief` of a Task offered by a run of `parent` (Briefing.tla `Offer` and `Split`).
fn brief(call: &Call<'_>, parent: TaskId, given: &Value) -> Result<Brief, ScriptError> {
    let shape = || type_error("brief must be { said?: string[], added?: string[] }");
    if given.is_null() {
        return Ok(Brief::default());
    }
    let given = given.as_object().ok_or_else(shape)?;
    if given.keys().any(|k| k != "said" && k != "added") {
        return Err(shape());
    }
    let list = |key: &str| -> Result<Vec<String>, ScriptError> {
        let mut out = Vec::new();
        match given.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::Array(lines)) => {
                for line in lines {
                    let line = line.as_str().ok_or_else(shape)?;
                    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !line.is_empty() && !out.contains(&line) {
                        out.push(line);
                    }
                }
            }
            Some(_) => return Err(shape()),
        }
        Ok(out)
    };
    let (quotes, added) = (list("said")?, list("added")?);
    let too_long = |size: usize| {
        type_error(format!(
            "the brief is {size} characters long, and at most {MAX_BRIEF} fit: keep the conditions and leave the rest out. A quote brings the whole sentence or list it stands in; when that is too long, ask them to say it by itself"
        ))
    };
    let size = |lines: &[String]| lines.iter().map(|l| l.chars().count()).sum::<usize>();
    // before anything is looked up, however much a script sends
    let given = size(&quotes) + size(&added);
    if given > MAX_BRIEF {
        return Err(too_long(given));
    }
    let mut said: Vec<quote::Quote> = Vec::new();
    if !quotes.is_empty() {
        if !call.ledger.is_conversation(parent).map_err(ledger_error)? {
            return Err(type_error(
                "brief.said: you did not hear the talk, and what the person said goes along with every part by itself; put what you add in brief.added",
            ));
        }
        let spoken = call.ledger.spoken(parent).map_err(ledger_error)?;
        for words in quotes {
            let q = quote::find(&spoken, &words).ok_or_else(|| {
                let near = quote::nearest(&spoken, &words)
                    .map_or_else(String::new, |s| format!(" The nearest they said is {s:?}."));
                type_error(format!(
                    "brief.said: the person did not say {words:?} in this talk.{near} Copy their words exactly, one piece each, or put it in brief.added as yours"
                ))
            })?;
            // One line for each sentence or list, whole: a part of it may say the opposite.
            let within = |a: &quote::Quote, b: &quote::Quote| {
                a.message == b.message && b.at.0 <= a.at.0 && a.at.1 <= b.at.1
            };
            if !said.iter().any(|s| within(&q, s)) {
                said.retain(|s| !within(s, &q));
                said.push(q);
            }
        }
    }
    let said: Vec<Quoted> = said
        .into_iter()
        .map(|q| Quoted {
            pasted: q.pasted.is_some(),
            words: q.sentence,
            message: q.message,
        })
        .collect();
    let all = said.iter().map(|q| q.words.chars().count()).sum::<usize>() + size(&added);
    if all > MAX_BRIEF {
        return Err(too_long(all));
    }
    Ok(Brief { said, added })
}

/// What the model is told of the other cards, once `new` is offered in the conversation `talk`: those
/// it replaced, and those of earlier answers that are still open. A person who had work changed
/// starts the wrong one, or both, if the model forgets that the first is there.
fn other_offers(
    call: &Call<'_>,
    talk: TaskId,
    new: TaskId,
) -> Result<Option<String>, theseus_ledger::Error> {
    if !call.ledger.is_conversation(talk)? {
        return Ok(None);
    }
    let run = call.ledger.run_of(call.execution.id)?;
    let message = run
        .map(|r| call.ledger.message_of(r))
        .transpose()?
        .flatten();
    let here: Vec<TaskId> = match message {
        Some(m) => call.ledger.offers(m.id)?.iter().map(|t| t.id).collect(),
        None => Vec::new(),
    };
    let named = |t: &Task| format!("{} “{}”", t.id, t.title);
    let mut note = Vec::new();
    for old in call.ledger.replaced_by(new)? {
        let old = named(&call.ledger.task(old)?);
        note.push(format!(
            "{new} took the place of {old}, whose card is closed."
        ));
    }
    let open: Vec<String> = call
        .ledger
        .children(talk)?
        .iter()
        .filter(|t| t.status == TaskStatus::Proposed && !here.contains(&t.id))
        .map(named)
        .collect();
    if !open.is_empty() {
        note.push(format!(
            "Still open on earlier cards: {}. If {new} is one of these changed, offer it once more with `replaces: [that one, \"{new}\"]`, or they may start both.",
            open.join(", ")
        ));
    }
    Ok((!note.is_empty()).then(|| note.join(" ")))
}

pub fn thread_propose(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let new = args.first().cloned().unwrap_or(Value::Null);
    let title = new
        .get("title")
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| {
            type_error(
                "thread.propose needs { title: string, brief: { said?: string[], added?: string[] }, serves?: ConceptId, role?: string, after?: TaskId[], replaces?: TaskId | TaskId[] }",
            )
        })?;
    let role = match new.get("role") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_str()
                .filter(|r| !r.trim().is_empty())
                .ok_or_else(|| type_error("role must be a crew role's name"))?
                .to_owned(),
        ),
    };
    let tasks = |field: &str| -> Result<Vec<TaskId>, ScriptError> {
        let ids = match new.get(field) {
            None | Some(Value::Null) => return Ok(Vec::new()),
            Some(Value::Array(ids)) => ids.iter().collect(),
            Some(one) if field == "replaces" => vec![one],
            Some(_) => return Err(type_error(format!("{field} must be an array of TaskIds"))),
        };
        ids.into_iter()
            .map(|v| {
                let id = task_ref(v).ok_or_else(|| {
                    type_error(format!("{field}: {v} is not a TaskId (\"task/N\")"))
                })?;
                call.ledger.task(id).map(|_| id).map_err(|_| {
                    ScriptError::new("NotFound", format!("{field}: {id} does not exist"))
                })
            })
            .collect()
    };
    let (after, replaces) = (tasks("after")?, tasks("replaces")?);
    let (_, parent) = current_task(call)?;
    let serves = match new.get("serves") {
        None | Some(Value::Null) => parent.serves.clone(),
        Some(v) => v
            .as_str()
            .ok_or_else(|| type_error("serves must be a concept id"))?
            .to_owned(),
    };
    if let Some(canon) = call.canon {
        let c = concept(canon.bundle(), &serves)?;
        if !servable(c) {
            return Err(ScriptError::new(
                "NotServable",
                format!("{serves} is not a Goal or the Vision; a Task serves a Goal"),
            ));
        }
        if c.is_over() {
            return Err(ScriptError::new(
                "GoalOver",
                format!(
                    "{serves} was reached or dropped; serve a goal that is under way, or the Vision"
                ),
            ));
        }
    }
    let brief = brief(call, parent.id, new.get("brief").unwrap_or(&Value::Null))?;
    let id = call
        .ledger
        .create_task_with(
            &NewTask {
                title: title.to_owned(),
                serves,
                status: TaskStatus::Proposed,
                parent: Some(parent.id),
                created_by: Some((call.execution.id, call.seq)),
            },
            &Orders {
                role,
                after,
                brief,
                replaces,
            },
        )
        .map_err(ledger_error)?;
    if let Some(note) = other_offers(call, parent.id, id).map_err(ledger_error)? {
        call.note(note);
    }
    Ok(json!(id.to_string()))
}
