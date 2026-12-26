//! The card that asks whether a wish holds from now on: `keep` and `forget` of the bridge's table.
//! A rule is the person's own sentence. Everything a model may add to it, or may have taken for
//! their words, is checked here or shown on the card, for their pick is all that makes a rule.

use serde_json::Value;
use theseus_canon::{ALL_WORK, Way};
use theseus_genesis::{HeldRule, Rules, room};
use theseus_lang::Phrase;
use theseus_ledger::{KeptRule, Talk, TalkKind, TaskId, is_own};

use crate::bridge::Arg;
use crate::quote;
use crate::registry::Call;

/// Longest sentence kept as a rule, and longest text Theseus adds to one, in characters.
const SENTENCE: usize = 500;
const MEANS: usize = 300;
const WHEN: usize = 80;
/// So many words in a row say where a text comes from; fewer stand in any. A shorter text counts
/// whole, from so many letters on.
const RUN: usize = 4;
const TELLING: usize = 8;

/// That a pick writes to the repository, and where: some keep its history themselves.
fn commits(call: &Call<'_>) -> Option<Phrase> {
    let canon = call.canon?;
    let root = canon.bundle().root();
    let world = root.file_name()?.to_string_lossy();
    if theseus_canon::own_repository(root) {
        return Some(Phrase::of(|l| l.can.kept_in_git(&world)));
    }
    Some(Phrase::of(|l| match canon.branch() {
        Some(branch) => l.can.committed_to(&world, &branch),
        None => l.can.committed_loose(&world),
    }))
}

fn line(asked: &Value, field: &str, max: usize) -> Result<Option<String>, String> {
    let text = match &asked[field] {
        Value::Null => return Ok(None),
        Value::String(s) => s.split_whitespace().collect::<Vec<_>>().join(" "),
        _ => return Err(format!("`{field}` is a string")),
    };
    match text.chars().count() {
        0 => Ok(None),
        n if n > max => Err(format!(
            "`{field}` is {n} characters long; at most {max} fit"
        )),
        _ => Ok(Some(text)),
    }
}

/// The rule `asked` puts on a card, in the words of the person it answers.
pub(crate) fn keep(call: &Call<'_>, asked: &Value) -> Result<Arg, String> {
    let rules = rules(call)?.ok_or("there is no World to keep it in")?;
    let said = line(asked, "said", SENTENCE)?.ok_or("needs `said`, the words they said it in")?;
    let talk = conversation(call)?;
    let quote = heard(call, talk, &said)?;
    let length = quote.sentence.chars().count();
    if length > SENTENCE {
        return Err(format!(
            "the sentence it stands in is {length} characters long, and at most {SENTENCE} fit; ask them to say the rule by itself, in one sentence"
        ));
    }
    let when = line(asked, "when", WHEN)?.unwrap_or_else(|| ALL_WORK.to_owned());
    let when = when
        .strip_prefix("when ")
        .unwrap_or(&when)
        .trim_end_matches('.');
    let means = line(asked, "means", MEANS)?.filter(|m| !quote::same(m, &quote.sentence));
    let way = Way {
        said: quote.sentence,
        means,
        when: when.to_owned(),
        said_in: Some(quote.message.to_string()),
    };
    let replaces = match line(asked, "replaces", usize::MAX)? {
        Some(id) => Some(held(&rules, &id)?),
        None => None,
    };
    let others = rules.held.iter();
    let others = others.filter(|h| replaces.is_none_or(|r| r.id != h.id));
    let same = |w: &Way| (&w.said, &w.means, &w.when) == (&way.said, &way.means, &way.when);
    if let Some(h) = rules.held.iter().find(|h| same(&h.way)) {
        return Err(format!("they keep this rule already: {}", h.id));
    }
    room(others.map(|h| &h.way), &way).map_err(|full| {
        format!("{full} Ask them which rule to drop, or which one this takes the place of")
    })?;
    let read = read_in(call, talk, &way)?;
    let commits = commits(call);
    let note = Phrase::with(|lang| {
        let can = &lang.can;
        let pasted = quote.pasted.as_ref().map(|p| match *p == way.said {
            true => can.pasted_this.to_owned(),
            false => can.you_pasted(p),
        });
        let lines = [
            pasted,
            way.means.as_ref().map(|m| can.i_take_it(m)),
            replaces.map(|HeldRule { way, .. }| {
                let means = way.means.as_ref().map(|m| lang.page.taken_as(m));
                let means = means.map_or_else(String::new, |m| format!(" {m}"));
                can.takes_place(&format!("“{}”{means}", way.said))
            }),
            read.map(|from| match from {
                From::Pasted => can.also_pasted.to_owned(),
                From::File => can.also_in_file.to_owned(),
                From::Page => can.also_in_page.to_owned(),
            }),
            Some(can.keep_note.to_owned()),
            commits.as_ref().map(|to| to.is(lang).to_owned()),
        ];
        lines.into_iter().flatten().collect::<Vec<_>>().join("\n")
    });
    Ok(Arg {
        typed: way.said.clone(),
        called: Phrase::of(|l| match way.for_all_work() {
            true => l.can.in_all_work(&way.said),
            false => l.can.when(&way.when, &way.said),
        }),
        note: Some(note),
        keeps: Some(KeptRule {
            said: way.said,
            said_in: quote.message,
            means: way.means,
            when: way.when,
            replaces: replaces.map(|h| (h.id.to_string(), h.text.clone())),
        }),
        tells: None,
    })
}

