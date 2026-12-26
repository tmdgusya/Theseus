//! What goes on a card from a talk: words of the sovereign's, looked up in what they said, and what
//! Theseus adds. The brief of offered work is made of these (`spec/Briefing.tla`), and what is
//! passed on to a crew at work (`spec/PassedOn.tla`).

use serde_json::{Map, Value};
use theseus_ledger::{Brief, Quoted, Spoken};

use crate::quote;

/// Longest brief a Task may be offered with, in characters. Its crew is told all of it, so what
/// does not fit is refused here and never cut there.
pub const MAX_BRIEF: usize = 6_000;

/// The lines of a script's `said` or `added`: an array, or one string. `None`: it is neither.
pub(crate) fn lines(given: &Map<String, Value>, key: &str) -> Option<Vec<String>> {
    let all = match given.get(key) {
        None | Some(Value::Null) => return Some(Vec::new()),
        Some(Value::Array(lines)) => lines.as_slice(),
        Some(one) => std::slice::from_ref(one),
    };
    let mut out = Vec::new();
    for line in all {
        let line = line.as_str()?;
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !line.is_empty() && !out.contains(&line) {
            out.push(line);
        }
    }
    Some(out)
}

/// The sentences of the sovereign's that `quotes` stand in, each once; an error says which of them
/// they did not say. A sentence or a list goes whole: a part of it may say the opposite.
pub(crate) fn quoted(spoken: &[Spoken], quotes: &[String]) -> Result<Vec<quote::Quote>, String> {
    let mut said: Vec<quote::Quote> = Vec::new();
    for words in quotes {
        let q = quote::find(spoken, words).ok_or_else(|| {
            let near = quote::nearest(spoken, words);
            let near =
                near.map_or_else(String::new, |s| format!(" The nearest they said is {s:?}."));
            format!(
                "the person did not say {words:?} in this talk.{near} Copy their words exactly, one piece each, or put it in `added` as yours"
            )
        })?;
        let within = |a: &quote::Quote, b: &quote::Quote| {
            a.message == b.message && b.at.0 <= a.at.0 && a.at.1 <= b.at.1
        };
        if !said.iter().any(|s| within(&q, s)) {
            said.retain(|s| !within(s, &q));
            said.push(q);
        }
    }
    Ok(said)
}

/// What a card shows of `said` and `added`.
pub(crate) fn brief(said: Vec<quote::Quote>, added: Vec<String>) -> Brief {
    let quoted = |q: quote::Quote| Quoted {
        pasted: q.pasted.is_some(),
        words: q.sentence,
        message: q.message,
    };
    Brief {
        said: said.into_iter().map(quoted).collect(),
        added,
    }
}

fn length<'a>(lines: impl IntoIterator<Item = &'a str>) -> usize {
    lines.into_iter().map(|l| l.chars().count()).sum()
}

/// Refuses what is longer than `most` characters, and says what to take out. Nothing is ever cut:
/// the sovereign would agree to words that the crew never hears.
pub(crate) fn fits<'a>(
    said: impl IntoIterator<Item = &'a str> + Clone,
    added: &'a [String],
    most: usize,
) -> Result<(), String> {
    /// Of the longest line, in characters: enough to know it by.
    const START: usize = 60;
    let added = added.iter().map(String::as_str);
    let (quotes, own) = (length(said.clone()), length(added.clone()));
    let size = quotes + own;
    if size <= most {
        return Ok(());
    }
    let longest = said.into_iter().chain(added);
    let longest = longest
        .max_by_key(|l| l.chars().count())
        .unwrap_or_default();
    let start: String = longest.chars().take(START).collect();
    Err(format!(
        "it is {size} characters long and at most {most} fit, so take out {} or more. `said` has {quotes} of them, `added` {own}; the longest line has {} and begins {start:?}. Keep, in short lines of `added`, what was settled and what the result will be judged by, and quote only the words that set a condition. A quote brings the whole sentence or list it stands in; when that is too long, ask them to say it by itself. The crew can read the rest in the talk",
        size - most,
        longest.chars().count()
    ))
}
