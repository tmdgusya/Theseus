//! What the engine wrote in the logbook, as the bridge shows it. The entry itself is a record and
//! stays as it was written: its ids stand beside it, and `/why log/N` has it word for word.

use theseus_canon::Bundle;
use theseus_ledger::{ProposalId, Ref};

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
pub(crate) fn plainly(e: &Entry, snap: &Snapshot, bundle: &Bundle) -> Option<Plain> {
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
                text: format!("You answered “{}”: {answer}", p.question.trim()),
                yours: true,
            })
        }
        Ref::Proposal(id) => change(*id, &e.text, &|page| {
            let own = snap.titles.get(id).filter(|(target, _)| target == page);
            let own = own.and_then(|(_, title)| title.as_deref());
            own.or_else(|| Some(why::title(bundle.read(page)?)))
                .map(|title| format!("“{title}”"))
        }),
        _ => None,
    }
}

/// `to update goals/a.md, …`: what is done, to which page, and the rest.
fn split(what: &str) -> Option<(&str, &str, &str)> {
    let (op, rest) = what.strip_prefix("to ")?.split_once(' ')?;
    let end = rest.find(".md")? + ".md".len();
    Some((op, &rest[..end], &rest[end..]))
}

/// What `text` says of the change proposed as `id`. `called` knows a page by its title; one it
/// does not know goes by its path.
fn change(id: ProposalId, text: &str, called: &dyn Fn(&str) -> Option<String>) -> Option<Plain> {
    let called = |page: &str| called(page).unwrap_or_else(|| page.to_owned());
    let yours = |text: String| Plain {
        text: without_hash(&text),
        yours: true,
    };
    let came = |text: String| Plain {
        text: without_hash(&text),
        yours: false,
    };
    let done = |op: &str| match op {
        "create" => ("add", "adding", "added"),
        "deprecate" => ("retire", "retiring", "retired"),
        _ => ("change", "changing", "changed"),
    };
    let agreed = |did: &str, what: &str| {
        let (op, page, rest) = split(what)?;
        Some(yours(format!(
            "{did} to {} {}{rest}",
            done(op).0,
            called(page)
        )))
    };
    let refused = |what: &str, why: &str| {
        let (op, page, rest) = split(what)?;
        Some(yours(format!(
            "You said no to {} {}{rest}{why}",
            done(op).1,
            called(page)
        )))
    };
    // the captain's own line, to be read with what came of it
    if let Some(rest) = text.strip_prefix(&format!("Captain's decision on {id} (")) {
        let (what, verdict) = rest.split_once("): ")?;
        return match verdict.strip_prefix("rejected") {
            Some(why) => refused(what, why),
            None => agreed("You agreed", what),
        };
    }
    if let Some(rest) = text.strip_prefix(&format!("{id}, ")) {
        let (op, page, rest) = split(rest)?;
        let (page, rest) = (called(page), rest.strip_prefix(", ")?);
        let failed = rest.strip_prefix("was not applied");
        return Some(came(match (failed, op) {
            (Some(why), _) => format!("{page} was not {}{why}", done(op).2),
            (None, "create") => format!("{page} {rest}"),
            (None, "deprecate") => format!("The retiring of {page} {rest}"),
            (None, _) => format!("The change to {page} {rest}"),
        }));
    }
    // `goals/a.md, is in the World` or `goals/a.md. It is in the World`
    let goal = |rest: &str| {
        let end = rest.find(".md")? + ".md".len();
        Some(format!("{}{}", called(&rest[..end]), &rest[end..]))
    };
    if let Some(rest) = text.strip_prefix("The goal the sovereign ") {
        let (did, rest) = rest.split_once(", ")?;
        return Some(came(format!("The goal you {did}, {}", goal(rest)?)));
    }
    // one line for both, as it was written before
    for did in [
        "set a goal",
        "said a goal is reached",
        "dropped a goal",
        "took up a goal again",
    ] {
        if let Some(rest) = text.strip_prefix(&format!("The sovereign {did}: ")) {
            return Some(yours(format!("You {did}: {}", goal(rest)?)));
        }
    }
    if let Some(rest) = text.strip_prefix("The page ") {
        let (page, _) = rest.split_once(&format!(
            " reads again as the sovereign decided it in {id}, "
        ))?;
        return Some(yours(format!(
            "You had the page of {} put back",
            called(page)
        )));
    }
    let of = |head: &str| text.strip_prefix(head)?.strip_prefix(&format!("{id}, "));
    if let Some(what) = of("The sovereign approved ") {
        return agreed("You agreed", what);
    }
    if let Some(what) = of("The sovereign rejected ") {
        return refused(what, "");
    }
    agreed("You had it tried again", of("Tried again: ")?)
}

/// `text` without the hash of the commit the change is in.
fn without_hash(text: &str) -> String {
    const IN: &str = "is in the World";
    let Some((before, after)) = text.split_once(&format!("{IN}: commit ")) else {
        return text.to_owned();
    };
    let rest = after.trim_start_matches(|c: char| c.is_ascii_hexdigit());
    format!("{before}{IN}{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;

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
                let plain = change(ProposalId(1), stored, &called).unwrap();
                assert_eq!((plain.text.as_str(), plain.yours), (*told, by));
            }
        }
        assert!(
            change(ProposalId(2), yours[0].0, &called).is_none(),
            "another change"
        );
    }
}