/// A rule they keep, by its id.
pub(crate) fn rule(call: &Call<'_>, v: &Value) -> Result<Arg, String> {
    let rules = rules(call)?.ok_or("there is no World")?;
    let rule = held(&rules, v.as_str().unwrap_or_default().trim())?;
    Ok(Arg {
        typed: rule.id.to_string(),
        called: format!("“{}”", rule.way.said).into(),
        note: commits(call)
            .map(|to| Phrase::with(|lang| format!("{}\n{}", lang.can.forget_note, to.is(lang)))),
        ..Arg::default()
    })
}

/// The rules they picked, by the ledger; `None` without a World.
pub(crate) fn rules(call: &Call<'_>) -> Result<Option<Rules>, String> {
    let read = |c: &theseus_canon::Canon| Rules::read(call.ledger.reading(), c.bundle());
    call.canon.map(read).transpose().map_err(|e| e.to_string())
}

fn held<'r>(rules: &'r Rules, id: &str) -> Result<&'r HeldRule, String> {
    rules.get(id).ok_or_else(|| {
        let ids: Vec<_> = rules.held.iter().map(|h| h.id.to_string()).collect();
        let now = match ids.as_slice() {
            [] => "they keep none".to_owned(),
            some => format!("they keep {}", some.join(", ")),
        };
        format!("{id:?} is no rule they keep; {now}")
    })
}

/// The conversation this call answers in. A crew and a dream answer in none.
pub(crate) fn conversation(call: &Call<'_>) -> Result<TaskId, String> {
    let e = |e: theseus_ledger::Error| e.to_string();
    let run = call.ledger.run_of(call.execution.id).map_err(e)?;
    let message = match run {
        Some(run) => call.ledger.message_of(run).map_err(e)?,
        None => None,
    };
    let message = message.ok_or("only in a talk: a rule is theirs to make, never a crew's")?;
    Ok(message.conversation)
}

/// Where they said `words` themselves.
fn heard(call: &Call<'_>, talk: TaskId, words: &str) -> Result<quote::Quote, String> {
    let e = |e: theseus_ledger::Error| e.to_string();
    let spoken = call.ledger.spoken(talk).map_err(e)?;
    if let Some(q) = quote::find(&spoken, words) {
        return Ok(q);
    }
    let whole = |m: Talk| m.text.filter(|_| m.kind == TalkKind::Said);
    let mut messages = call
        .ledger
        .talk(talk)
        .map_err(e)?
        .into_iter()
        .filter_map(whole);
    Err(match messages.any(|text| quote::stands_in(&text, words)) {
        true => "these words are only in a longer text they pasted, so they count as read, not said. Ask them to say by itself, in a sentence, what is to hold, and quote that; what was pasted can go in `means`".into(),
        false => {
            let near = quote::nearest(&spoken, words);
            let near = near.map_or_else(String::new, |s| format!(" The nearest they said is {s:?}."));
            format!(
                "they did not say {words:?} in this talk.{near} Copy their words exactly; what you add goes in `means`"
            )
        }
    })
}

/// Where words that were read come from.
#[derive(Clone, Copy)]
enum From {
    Pasted,
    File,
    Page,
}

/// What Theseus read in this talk that has the words of `way` in it: a hint for whoever picks. It
/// misses a text that says the same in other words.
fn read_in(call: &Call<'_>, talk: TaskId, way: &Way) -> Result<Option<From>, String> {
    let e = |e: theseus_ledger::Error| e.to_string();
    let runs: Vec<String> = [Some(&way.said), way.means.as_ref()]
        .into_iter()
        .flatten()
        .flat_map(|text| {
            let words: Vec<&str> = text.split_whitespace().collect();
            let runs: Vec<_> = words
                .windows(RUN.min(words.len()))
                .map(|w| w.join(" "))
                .collect();
            runs
        })
        .filter(|run| run.chars().filter(|c| c.is_alphanumeric()).count() >= TELLING)
        .collect();
    let has = |text: &str| runs.iter().any(|run| quote::stands_in(text, run));
    for m in call.ledger.spoken(talk).map_err(e)? {
        let pasted = call.ledger.pasted(m.message).map_err(e)?;
        if pasted.iter().any(|t| !is_own(t) && has(t)) {
            return Ok(Some(From::Pasted));
        }
    }
    let read = call.ledger.read_in(talk).map_err(e)?;
    Ok(read
        .iter()
        .find(|(_, text)| has(text))
        .map(|(by, _)| match by.as_str() {
            "fs.read" => From::File,
            _ => From::Page,
        }))
}
