//! One step of a crew in plain words: what its script read, ran and changed, told from the journal.
//! The journal keeps a hash of what a call was asked, not the words. A word is told only when the
//! script has it and its hash is that of the call; otherwise the step says "a file" or "a command".

use std::collections::HashMap;

use rusqlite::Connection;
use serde_json::{Map, Value, json};
use theseus_lang::{Lang, Phrase};
use theseus_ledger::{ExecutionId, Status, args_hash, changes_in, revealed};

use crate::changed::named;
use crate::reader::{collect, parse, short};

/// Files named in a sentence.
const NAMES: usize = 3;
/// Longest a command is quoted in a sentence, in characters.
const COMMAND: usize = 60;
/// Most lines of one command's output that are shown: its beginning, and its end.
const OUTPUT: (usize, usize) = (40, 160);
/// Most names a script's words and lists are looked through for.
const WORDS: usize = 4_000;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Did {
    Read(Option<String>),
    Looked,
    /// A file, and how much of it changed.
    Changed(String, Phrase),
    /// A command, and what is to be said of its end.
    Ran(Option<String>, Option<Phrase>),
    Knowledge,
    /// The talk the work came from.
    Talk,
    Proposed,
    Noted(Phrase),
    /// A call that failed: what was tried, and what was in the way.
    Could(Tried, Phrase),
}

/// What a call that failed was for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Tried {
    Read,
    Look,
    Change,
    Run,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Step {
    pub id: ExecutionId,
    pub status: Status,
    pub did: Vec<Did>,
    /// What it is at now, and since when, in Unix seconds.
    pub now: Option<(Phrase, i64)>,
    /// Why its script failed.
    pub failed: Option<Phrase>,
    /// It asked, reported or split the work, which is told by itself.
    pub told: bool,
    /// It asked before it did anything else.
    pub asked_first: bool,
}

/// A call as the journal has it, without what may be long.
struct Call {
    seq: u32,
    name: String,
    hash: String,
    done: bool,
    at: i64,
    error: Option<(String, String)>,
    code: Option<i64>,
    late: bool,
}

/// The calls of `id`, of which SQL that ends the question may leave some out.
fn calls(conn: &Connection, id: ExecutionId, end: &str) -> rusqlite::Result<Vec<Call>> {
    collect(
        conn,
        &format!(
            "SELECT seq, fn, args_hash, state = 'done', CAST(strftime('%s', at) AS INTEGER),
               json_extract(result, '$.err.name'),
               coalesce(json_extract(result, '$.err.message'), ''),
               CASE fn WHEN 'sh' THEN json_extract(result, '$.ok.code') END,
               coalesce(CASE fn WHEN 'sh' THEN json_extract(result, '$.ok.timedOut') END, 0)
             FROM journal WHERE execution_id = ?1 ORDER BY {end}"
        ),
        [id.0],
        |r| {
            let error: Option<String> = r.get(5)?;
            Ok(Call {
                seq: r.get(0)?,
                name: r.get(1)?,
                hash: r.get(2)?,
                done: r.get(3)?,
                at: r.get(4)?,
                error: error.zip(r.get(6)?),
                code: r.get(7)?,
                late: r.get(8)?,
            })
        },
    )
}

/// What the calls of `id` may have been asked, by the hash of it.
struct Words(HashMap<String, String>);

impl Words {
    fn of(conn: &Connection, id: ExecutionId, code: &str) -> rusqlite::Result<Words> {
        let mut out = HashMap::new();
        for (word, options) in quoted(code).into_iter().take(WORDS) {
            if let Some(o) = options {
                out.insert(args_hash(&[json!(word), o]), word.clone());
            }
            out.insert(args_hash(&[json!(word)]), word);
        }
        // a script reads what it found: the names a list came back with
        let listed: Vec<String> = collect(
            conn,
            &format!(
                "SELECT e.value FROM journal j, json_each(j.result, '$.ok') e
                 WHERE j.execution_id = ?1 AND j.fn = 'fs.list' AND j.state = 'done'
                   AND e.type = 'text' LIMIT {WORDS}"
            ),
            [id.0],
            |r| r.get(0),
        )?;
        out.extend(listed.into_iter().map(|w| (args_hash(&[json!(w)]), w)));
        Ok(Words(out))
    }

    fn asked(&self, call: &Call) -> Option<String> {
        self.0.get(&call.hash).cloned()
    }
}

