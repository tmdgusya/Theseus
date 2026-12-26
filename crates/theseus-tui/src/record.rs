//! What the engine wrote in the logbook, as the bridge shows it. The entry itself is a record and
//! stays as it was written: its ids stand beside it, and `/why log/N` has it word for word.

use std::borrow::Cow;
use std::fmt::Display;

use theseus_canon::Bundle;
use theseus_lang::Lang;
use theseus_ledger::{ALTERED, ProposalId, Ref, TaskStatus};

use crate::reader::{Cite, Entry, Signer, Snapshot};
use crate::why;

/// Who signs what the engine writes down at the user's word (`theseus`'s `OPERATOR`).
const OPERATOR: &str = "operator";

/// An entry in plain words.
pub(crate) struct Plain {
    pub text: String,
    /// The user did it, and signs for it; otherwise the engine tells what came of it.
    pub yours: bool,
}

/// `e` in plain words, if the engine wrote it about something the user decided.
pub(crate) fn plainly(e: &Entry, snap: &Snapshot, bundle: &Bundle, lang: Lang) -> Option<Plain> {
    let engine = match &e.signer {
        Signer::Captain => true,
        Signer::Crew(who) => who == OPERATOR,
    };
    let [Cite::Ref(of)] = e.cites.as_slice() else {
        return None;
    };
    if !engine {
        return None;
    }
    match of {
        Ref::Petition(id) => {
            e.text
                .strip_prefix(&format!("Captain's decision on {id} "))?;
            let p = snap.petition(*id)?;
            let answer = p.answer.as_deref()?;
            Some(Plain {
                text: lang.record.answered(&p.question.is(lang).trim(), &answer),
                yours: true,
            })
        }
        Ref::Proposal(id) => {
            let called = |page: &str| {
                let own = snap.titles.get(id).filter(|(target, _)| target == page);
                let own = own.and_then(|(_, title)| title.as_deref());
                own.or_else(|| Some(why::title(bundle.read(page)?)))
                    .map(|title| format!("“{title}”"))
            };
            change(*id, &e.text, &called, lang)
        }
        _ => None,
    }
}

/// Why a change is proposed, in `lang` where the engine gives the reason. A crew's own reason
/// reads as it wrote it.
pub(crate) fn reason(why: &str, lang: Lang) -> Cow<'_, str> {
    type Told<'a> = &'a dyn Display;
    let same = [
        |l: Lang| l.reason.goal_set,
        |l: Lang| l.reason.goal_reached,
        |l: Lang| l.reason.goal_dropped,
        |l: Lang| l.reason.goal_reopened,
        |l: Lang| l.reason.rule_dropped,
    ];
    if lang == Lang::En {
        return why.into();
    }
    if let Some(said) = same.iter().find(|said| said(Lang::En) == why) {
        return said(lang).into();
    }
    let known = retold(why, lang, |l, [pick]: [Told; 1]| l.reason.rule_kept(pick))
        .or_else(|| retold(why, lang, |l, [work, goal]| l.reason.voyage(work, goal)))
        .or_else(|| {
            retold(why, lang, |l, [what, dream]| {
                l.reason.seen_once(what, dream)
            })
        })
        .or_else(|| {
            retold(why, lang, |l, [what, n, dream]| {
                l.reason.seen(what, n, dream)
            })
        });
    let Some(known) = known else {
        return why.into();
    };
    // what a dream saw comes first in its reason
    match known.split_once(": ") {
        Some((what, rest)) => format!("{}: {rest}", seen(what, lang)).into(),
        None => known.into(),
    }
}

/// What a dream saw in the records of the day, by the title it gives the page about it.
pub(crate) fn seen(title: &str, lang: Lang) -> Cow<'_, str> {
    if title == Lang::En.reason.diverged {
        return lang.reason.diverged.into();
    }
    if title == Lang::En.reason.declined {
        return lang.reason.declined.into();
    }
    let status = |said: &str| {
        let known = said.parse::<TaskStatus>();
        known.map_or(said.to_owned(), |s| s.said(lang).to_owned())
    };
    retold(title, lang, |l, [name, error]| {
        l.reason.call_failed(name, error)
    })
    .or_else(|| retold(title, lang, |l, [error]| l.reason.threw(error)))
    .or_else(|| {
        let said = title.strip_prefix(&Lang::En.reason.reported(&""))?;
        Some(lang.reason.reported(&status(said)))
    })
    .map_or(title.into(), Cow::from)
}

