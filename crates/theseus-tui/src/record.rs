//! What the engine wrote in the logbook, as the bridge shows it. The entry itself is a record and
//! stays as it was written: its ids stand beside it, and `/why log/N` has it word for word.

use theseus_ledger::Ref;

use crate::reader::{Cite, Entry, Signer, Snapshot};

/// Who signs what the engine writes down at the user's word (`theseus`'s `OPERATOR`).
const OPERATOR: &str = "operator";

/// `e` in plain words, if the engine wrote it about something the user decided.
pub(crate) fn plainly(e: &Entry, snap: &Snapshot) -> Option<String> {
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
            Some(format!("You answered “{}”: {answer}", p.question.trim()))
        }
        Ref::Proposal(id) => {
            let of = format!("{id}, to ");
            let change = |head: &str| Some(e.text.strip_prefix(head)?.strip_prefix(&of));
            let (did, rest) = if let Some(rest) = change("The sovereign approved ") {
                ("You approved a change: to ", rest?)
            } else if let Some(rest) = change("The sovereign rejected ") {
                ("You said no to a change: to ", rest?)
            } else if let Some(rest) = change("Tried again: ") {
                ("You had a change tried again: to ", rest?)
            } else {
                let goal = e.text.strip_prefix("The sovereign set a goal: ")?;
                ("You set a goal: ", goal)
            };
            Some(format!("{did}{}", without_hash(rest)))
        }
        _ => None,
    }
}

/// `text` without the hash of the commit the change is in.
fn without_hash(text: &str) -> String {
    const IN: &str = ". It is in the World";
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
    fn only_the_hash_goes() {
        let told = "goals/a.md. It is in the World: commit 0123456789. A git hook changed it.";
        assert_eq!(
            without_hash(told),
            "goals/a.md. It is in the World. A git hook changed it."
        );
        assert_eq!(without_hash("goals/a.md: too long"), "goals/a.md: too long");
    }
}
