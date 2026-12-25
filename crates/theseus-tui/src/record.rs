//! What the engine wrote in the logbook, as the bridge shows it. The entry itself is a record and
//! stays as it was written: its ids stand beside it, and `/why log/N` has it word for word.

use theseus_ledger::{ProposalId, Ref};

use crate::reader::{Cite, Entry, Signer, Snapshot};

/// Who signs what the engine writes down at the user's word (`theseus`'s `OPERATOR`).
const OPERATOR: &str = "operator";

/// An entry in plain words.
pub(crate) struct Plain {
    pub text: String,
    /// The user did it, and signs for it; otherwise the engine tells what came of it.
    pub yours: bool,
}

/// `e` in plain words, if the engine wrote it about something the user decided.
pub(crate) fn plainly(e: &Entry, snap: &Snapshot) -> Option<Plain> {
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
        Ref::Proposal(id) => change(*id, &e.text),
        _ => None,
    }
}

/// What `text` says of the change proposed as `id`.
fn change(id: ProposalId, text: &str) -> Option<Plain> {
    let yours = |did: &str, rest: &str| Plain {
        text: format!("You {did}: {}", without_hash(rest)),
        yours: true,
    };
    // the captain's own line, to be read with what came of it
    if let Some(rest) = text.strip_prefix(&format!("Captain's decision on {id} (")) {
        let (what, verdict) = rest.split_once("): ")?;
        return Some(match verdict.strip_prefix("rejected") {
            Some(why) => yours("said no to a change", &format!("{what}{why}")),
            None => yours("approved a change", what),
        });
    }
    let came = |what: String| Plain {
        text: without_hash(&what),
        yours: false,
    };
    if let Some(rest) = text.strip_prefix(&format!("{id}, to ")) {
        return Some(came(format!(
            "The change to {}",
            rest.replacen(", ", " ", 1)
        )));
    }
    if let Some(rest) = text.strip_prefix("The goal the sovereign ") {
        return Some(came(format!("The goal you {rest}")));
    }
    // one line for both, as it was written before
    for did in [
        "set a goal",
        "said a goal is reached",
        "dropped a goal",
        "took up a goal again",
    ] {
        let head = format!("The sovereign {did}: ");
        if let Some(goal) = text.strip_prefix(&head) {
            return Some(yours(did, goal));
        }
    }
    [
        ("The sovereign approved ", "approved a change"),
        ("The sovereign rejected ", "said no to a change"),
        ("Tried again: ", "had a change tried again"),
    ]
    .into_iter()
    .find_map(|(head, did)| {
        let rest = text.strip_prefix(head)?;
        Some(yours(did, rest.strip_prefix(&format!("{id}, "))?))
    })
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
        let yours = [
            (
                "The sovereign approved proposal/1, to update goals/a.md. It is in the World: commit 0123456789. A git hook changed it.",
                "You approved a change: to update goals/a.md. It is in the World. A git hook changed it.",
            ),
            (
                "Captain's decision on proposal/1 (to update goals/a.md): approved",
                "You approved a change: to update goals/a.md",
            ),
            (
                "Captain's decision on proposal/1 (to update goals/a.md): rejected",
                "You said no to a change: to update goals/a.md",
            ),
            (
                "Captain's decision on proposal/1 (to update goals/a.md): rejected: too long",
                "You said no to a change: to update goals/a.md: too long",
            ),
            (
                "The sovereign dropped a goal: goals/a.md. It is in the World: commit 0123456789.",
                "You dropped a goal: goals/a.md. It is in the World.",
            ),
            (
                "The sovereign said a goal is reached: goals/a.md is in the World: commit 0123456789.",
                "You said a goal is reached: goals/a.md is in the World.",
            ),
        ];
        let came = [
            (
                "proposal/1, to update goals/a.md, is in the World: commit 0123456789.",
                "The change to update goals/a.md is in the World.",
            ),
            (
                "proposal/1, to update goals/a.md, was not applied: it moved.",
                "The change to update goals/a.md was not applied: it moved.",
            ),
            (
                "The goal the sovereign set, goals/a.md, is in the World: commit 0123456789.",
                "The goal you set, goals/a.md, is in the World.",
            ),
            (
                "The goal the sovereign dropped, goals/a.md, is in the World: commit 0123456789.",
                "The goal you dropped, goals/a.md, is in the World.",
            ),
        ];
        for (cases, by) in [(&yours[..], true), (&came[..], false)] {
            for (stored, told) in cases {
                let plain = change(ProposalId(1), stored).unwrap();
                assert_eq!((plain.text.as_str(), plain.yours), (*told, by));
            }
        }
        assert!(
            change(ProposalId(2), yours[0].0).is_none(),
            "another change"
        );
    }
}
