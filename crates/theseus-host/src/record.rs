//! What an earlier script gave back, opened again by its number (`spec/Folding.tla` `Reads`). A
//! result that was cut, or that the model is not shown any more, is all in the ledger; this is how
//! its own work reads it, some lines at a time.

use serde_json::{Value, json};
use theseus_ledger::{EntryKind, ExecutionId, Ledger, RunId};
use theseus_script::ScriptError;

use crate::effects::{current_task, ledger_error, type_error};
use crate::registry::Call;

/// The host function that reads it.
pub const READ: &str = "exec.read";

/// Lines given, unless the script asks for another number.
const LINES: usize = 200;
/// The most given at once, in characters. More would fill the room that leaving it out had made.
const LONG: usize = 8_000;
/// A longer line of a record goes on in the next, so that every part of it can be read.
const WIDE: usize = 1_000;
/// Lines shown before and after one that `find` found.
const AROUND: usize = 2;

/// The types it declares.
pub(crate) const TYPES: &str = "\
// What an earlier script of your work gave back, by its `ref` (\"exec/7\"): its return value, its error and its console, laid out in numbered lines. `find`: only the lines with this text, in any case, and two around each; without it, all from line `from` (1) on. `lines`: how many at most (200). `next`: read on from there with `from`; null: that was all. `why`: what that script was run for. It is what was so then: a file may have changed since.
interface ExecRecord { ref: string; why: string | null; status: string; at: string; text: string; total: number; next: number | null }
";

#[derive(Debug, PartialEq)]
struct Asked {
    id: ExecutionId,
    find: String,
    from: usize,
    lines: usize,
}

impl Asked {
    fn read(args: &[Value]) -> Result<Asked, ScriptError> {
        let shape = || {
            type_error(format!(
                "{READ} takes the `ref` of a script (\"exec/7\") and {{ find?: string; from?: number; lines?: number }}, numbers from 1"
            ))
        };
        let number = |s: &str| s.strip_prefix("exec/")?.parse().ok();
        let id = args.first().and_then(Value::as_str).and_then(number);
        let mut asked = Asked {
            id: ExecutionId(id.ok_or_else(shape)?),
            find: String::new(),
            from: 1,
            lines: LINES,
        };
        let given = match args.get(1) {
            None | Some(Value::Null) => return Ok(asked),
            Some(v) => v.as_object().ok_or_else(shape)?,
        };
        let count = |v: &Value| {
            let n = v.as_u64().and_then(|n| usize::try_from(n).ok());
            n.filter(|n| *n > 0).ok_or_else(shape)
        };
        for (key, v) in given.iter().filter(|(_, v)| !v.is_null()) {
            match key.as_str() {
                "find" => asked.find = v.as_str().ok_or_else(shape)?.to_lowercase(),
                "from" => asked.from = count(v)?,
                "lines" => asked.lines = count(v)?,
                _ => return Err(shape()),
            }
        }
        Ok(asked)
    }
}

/// `exec.read`.
pub(crate) fn read(call: &Call<'_>, args: &[Value]) -> Result<Value, ScriptError> {
    let asked = Asked::read(args)?;
    let (_, task) = current_task(call)?;
    let ledger = call.ledger;
    let id = asked.id;
    // The same words whether there is no such record or it is of other work.
    let not_yours = || {
        ScriptError::new(
            "NotFound",
            format!("{id} is no script of the work you are on"),
        )
    };
    let (run, call_id) = ledger
        .call_of(id)
        .map_err(ledger_error)?
        .ok_or_else(not_yours)?;
    if ledger.run(run).map_err(ledger_error)?.task != task.id {
        return Err(not_yours());
    }
    let record = ledger.execution(id).map_err(ledger_error)?;
    let Some(outcome) = &record.outcome else {
        return Err(ScriptError::new(
            "NotEnded",
            format!("{id} has not ended, so there is nothing to read yet"),
        ));
    };
    let all = lines(outcome);
    let (text, next) = page(&all, &asked);
    Ok(json!({
        "ref": id.to_string(),
        "why": why(ledger, run, &call_id).map_err(ledger_error)?,
        "status": record.status.to_string(),
        "at": record.ended_at,
        "text": text,
        "total": all.len(),
        "next": next,
    }))
}

/// What the model said that it ran the script of `call_id` for.
fn why(ledger: &Ledger, run: RunId, call_id: &str) -> theseus_ledger::Result<Option<String>> {
    let session = ledger.session(run)?;
    let mut calls = session
        .iter()
        .filter(|e| e.kind == EntryKind::Message && e.body["role"] == "assistant")
        .filter_map(|e| e.body["content"].as_array())
        .flatten();
    let call = calls.find(|c| c["type"] == "tool_call" && c["id"] == call_id);
    let why = call.and_then(|c| c["arguments"]["why"].as_str());
    Ok(why.map(str::to_owned))
}

/// How a script ended, laid out to be read: in JSON all output of a command is one line.
fn lines(outcome: &Value) -> Vec<String> {
    let mut out = Vec::new();
    match outcome["completion"].as_object() {
        Some(completion) => {
            for (name, value) in completion {
                lay(name, value, &mut out);
            }
        }
        None => lay("error", &outcome["error"], &mut out),
    }
    let console = outcome["console"].as_array().into_iter().flatten();
    let console: Vec<_> = console.filter_map(Value::as_str).collect();
    if !console.is_empty() {
        lay("console", &json!(console.join("\n")), &mut out);
    }
    out
}

