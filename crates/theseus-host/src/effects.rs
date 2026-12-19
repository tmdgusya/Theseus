//! Host function handlers. Each runs after its intent is committed and before its outcome is.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use theseus_ledger::{EntryId, NewLogEntry, Origin, Ref};
use theseus_script::ScriptError;

use crate::registry::Call;

const SH_TIMEOUT: Duration = Duration::from_secs(600);
const SLEEP_CAP: Duration = Duration::from_secs(600);
const RANDOM_BYTES_CAP: usize = 65_536;
const LOG_KINDS: [&str; 5] = ["position", "event", "decision", "weather", "note"];

fn type_error(message: impl Into<String>) -> ScriptError {
    ScriptError::new("TypeError", message)
}

fn ledger_error(e: theseus_ledger::Error) -> ScriptError {
    ScriptError::new("LedgerError", e.to_string())
}

fn io_error(path: &str, e: std::io::Error) -> ScriptError {
    ScriptError::new("IoError", format!("{path}: {e}"))
}

fn str_arg<'a>(args: &'a [Value], i: usize, what: &str) -> Result<&'a str, ScriptError> {
    args.get(i)
        .and_then(Value::as_str)
        .ok_or_else(|| type_error(format!("{what} must be a string")))
}

/// Write to a sibling temp file, then rename: a crash leaves the old file or the new one.
fn write_atomically(path: &str, text: &str, call: &Call<'_>) -> Result<(), ScriptError> {
    let target = Path::new(path);
    let name = target
        .file_name()
        .ok_or_else(|| type_error(format!("{path} is not a file path")))?;
    let tmp = target.with_file_name(format!(
        ".{}.theseus-{}-{}.tmp",
        name.to_string_lossy(),
        call.execution.id.0,
        call.seq
    ));
    std::fs::write(&tmp, text).map_err(|e| io_error(path, e))?;
    std::fs::rename(&tmp, target).map_err(|e| io_error(path, e))
}

pub fn fs_read(_: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let path = str_arg(args, 0, "fs.read(path)")?;
    std::fs::read_to_string(path)
        .map(Value::String)
        .map_err(|e| io_error(path, e))
}

pub fn fs_list(_: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let pattern = str_arg(args, 0, "fs.list(glob)")?;
    let paths =
        glob::glob(pattern).map_err(|e| type_error(format!("bad glob {pattern:?}: {e}")))?;
    let mut found: Vec<String> = paths
        .filter_map(Result::ok)
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    found.sort();
    Ok(json!(found))
}

pub fn fs_write(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let path = str_arg(args, 0, "fs.write(path)")?;
    let text = str_arg(args, 1, "fs.write(_, text)")?;
    write_atomically(path, text, call)?;
    Ok(Value::Null)
}

pub fn fs_edit(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let path = str_arg(args, 0, "fs.edit(path)")?;
    let edits = args
        .get(1)
        .and_then(Value::as_array)
        .ok_or_else(|| type_error("fs.edit(_, edits) must be an array"))?;
    let mut text = std::fs::read_to_string(path).map_err(|e| io_error(path, e))?;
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
    write_atomically(path, &text, call)?;
    Ok(Value::Null)
}

pub fn sh(_: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let cmd = str_arg(args, 0, "sh(cmd)")?;
    let opts = args.get(1).cloned().unwrap_or(Value::Null);
    let timeout = opts
        .get("timeout")
        .and_then(Value::as_u64)
        .map_or(SH_TIMEOUT, Duration::from_millis);
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cwd) = opts.get("cwd").and_then(Value::as_str) {
        command.current_dir(cwd);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|e| io_error("sh", e))?;
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + timeout;
    let mut pause = Duration::from_millis(1);
    let (code, timed_out) = loop {
        if let Some(status) = child.try_wait().map_err(|e| io_error("sh", e))? {
            break (status.code(), false);
        }
        if Instant::now() >= deadline {
            #[cfg(unix)]
            let _ = Command::new("kill")
                .arg("-KILL")
                .arg(format!("-{}", child.id()))
                .status();
            let _ = child.kill();
            let _ = child.wait();
            break (None, true);
        }
        thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    };
    Ok(json!({
        "code": code,
        "stdout": stdout.join().unwrap_or_default(),
        "stderr": stderr.join().unwrap_or_default(),
        "timedOut": timed_out,
    }))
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
            text: text.to_owned(),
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

/// Budget accounting arrives with the crew layer; until then nothing is limited.
pub fn budget_remaining(_: &Call<'_>, _: &[Value]) -> Result<Value, ScriptError> {
    Ok(
        json!({ "tokens": null, "cost": null, "wallTimeMs": null, "turns": null, "hostCalls": null }),
    )
}

pub fn sleep(_: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let ms = args
        .first()
        .and_then(Value::as_f64)
        .ok_or_else(|| type_error("sleep(ms) must be a number"))?;
    thread::sleep(Duration::from_secs_f64(
        (ms.max(0.0) / 1000.0).min(SLEEP_CAP.as_secs_f64()),
    ));
    Ok(Value::Null)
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