/// The text literals of a script, each with the object literal that follows it as an argument.
/// What is misread here has another hash than the call and is never shown.
fn quoted(code: &str) -> Vec<(String, Option<Value>)> {
    let mut out: Vec<(String, Option<Value>)> = Vec::new();
    let mut rest = code;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("//") {
            rest = rest.find('\n').map_or("", |i| &rest[i..]);
        } else if rest.starts_with("/*") {
            rest = rest[2..].find("*/").map_or("", |i| &rest[i + 4..]);
        } else if matches!(c, '"' | '\'' | '`') {
            let Some((word, after)) = literal(rest) else {
                break;
            };
            rest = after;
            let next = after.trim_start();
            let options = next.strip_prefix(',').map(str::trim_start);
            out.push((word, options.and_then(object).map(|(o, _)| o)));
        } else {
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// The text literal `code` begins with, and what follows it.
fn literal(code: &str) -> Option<(String, &str)> {
    let mut chars = code.char_indices();
    let (_, quote) = chars.next()?;
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        if c == quote {
            return Some((out, &code[i + 1..]));
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()?.1 {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            '\n' => {}
            'u' => {
                let (from, first) = chars.next()?;
                let digits = match first {
                    '{' => chars.by_ref().map(|(_, c)| c).take_while(|c| *c != '}'),
                    _ => {
                        let hex = code.get(from..from + 4)?;
                        chars.nth(2)?;
                        let c = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32);
                        out.push(c?);
                        continue;
                    }
                };
                let hex: String = digits.collect();
                let c = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32);
                out.push(c?);
            }
            other => out.push(other),
        }
    }
    None
}

/// The flat object literal `code` begins with: names, and texts, numbers or yes and no.
fn object(code: &str) -> Option<(Value, &str)> {
    let mut rest = code.strip_prefix('{')?.trim_start();
    let mut out = Map::new();
    loop {
        if let Some(after) = rest.strip_prefix('}') {
            return Some((Value::Object(out), after));
        }
        let (name, after) = match rest.starts_with(['"', '\'']) {
            true => literal(rest)?,
            false => {
                let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
                (rest[..end].to_owned(), &rest[end..])
            }
        };
        let after = after.trim_start().strip_prefix(':')?.trim_start();
        let (value, after) = match after.starts_with(['"', '\'', '`']) {
            true => literal(after).map(|(text, after)| (Value::String(text), after))?,
            false => {
                let end = after.find([',', '}', '\n'])?;
                let text = after[..end].trim().replace('_', "");
                (serde_json::from_str(&text).ok()?, &after[end..])
            }
        };
        out.insert(name, value);
        rest = after.trim_start();
        rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
    }
}