/// `value` as lines, each part under the path that leads to it.
fn lay(path: &str, value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(parts) if !parts.is_empty() => {
            for (key, part) in parts {
                lay(&format!("{path}.{key}"), part, out);
            }
        }
        Value::Array(parts) if !parts.is_empty() => {
            for (i, part) in parts.iter().enumerate() {
                lay(&format!("{path}[{i}]"), part, out);
            }
        }
        Value::String(text) if text.contains('\n') => {
            out.push(format!("{path}:"));
            for line in text.lines() {
                wrap(line, out);
            }
        }
        Value::String(text) => wrap(&format!("{path}: {text}"), out),
        other => wrap(&format!("{path}: {other}"), out),
    }
}

fn wrap(line: &str, out: &mut Vec<String>) {
    let mut rest = line;
    while let Some((at, _)) = rest.char_indices().nth(WIDE) {
        out.push(rest[..at].to_owned());
        rest = &rest[at..];
    }
    out.push(rest.to_owned());
}

/// The lines asked for, each with its number, and where to read on.
fn page(all: &[String], asked: &Asked) -> (String, Option<usize>) {
    let found: Vec<bool> = all
        .iter()
        .map(|l| asked.find.is_empty() || l.to_lowercase().contains(&asked.find))
        .collect();
    let shown = |i: usize| {
        let near = i.saturating_sub(AROUND)..all.len().min(i + AROUND + 1);
        found[i] || (!asked.find.is_empty() && found[near].contains(&true))
    };
    let (mut text, mut long, mut given) = (String::new(), 0, 0);
    let mut last = None;
    for i in (asked.from - 1..all.len()).filter(|&i| shown(i)) {
        let mut line = format!("{} {}\n", i + 1, all[i]);
        if last.is_some_and(|last| last + 1 < i) {
            line.insert_str(0, "…\n");
        }
        long += line.chars().count();
        if given == asked.lines || long > LONG {
            return (text, Some(i + 1));
        }
        text.push_str(&line);
        given += 1;
        last = Some(i);
    }
    (text, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(o: Value) -> Asked {
        Asked::read(&[json!("exec/7"), o]).unwrap()
    }

    #[test]
    fn output_of_a_command_is_laid_out_in_lines() {
        let outcome = json!({ "status": "done", "console": ["one", "two"], "completion": { "return": {
            "a": { "code": 101, "stdout": "running\nFAILED\n", "stderr": "" }, "files": ["x.rs", "y.rs"], "none": [] } } });
        assert_eq!(
            lines(&outcome),
            [
                "return.a.code: 101",
                "return.a.stderr: ",
                "return.a.stdout:",
                "running",
                "FAILED",
                "return.files[0]: x.rs",
                "return.files[1]: y.rs",
                "return.none: []",
                "console:",
                "one",
                "two"
            ]
        );
        let failed =
            json!({ "status": "failed", "console": [], "error": { "name": "E", "message": "no" } });
        assert_eq!(lines(&failed), ["error.message: no", "error.name: E"]);
    }

    #[test]
    fn reading_on_gives_every_line_once_and_never_too_much() {
        let long = "한".repeat(2_500);
        let text: Vec<String> = (0..900).map(|i| format!("line {i}")).collect();
        let all = lines(&json!({ "completion": { "return": [text.join("\n"), long] } }));
        for lines in [1, 7, 200, 10_000] {
            let (mut from, mut read) = (Some(1), Vec::new());
            while let Some(at) = from {
                let (text, next) = page(&all, &asked(json!({ "from": at, "lines": lines })));
                assert!(text.chars().count() <= LONG);
                assert!(next.is_none_or(|n| n > at), "it goes on");
                read.extend(
                    text.lines()
                        .map(|l| l.split_once(' ').unwrap().1.to_owned()),
                );
                from = next;
            }
            assert_eq!(read, all);
        }
        assert_eq!(
            page(&all, &asked(json!({ "from": 99_999 }))),
            (String::new(), None)
        );
    }

    #[test]
    fn find_shows_what_is_around_and_where_something_is_left_out() {
        let text: Vec<String> = (1..=30).map(|i| format!("l{i}")).collect();
        let mut text = text.join("\n");
        text = text
            .replace("l9\n", "Database is LOCKED\n")
            .replace("l20\n", "locked again\n");
        let all = lines(&json!({ "completion": { "return": text } }));
        let (found, next) = page(&all, &asked(json!({ "find": "locked" })));
        let want = "8 l7\n9 l8\n10 Database is LOCKED\n11 l10\n12 l11\n…\n19 l18\n20 l19\n21 locked again\n22 l21\n23 l22\n";
        assert_eq!((found.as_str(), next), (want, None));
        assert_eq!(page(&all, &asked(json!({ "find": "nowhere" }))).0, "");
    }

    #[test]
    fn what_it_cannot_read_is_refused() {
        for args in [
            json!([]),
            json!([7]),
            json!(["task/7"]),
            json!(["exec/7#1"]),
            json!(["exec/7", "locked"]),
            json!(["exec/7", { "from": 0 }]),
            json!(["exec/7", { "lines": -1 }]),
            json!(["exec/7", { "grep": "x" }]),
        ] {
            assert!(Asked::read(args.as_array().unwrap()).is_err(), "{args}");
        }
    }
}