/// `text` in `lang`, if it is what `say` makes in English of some words put into it, each once and
/// in that order.
fn retold<const N: usize>(
    text: &str,
    lang: Lang,
    say: impl Fn(Lang, [&dyn Display; N]) -> String,
) -> Option<String> {
    let gaps: [char; N] = std::array::from_fn(|i| char::from(i as u8 + 1));
    let form = say(Lang::En, gaps.each_ref().map(|gap| gap as &dyn Display));
    let mut fixed = form.split(gaps);
    let mut rest = text.strip_prefix(fixed.next()?)?;
    let mut words = [""; N];
    for (i, word) in words.iter_mut().enumerate() {
        let after = fixed.next()?;
        let (said, more) = match i + 1 == N {
            true => (rest.strip_suffix(after)?, ""),
            false => rest.split_once(after)?,
        };
        (*word, rest) = (said, more);
    }
    Some(say(lang, words.each_ref().map(|word| word as &dyn Display)))
}

/// `to update goals/a.md, …`: what is done, to which page, and the rest.
fn split(what: &str) -> Option<(&str, &str, &str)> {
    let (op, rest) = what.strip_prefix("to ")?.split_once(' ')?;
    let end = rest.find(".md")? + ".md".len();
    Some((op, &rest[..end], &rest[end..]))
}

/// What was decided of a change, or done with it.
enum Act {
    Agreed,
    Refused,
    Retried,
    Failed,
    Came,
}

/// The change to `page` that `op` is, and `rest`: what more there is to say of it.
fn of(act: Act, op: &str, page: &str, rest: &str, lang: Lang) -> String {
    let t = &lang.record;
    let (page, rest) = (&page, &rest);
    match (act, op) {
        (Act::Agreed, "create") => t.agreed_add(page, rest),
        (Act::Agreed, "deprecate") => t.agreed_retire(page, rest),
        (Act::Agreed, _) => t.agreed_change(page, rest),
        (Act::Refused, "create") => t.refused_add(page, rest),
        (Act::Refused, "deprecate") => t.refused_retire(page, rest),
        (Act::Refused, _) => t.refused_change(page, rest),
        (Act::Retried, "create") => t.retried_add(page, rest),
        (Act::Retried, "deprecate") => t.retried_retire(page, rest),
        (Act::Retried, _) => t.retried_change(page, rest),
        (Act::Failed, "create") => t.failed_add(page, rest),
        (Act::Failed, "deprecate") => t.failed_retire(page, rest),
        (Act::Failed, _) => t.failed_change(page, rest),
        (Act::Came, "create") => t.came_add(page, rest),
        (Act::Came, "deprecate") => t.came_retire(page, rest),
        (Act::Came, _) => t.came_change(page, rest),
    }
}

/// How a line of the logbook goes on after the page it is about, in `lang`. The record is in
/// English, and reads there as it was written.
fn rest_of(rest: &str, lang: Lang) -> String {
    let rest = without_hash(rest);
    if lang == Lang::En {
        return rest;
    }
    let t = &lang.record;
    let said = rest.trim_start_matches(['.', ',', ' ']);
    let known = [
        (IT_IS_IN, t.it_is_in),
        (IS_IN, t.is_in),
        (NOT_APPLIED, t.not_applied),
        (NOT_YET, t.not_in_yet),
    ];
    let Some((words, more)) =
        (known.iter()).find_map(|(head, words)| Some((words, said.strip_prefix(head)?)))
    else {
        return if said.is_empty() { String::new() } else { rest };
    };
    let more = match more.trim_matches(['.', ' ']) {
        "" => String::new(),
        more if more.starts_with(ALTERED) => format!(". {}", t.altered),
        more if more.starts_with(':') => more.to_owned(),
        more => format!(". {more}"),
    };
    format!(" · {words}{more}")
}

/// What the engine writes of a change's way into the World.
const IS_IN: &str = "is in the World";
const IT_IS_IN: &str = "It is in the World";
const NOT_APPLIED: &str = "was not applied";
const NOT_YET: &str = "is not in the World yet";