/// `text` on one line, safe to show.
fn line(text: &str) -> String {
    revealed(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The first line of what went wrong.
fn first(text: &str) -> String {
    let said = text.lines().find(|l| !l.trim().is_empty());
    short(&line(said.unwrap_or_default()), 160)
}

fn did(
    call: &Call,
    words: &Words,
    changed: &HashMap<String, Phrase>,
    path: Option<&String>,
) -> Option<Did> {
    let word = || words.asked(call).map(|w| line(&w));
    let tried = match call.name.as_str() {
        "fs.read" => Some(Tried::Read),
        "fs.list" => Some(Tried::Look),
        "fs.write" | "fs.edit" => Some(Tried::Change),
        "sh" => Some(Tried::Run),
        _ => None,
    };
    if let Some((name, message)) = &call.error {
        let why = match name.as_str() {
            "NotGranted" | "Denied" => Phrase::of(|l| l.step.may_not),
            _ => first(message).into(),
        };
        return Some(Did::Could(tried?, why));
    }
    Some(match call.name.as_str() {
        "fs.read" => Did::Read(word()),
        "fs.list" => Did::Looked,
        "fs.write" | "fs.edit" => {
            let path = path?;
            Did::Changed(
                revealed(path),
                changed.get(path).cloned().unwrap_or_default(),
            )
        }
        "sh" => {
            let end = match (call.late, call.code) {
                (true, _) => Some(Phrase::of(|l| l.step.too_long)),
                (_, Some(0)) => None,
                (_, Some(n)) => Some(Phrase::of(|l| l.step.ended_with(&n))),
                _ => Some(Phrase::of(|l| l.step.cut_short)),
            };
            Did::Ran(word(), end)
        }
        name if name.starts_with("canon.propose") => Did::Proposed,
        name if name.starts_with("canon.") => Did::Knowledge,
        "thread.talk" => Did::Talk,
        _ => return None,
    })
}

fn code_of(
    conn: &Connection,
    id: ExecutionId,
) -> rusqlite::Result<(String, Status, Option<Value>)> {
    conn.query_row(
        "SELECT code, status, outcome FROM executions WHERE id = ?1",
        [id.0],
        |r| {
            let outcome: Option<String> = r.get(2)?;
            let outcome = outcome.and_then(|o| serde_json::from_str(&o).ok());
            Ok((r.get(0)?, parse(1, &r.get::<_, String>(1)?)?, outcome))
        },
    )
}

/// The step `id`, as far as the ledger has it.
pub(crate) fn read(conn: &Connection, id: ExecutionId) -> rusqlite::Result<Step> {
    let (code, status, outcome) = code_of(conn, id)?;
    let calls = calls(conn, id, "seq")?;
    let words = Words::of(conn, id, &code)?;
    let writes = |c: &Call| matches!(c.name.as_str(), "fs.write" | "fs.edit");
    let (mut paths, mut changed) = (HashMap::new(), HashMap::new());
    if calls.iter().any(writes) {
        paths = collect(
            conn,
            "SELECT seq, path FROM file_changes WHERE execution_id = ?1",
            [id.0],
            |r| Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?)),
        )
        .unwrap_or_default()
        .into_iter()
        .collect();
        if let Ok(c) = changes_in(conn, id) {
            changed = c.files.iter().map(named).collect();
        }
    }
    let noted: Vec<Phrase> = match calls.iter().any(|c| c.name == "log.write") {
        true => {
            let words = theseus_ledger::words_column(conn, "logbook")?;
            let sql =
                format!("SELECT text, {words} FROM logbook WHERE execution_id = ?1 ORDER BY id");
            collect(conn, &sql, [id.0], |r| {
                Ok(Phrase::recorded(
                    r.get(0)?,
                    r.get::<_, Option<String>>(1)?.as_deref(),
                ))
            })?
        }
        false => Vec::new(),
    };
    let speaks =
        |c: &Call| c.name == "petition.ask" || c.name == "report" || c.name.starts_with("task.");
    let asked = calls.iter().position(|c| c.name == "petition.ask");
    let mut out = Vec::new();
    for c in calls.iter().filter(|c| c.done) {
        let one = did(c, &words, &changed, paths.get(&c.seq));
        // a file written twice in one step is told once
        if let Some(one) = one.filter(|d| !matches!(d, Did::Changed(..)) || !out.contains(d)) {
            out.push(one);
        }
    }
    out.extend(
        noted
            .iter()
            .map(|t| Did::Noted(Phrase::with(|lang| line(t.is(lang))))),
    );
    let now = calls
        .last()
        .filter(|c| !c.done && status == Status::Running);
    let error = outcome.as_ref().and_then(|o| o.get("error"));
    Ok(Step {
        id,
        status,
        did: out,
        now: now.map(|c| (doing(c, &words), c.at)),
        failed: error.map(|e| match e["message"].as_str() {
            Some(message) => first(message).into(),
            None => Phrase::of(|l| l.step.script_failed),
        }),
        told: calls.iter().any(speaks)
            || outcome
                .as_ref()
                .is_some_and(|o| o["completion"]["report"].is_object()),
        asked_first: asked.is_some_and(|i| {
            let before = calls[..i].iter().filter(|c| c.done);
            before
                .filter_map(|c| did(c, &words, &changed, paths.get(&c.seq)))
                .count()
                == 0
        }),
    })
}

/// What the step `id`, which runs, is at now, and since when. It is asked again after every
/// commit, so it looks at the last call and no other.
pub(crate) fn now(conn: &Connection, id: ExecutionId) -> rusqlite::Result<Option<(Phrase, i64)>> {
    let last = calls(conn, id, "seq DESC LIMIT 1")?;
    let Some(call) = last.first().filter(|c| !c.done) else {
        return Ok(None);
    };
    let (code, ..) = code_of(conn, id)?;
    Ok(Some((doing(call, &Words::of(conn, id, &code)?), call.at)))
}

/// What a call that has not come back is at.
fn doing(call: &Call, words: &Words) -> Phrase {
    let word = words.asked(call).map(|w| short(&line(&w), COMMAND));
    Phrase::with(|lang| {
        let t = &lang.step;
        match (call.name.as_str(), &word) {
            ("sh", Some(command)) => t.running(command),
            ("sh", None) => t.running_one.to_owned(),
            ("fs.read", Some(file)) => t.reading(file),
            ("fs.read", None) => t.reading_one.to_owned(),
            ("fs.list", _) => t.looking.to_owned(),
            ("fs.write" | "fs.edit", _) => t.changing.to_owned(),
            ("sleep", _) => t.waiting.to_owned(),
            ("petition.ask", _) => t.asking.to_owned(),
            ("thread.talk", _) => t.talk_doing.to_owned(),
            _ => t.at_work.to_owned(),
        }
    })
}

/// `a, b and 3 more files`; those without a name are counted.
fn files(names: &[Option<String>], lang: Lang) -> String {
    let mut known: Vec<&String> = Vec::new();
    for name in names.iter().flatten() {
        if !known.contains(&name) {
            known.push(name);
        }
    }
    let unknown = names.iter().filter(|n| n.is_none()).count();
    let all = known.len() + unknown;
    let some: Vec<&str> = known.iter().take(NAMES).map(|n| n.as_str()).collect();
    match (some.len(), all - some.len()) {
        (0, 1) => lang.step.file.to_owned(),
        (0, n) => lang.step.files(n),
        (_, 0) => some.join(", "),
        (_, n) => lang.step.and_files(&some.join(", "), n),
    }
}

impl Step {
    /// What it did, a phrase each: `read a.md, b.md`, `ran npm test: ended with 1`.
    pub fn phrases(&self, lang: Lang) -> Vec<String> {
        let t = &lang.step;
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(did) = self.did.get(at) {
            let same = |d: &&Did| std::mem::discriminant(*d) == std::mem::discriminant(did);
            let run = self.did[at..].iter().take_while(same).count();
            let group = &self.did[at..at + run];
            at += run;
            match did {
                Did::Read(_) => {
                    let names = group.iter().map(|d| match d {
                        Did::Read(name) => name.clone(),
                        _ => None,
                    });
                    let names = files(&names.collect::<Vec<_>>(), lang);
                    out.push(t.read(&names));
                }
                Did::Looked => out.push(t.looked.into()),
                Did::Changed(..) => {
                    let names: Vec<String> = group
                        .iter()
                        .filter_map(|d| match d {
                            Did::Changed(path, note) => Some(format!("{path} {}", note.is(lang))),
                            _ => None,
                        })
                        .collect();
                    let more = names.len().saturating_sub(NAMES);
                    let some = names[..names.len() - more].join(", ");
                    let some = some.trim_end();
                    out.push(match more {
                        0 => t.changed(&some),
                        more => t.changed_more(&some, &more),
                    });
                }
                Did::Ran(..) => out.extend(group.iter().filter_map(|d| match d {
                    Did::Ran(command, end) => Some(ran(command.as_deref(), end.as_ref(), lang)),
                    _ => None,
                })),
                Did::Knowledge => out.push(t.knowledge.into()),
                Did::Talk => out.push(t.talk.into()),
                Did::Proposed => out.push(t.proposed.into()),
                Did::Noted(_) => out.extend(group.iter().filter_map(|d| match d {
                    Did::Noted(text) => Some(t.noted(&text.is(lang))),
                    _ => None,
                })),
                Did::Could(..) => out.extend(group.iter().filter_map(|d| match d {
                    Did::Could(what, why) => Some(could_not(*what, why, lang)),
                    _ => None,
                })),
            }
        }
        if let Some(why) = &self.failed {
            out.push(t.failed(&why.is(lang)));
        }
        if out.is_empty() && !self.told && self.now.is_none() && self.status == Status::Done {
            out.push(t.worked_out.into());
        }
        out
    }
}

fn ran(command: Option<&str>, end: Option<&Phrase>, lang: Lang) -> String {
    let command = command.map_or_else(|| lang.step.command.to_owned(), |c| short(c, COMMAND));
    match end {
        Some(end) => lang.step.ran_until(&command, &end.is(lang)),
        None => lang.step.ran(&command),
    }
}

fn could_not(what: Tried, why: &Phrase, lang: Lang) -> String {
    let (t, why) = (&lang.step, &why.is(lang));
    match what {
        Tried::Read => t.no_read(why),
        Tried::Look => t.no_look(why),
        Tried::Change => t.no_change(why),
        Tried::Run => t.no_run(why),
    }
}