/// What `text` says of the change proposed as `id`. `called` knows a page by its title; one it
/// does not know goes by its path.
fn change(
    id: ProposalId,
    text: &str,
    called: &dyn Fn(&str) -> Option<String>,
    lang: Lang,
) -> Option<Plain> {
    let called = |page: &str| called(page).unwrap_or_else(|| page.to_owned());
    let told = |text: String, yours: bool| Some(Plain { text, yours });
    let decided = |act: Act, what: &str| {
        let (op, page, rest) = split(what)?;
        told(of(act, op, &called(page), &rest_of(rest, lang), lang), true)
    };
    // the captain's own line, to be read with what came of it
    if let Some(rest) = text.strip_prefix(&format!("Captain's decision on {id} (")) {
        let (what, verdict) = rest.split_once("): ")?;
        return match verdict.strip_prefix("rejected") {
            Some(why) => {
                let (op, page, _) = split(what)?;
                told(of(Act::Refused, op, &called(page), why, lang), true)
            }
            None => decided(Act::Agreed, what),
        };
    }
    if let Some(rest) = text.strip_prefix(&format!("{id}, ")) {
        let (op, page, rest) = split(rest)?;
        let (page, rest) = (called(page), rest.strip_prefix(", ")?);
        return match rest.strip_prefix(NOT_APPLIED) {
            Some(why) => told(of(Act::Failed, op, &page, why, lang), false),
            None => {
                let rest = rest_of(rest, lang);
                let rest = rest.trim_start_matches([' ', '·']);
                told(of(Act::Came, op, &page, rest, lang), false)
            }
        };
    }
    // `goals/a.md, is in the World` or `goals/a.md. It is in the World`
    let goal = |rest: &str| {
        let end = rest.find(".md")? + ".md".len();
        Some(called(&rest[..end]) + &rest_of(&rest[end..], lang))
    };
    let t = &lang.record;
    if let Some(rest) = text.strip_prefix("The goal the sovereign ") {
        let (did, rest) = rest.split_once(", ")?;
        let goal = &goal(rest)?;
        return told(
            match did {
                "said is reached" => t.goal_reached(goal),
                "dropped" => t.goal_dropped(goal),
                "took up again" => t.goal_reopened(goal),
                _ => t.goal_set(goal),
            },
            false,
        );
    }
    // one line for both, as it was written before
    if let Some(rest) = text.strip_prefix("The sovereign ")
        && let Some((did, rest)) = rest.split_once(": ")
    {
        let of_goal = match did {
            "set a goal" => Some(t.you_set(&goal(rest)?)),
            "said a goal is reached" => Some(t.you_reached(&goal(rest)?)),
            "dropped a goal" => Some(t.you_dropped(&goal(rest)?)),
            "took up a goal again" => Some(t.you_reopened(&goal(rest)?)),
            _ => None,
        };
        if let Some(said) = of_goal {
            return told(said, true);
        }
    }
    if let Some(rest) = text.strip_prefix("The page ") {
        let (page, _) = rest.split_once(&format!(
            " reads again as the sovereign decided it in {id}, "
        ))?;
        return told(t.put_back(&called(page)), true);
    }
    let what = |head: &str| text.strip_prefix(head)?.strip_prefix(&format!("{id}, "));
    if let Some(what) = what("The sovereign approved ") {
        return decided(Act::Agreed, what);
    }
    if let Some(what) = what("The sovereign rejected ") {
        return decided(Act::Refused, what);
    }
    decided(Act::Retried, what("Tried again: ")?)
}