/// What an unfolded step shows under its sentence, a row each.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Detail {
    /// What it did, whole.
    Did(Phrase),
    /// A line a command printed.
    Printed(String),
    /// How much of it is left out.
    Cut(usize),
}

/// Everything a step did, whole, with what its commands printed.
pub(crate) fn details(conn: &Connection, step: &Step) -> rusqlite::Result<Vec<Detail>> {
    let (code, ..) = code_of(conn, step.id)?;
    let words = Words::of(conn, step.id, &code)?;
    let printed: HashMap<u32, String> = collect(
        conn,
        "SELECT seq, coalesce(result ->> '$.ok.stdout', '') || coalesce(result ->> '$.ok.stderr', '')
         FROM journal WHERE execution_id = ?1 AND fn = 'sh' AND state = 'done'
           AND json_type(result, '$.err') IS NULL",
        [step.id.0],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?
    .into_iter()
    .collect();
    let mut out = Vec::new();
    for c in calls(conn, step.id, "seq")?.iter().filter(|c| c.done) {
        if c.name == "fs.read" && c.error.is_none() {
            let name = words.asked(c).map(|w| line(&w));
            out.push(Detail::Did(Phrase::of(|l| match &name {
                Some(name) => l.step.read(name),
                None => l.step.read(&l.step.file),
            })));
        }
        let Some(text) = printed.get(&c.seq).filter(|_| c.name == "sh") else {
            continue;
        };
        let command = match words.asked(c) {
            Some(command) => format!("$ {}", revealed(&command).trim()).into(),
            None => Phrase::of(|l| format!("$ {}", l.step.command)),
        };
        out.push(Detail::Did(command));
        let lines: Vec<&str> = text.trim_end().lines().collect();
        let (head, tail) = OUTPUT;
        let cut = lines.len().saturating_sub(head + tail);
        for (i, l) in lines.iter().enumerate() {
            if cut > 0 && i == head {
                out.push(Detail::Cut(cut));
            }
            if cut == 0 || i < head || i >= head + cut {
                out.push(Detail::Printed(revealed(l)));
            }
        }
        if let Some(n) = c.code.filter(|n| *n != 0) {
            out.push(Detail::Did(Phrase::of(|l| l.step.it_ended(&n))));
        }
    }
    for did in &step.did {
        out.extend(match did {
            Did::Changed(path, note) => Some(Detail::Did(Phrase::with(|lang| {
                lang.step.changed(&format!("{path} {}", note.is(lang)))
            }))),
            Did::Could(what, why) => Some(Detail::Did(Phrase::with(|lang| {
                could_not(*what, why, lang)
            }))),
            Did::Noted(text) => Some(Detail::Did(Phrase::with(|lang| {
                lang.step.noted(&text.is(lang))
            }))),
            _ => None,
        });
    }
    out.extend(
        step.failed
            .iter()
            .map(|why| Detail::Did(Phrase::with(|lang| lang.step.failed(&why.is(lang))))),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_of_a_script_are_found_with_their_options() {
        let code = "// it's a note\nconst a = await fs.read('a \\'b\\'.md');\n\
            await sh(\"npm test\", { timeout: 60_000, cwd: 'web' });\n\
            for (const f of [`x.md`, \"\\u00e9.md\"]) await fs.read(f);";
        let found = quoted(code);
        let words: Vec<&str> = found.iter().map(|(w, _)| w.as_str()).collect();
        assert_eq!(words, ["a 'b'.md", "npm test", "web", "x.md", "é.md"]);
        assert_eq!(found[1].1, Some(json!({ "timeout": 60000, "cwd": "web" })));
    }

    #[test]
    fn a_step_is_told_in_phrases_and_what_is_not_known_is_counted() {
        let read = |n: &str| Did::Read(Some(n.to_owned()));
        let step = Step {
            id: ExecutionId(1),
            status: Status::Done,
            did: vec![
                read("a"),
                read("b"),
                read("c"),
                Did::Read(None),
                read("a"),
                Did::Ran(Some("npm test".into()), Some("ended with 1".into())),
                Did::Changed("x.md".into(), "+1 -2".into()),
            ],
            now: None,
            failed: None,
            told: false,
            asked_first: false,
        };
        assert_eq!(
            step.phrases(Lang::En),
            [
                "read a, b, c and 1 more file",
                "ran npm test: ended with 1",
                "changed x.md +1 -2"
            ]
        );
    }
}