/// `text` without the hash of the commit the change is in.
fn without_hash(text: &str) -> String {
    let Some((before, after)) = text.split_once(&format!("{IS_IN}: commit ")) else {
        return text.to_owned();
    };
    let rest = after.trim_start_matches(|c: char| c.is_ascii_hexdigit());
    format!("{before}{IS_IN}{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_of_the_engine_is_told_in_the_language_and_a_crews_as_it_wrote_it() {
        let (en, ko) = (&Lang::En.reason, &Lang::Ko.reason);
        for (written, told) in [
            (en.goal_set.to_owned(), ko.goal_set.to_owned()),
            (en.goal_reopened.into(), ko.goal_reopened.into()),
            (en.rule_dropped.into(), ko.rule_dropped.into()),
            (en.rule_kept(&"offer/3"), ko.rule_kept(&"offer/3")),
            (
                en.voyage(&"Pears", &"A book"),
                ko.voyage(&"Pears", &"A book"),
            ),
            (
                en.seen_once(&"x: y", &"run/4"),
                ko.seen_once(&"x: y", &"run/4"),
            ),
            (en.seen(&"x", &12, &"run/4"), ko.seen(&"x", &12, &"run/4")),
            (
                en.seen_once(&en.declined, &"run/4"),
                ko.seen_once(&ko.declined, &"run/4"),
            ),
            (
                en.seen(&en.call_failed(&"fs.read", &"NotFound"), &2, &"run/4"),
                ko.seen(&ko.call_failed(&"fs.read", &"NotFound"), &2, &"run/4"),
            ),
            (
                en.seen(&en.reported(&"blocked"), &2, &"run/4"),
                ko.seen(&ko.reported(&Lang::Ko.status.blocked), &2, &"run/4"),
            ),
            ("The cards say so.".into(), "The cards say so.".into()),
        ] {
            assert_eq!(reason(&written, Lang::Ko), told);
            assert_eq!(reason(&written, Lang::En), written);
        }
    }

    #[test]
    fn what_the_engine_writes_of_a_change_is_told_plainly() {
        let called = |page: &str| (page == "goals/a.md").then(|| "“Tidy up”".to_owned());
        let yours = [
            (
                "Captain's decision on proposal/1 (to create goals/a.md): approved",
                "You agreed to add “Tidy up”",
            ),
            (
                "The sovereign rejected proposal/1, to deprecate goals/a.md: it helps",
                "You said no to retiring “Tidy up”: it helps",
            ),
            (
                "Tried again: proposal/1, to create goals/b.md. It is in the World: commit 0123456789.",
                "You had it tried again to add goals/b.md. It is in the World.",
            ),
            (
                "The sovereign approved proposal/1, to update goals/a.md. It is in the World: commit 0123456789. A git hook changed it.",
                "You agreed to change “Tidy up”. It is in the World. A git hook changed it.",
            ),
            (
                "Captain's decision on proposal/1 (to update goals/a.md): approved",
                "You agreed to change “Tidy up”",
            ),
            (
                "Captain's decision on proposal/1 (to update goals/a.md): rejected",
                "You said no to changing “Tidy up”",
            ),
            (
                "Captain's decision on proposal/1 (to update goals/a.md): rejected: too long",
                "You said no to changing “Tidy up”: too long",
            ),
            (
                "The sovereign dropped a goal: goals/a.md. It is in the World: commit 0123456789.",
                "You dropped a goal: “Tidy up”. It is in the World.",
            ),
            (
                "The sovereign said a goal is reached: goals/a.md is in the World: commit 0123456789.",
                "You said a goal is reached: “Tidy up” is in the World.",
            ),
            (
                "The page goals/a.md reads again as the sovereign decided it in proposal/1, by their pick on rule-pick/3.",
                "You had the page of “Tidy up” put back",
            ),
        ];
        let came = [
            (
                "proposal/1, to create goals/a.md, is in the World: commit 0123456789.",
                "“Tidy up” is in the World.",
            ),
            (
                "proposal/1, to create goals/a.md, was not applied: it moved.",
                "“Tidy up” was not added: it moved.",
            ),
            (
                "proposal/1, to update goals/a.md, is in the World: commit 0123456789.",
                "The change to “Tidy up” is in the World.",
            ),
            (
                "proposal/1, to update goals/a.md, was not applied: it moved.",
                "“Tidy up” was not changed: it moved.",
            ),
            (
                "The goal the sovereign set, goals/a.md, is in the World: commit 0123456789.",
                "The goal you set, “Tidy up”, is in the World.",
            ),
            (
                "The goal the sovereign dropped, goals/a.md, is in the World: commit 0123456789.",
                "The goal you dropped, “Tidy up”, is in the World.",
            ),
        ];
        for (cases, by) in [(&yours[..], true), (&came[..], false)] {
            for (stored, told) in cases {
                let plain = change(ProposalId(1), stored, &called, Lang::En).unwrap();
                assert_eq!((plain.text.as_str(), plain.yours), (*told, by));
            }
        }
        assert!(
            change(ProposalId(2), yours[0].0, &called, Lang::En).is_none(),
            "another change"
        );
    }

    #[test]
    fn the_record_is_in_english_and_is_told_in_korean() {
        let called = |page: &str| (page == "goals/a.md").then(|| "“정리”".to_owned());
        for (stored, told) in [
            (
                "Captain's decision on proposal/1 (to create goals/a.md): approved",
                "“정리” 추가에 동의하셨어요",
            ),
            (
                "Captain's decision on proposal/1 (to update goals/a.md): rejected: too long",
                "“정리” 변경을 거절하셨어요: too long",
            ),
            (
                "proposal/1, to update goals/a.md, is in the World: commit 0123456789.",
                "“정리” 변경: World에 반영됐어요",
            ),
            (
                "proposal/1, to create goals/a.md, was not applied: it moved.",
                "“정리”를 추가하지 못했어요: it moved.",
            ),
            (
                "The sovereign dropped a goal: goals/a.md. It is in the World: commit 0123456789.",
                "목표를 그만두셨어요: “정리” · World에 반영됐어요",
            ),
            (
                "The goal the sovereign set, goals/a.md, is in the World: commit 0123456789.",
                "정하신 목표 “정리” · World에 반영됐어요",
            ),
        ] {
            let plain = change(ProposalId(1), stored, &called, Lang::Ko).unwrap();
            assert_eq!(plain.text, told);
        }
    }
}
