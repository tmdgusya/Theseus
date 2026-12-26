//! What the bridge says back, for someone who talks with Theseus and has not read its docs: the
//! work by its title, the user as "you", no record ids. The ledger and the CLI keep their own
//! words.

use std::process::ExitCode;

use theseus_crew::Tally;
use theseus_host::ledger::{DispatchDecision, Ledger, TaskId};
use theseus_loop::{Exit, StopReason};
use theseus_tui::Reply;

use crate::{budget, exit_code, print};

/// A Task by its title; a conversation by the name the bridge has for it.
pub fn named(ledger: &Ledger, task: TaskId) -> String {
    if ledger.is_conversation(task).unwrap_or(false) {
        return "Your talk with Theseus".into();
    }
    ledger
        .task(task)
        .map_or_else(|_| task.to_string(), |t| quoted(&t.title))
}

/// What went wrong, without the name of the part that says so.
pub fn error(e: impl std::fmt::Display) -> String {
    let said = e.to_string();
    match said.strip_prefix("ledger: no ") {
        Some(id) if id.starts_with("proposal/") => {
            format!("there is no {id}; /proposals shows the changes that wait for you")
        }
        Some(id) if id.starts_with("petition/") => {
            format!("there is no {id}; Work shows the questions that wait for you")
        }
        Some(id) if id.starts_with("picture/") => format!("there is no {id} here"),
        Some(id) if id.starts_with("task/") => format!("there is no {id}; Work shows them all"),
        _ => said.replace("executor: ledger: ", "I cannot use my records: "),
    }
}

pub fn quoted(title: &str) -> String {
    format!("“{title}”")
}

/// How a Task's last run ended, in a line: an error when `theseus run` would exit failing. A run
/// that waits for an answer says nothing: its question is on the screen.
pub fn ended(ledger: &Ledger, task: TaskId, exit: &Exit) -> Reply {
    let work = named(ledger, task);
    let said = match exit {
        Exit::Suspended { call } => match print::waiting(ledger, task, call) {
            Some(_) => String::new(),
            None => format!("{work} waits: {}", print::ending(exit)),
        },
        Exit::Ended(StopReason::Concluded { value, .. }) => {
            let report = &value["report"];
            let how = match report["status"].as_str() {
                Some("done") => "is done",
                Some("partial") => "is partly done",
                Some("blocked") => "is stuck",
                Some("failed") => "did not work out",
                _ => "has ended",
            };
            match report["summary"].as_str().filter(|s| !s.is_empty()) {
                Some(summary) => format!("{work} {how}: {}", theseus_tui::flat(summary)),
                None => format!("{work} {how}."),
            }
        }
        Exit::Ended(StopReason::Stop) => {
            let last = ledger.runs_of(task).ok().and_then(|mut runs| runs.pop());
            let how = last.map_or_else(
                || "without a report".into(),
                |run| theseus_crew::unreported(ledger, &run),
            );
            format!("{work} ended {how}")
        }
        Exit::Ended(StopReason::Budget {
            turns,
            spend,
            set_by,
        }) => {
            let why = budget::stopped(u64::from(*turns), spend.as_ref(), set_by.as_deref());
            format!("{work} stopped: {why}. {}", go_on(ledger, task))
        }
        Exit::Ended(StopReason::Error { error }) => format!("{work} stopped: {error}"),
        // stopping it was the user's own doing, so it is no failure
        Exit::Ended(StopReason::Aborted) if ledger.is_stopped(task).unwrap_or(false) => {
            return Ok(format!("{work} is stopped. What it did until then stays."));
        }
        Exit::Ended(StopReason::Aborted) => format!("{work} was stopped."),
    };
    if exit_code(exit) == ExitCode::SUCCESS {
        Ok(said)
    } else {
        Err(said)
    }
}

/// How work that a limit ended goes on.
fn go_on(ledger: &Ledger, task: TaskId) -> String {
    let offered = (ledger.task(task).ok())
        .and_then(|t| t.parent)
        .is_some_and(|p| ledger.is_conversation(p).unwrap_or(false));
    match offered {
        true => format!(
            "What it did stays: /again {task}, or a word to Theseus, takes it up from there."
        ),
        false => "What it did stays.".to_owned(),
    }
}

/// What one dispatch did. What it asks shows as questions of their own.
pub fn dispatched(ledger: &Ledger, tally: &Tally) -> Reply {
    let mut lines = Vec::new();
    for (task, decision) in &tally.decided {
        let work = named(ledger, *task);
        match decision {
            DispatchDecision::Held => lines.push(match last_reason(ledger, *task) {
                Some(why) => format!("{work} cannot start: {why}."),
                None => format!("{work} cannot start."),
            }),
            DispatchDecision::Declined => {
                lines.push(format!("{work} does not start, as you said."))
            }
            DispatchDecision::Asked => lines.push(format!("{work} needs your go-ahead first.")),
            // how it went is told below; a crew that asks shows its question
            DispatchDecision::Dispatched => {}
        }
    }
    for (task, why) in &tally.ashore {
        lines.push(format!("{} waits to start: {why}.", named(ledger, *task)));
    }
    for (task, why) in &tally.stuck {
        lines.push(stuck(&named(ledger, *task), why));
    }
    let mut failed = false;
    for (task, exit) in &tally.sailed {
        match ended(ledger, *task, exit) {
            Ok(said) if said.is_empty() => {}
            Ok(said) => lines.push(said),
            Err(said) => {
                failed = true;
                lines.push(said);
            }
        }
    }
    for (task, failure) in &tally.failures {
        failed = true;
        lines.push(format!(
            "{} could not go on: {failure}",
            named(ledger, *task)
        ));
    }
    if tally.decided.is_empty() && lines.is_empty() && tally.sailed.is_empty() {
        lines.push("No work is ready to start.".into());
    }
    let said = lines.join("\n");
    if failed { Err(said) } else { Ok(said) }
}

/// Work that was cut off and that no model can go on with.
pub fn stuck(work: &str, why: &str) -> String {
    format!("{work} was cut off and cannot go on yet: {why}")
}

fn last_reason(ledger: &Ledger, task: TaskId) -> Option<String> {
    let all = ledger.dispatches(task).ok()?;
    Some(all.last()?.reason.trim_end_matches('.').to_owned())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::literals::{literals, sources};

    /// Our own words. Whoever talks with Theseus never has to learn them.
    const INNER: [&str; 15] = [
        "voyage",
        "voyages",
        "epoch",
        "epochs",
        "l0",
        "l1",
        "l2",
        "dispatcher",
        "sovereign",
        "sovereign's",
        "vision",
        "canon",
        "ledger",
        "inscribe",
        "inscription",
    ];

    /// What never reaches a card or a notice, by its file and a piece of it.
    const ELSEWHERE: &[(&str, &str)] = &[
        // scripts the engine runs, and what they fail with
        ("theseus/src/proposals.rs", "The sovereign set this goal."),
        ("theseus/src/proposals.rs", "The sovereign said this goal "),
        ("theseus/src/proposals.rs", "The sovereign dropped this "),
        (
            "theseus/src/proposals.rs",
            "The sovereign took up this goal",
        ),
        (
            "theseus/src/proposals.rs",
            "// The sovereign holds work to this from now on",
        ),
        ("theseus-tui/src/lib.rs", "// The sovereign set this goal."),
        ("theseus-tui/src/lib.rs", "// The sovereign said this goal "),
        ("theseus-tui/src/lib.rs", "// The sovereign dropped this "),
        (
            "theseus-tui/src/lib.rs",
            "// The sovereign took up this goal",
        ),
        (
            "theseus-tui/src/lib.rs",
            "// The sovereign holds work to this from now on",
        ),
        (
            "theseus-tui/src/lib.rs",
            "// The page of a rule reads again as the sovereign",
        ),
        // the logbook's record, which the bridge tells in its own words (record.rs)
        ("theseus/src/proposals.rs", "The sovereign rejected {what}"),
        ("theseus/src/proposals.rs", "The goal the sovereign "),
        ("theseus/src/proposals.rs", " is in the World: commit "),
        ("theseus-tui/src/record.rs", "The sovereign approved "),
        ("theseus-tui/src/record.rs", "The sovereign rejected "),
        ("theseus-tui/src/record.rs", "The sovereign {did}: "),
        ("theseus-tui/src/record.rs", "The goal the sovereign "),
        (
            "theseus-tui/src/record.rs",
            " reads again as the sovereign decided it",
        ),
        // `theseus why proposal/N`, on the command line
        (
            "theseus/src/proposals.rs",
            "in the World since {at}, commit ",
        ),
        ("theseus/src/proposals.rs", "the sovereign"),
        // what an error begins with, which is taken off
        ("theseus/src/words.rs", "ledger: no "),
        ("theseus/src/words.rs", "executor: ledger: "),
    ];

    /// The first inner word of a sentence, or that it shows a commit's hash. Commands keep their
    /// names, and a single word is a key or a label, not a sentence.
    fn inner(said: &str) -> Option<String> {
        let said = said
            .replace("/improve hull sovereign", "")
            .replace("\\n", " ");
        if said.contains("commit {") {
            return Some("a commit's hash".into());
        }
        let bare = |w: &str| {
            let end = |c: char| !c.is_alphanumeric();
            w.trim_matches(end).to_lowercase()
        };
        let words: Vec<String> = said.split_whitespace().map(bare).collect();
        if words.iter().filter(|w| !w.is_empty()).count() < 2 {
            return None;
        }
        words.into_iter().find(|w| INNER.contains(&w.as_str()))
    }

    #[test]
    fn no_card_or_notice_speaks_our_inner_words() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        sources(&crates.join("theseus-tui/src"), &mut files);
        sources(&crates.join("theseus/src/helm"), &mut files);
        for one in [
            "helm",
            "acts",
            "autonomy",
            "budget",
            "proposals",
            "words",
            "resume",
            "ship",
        ] {
            files.push(crates.join(format!("theseus/src/{one}.rs")));
        }
        files.push(crates.join("theseus-genesis/src/place.rs"));
        files.retain(|f| f.exists() && !f.components().any(|c| c.as_os_str() == "tests"));
        // the ship of the random walk is compiled for tests only
        files.retain(|f| {
            f.parent()
                .is_none_or(|d| !d.ends_with("theseus-tui/src/walk"))
        });
        // the why pages tell the record in its own words
        files.retain(|f| !f.ends_with("theseus-tui/src/why.rs"));
        files.retain(|f| !f.ends_with("theseus-tui/src/story.rs"));
        let (mut found, mut used) = (Vec::new(), vec![false; ELSEWHERE.len()]);
        let mut read = 0;
        for file in &files {
            let source = std::fs::read_to_string(file).unwrap();
            for said in literals(&source) {
                read += 1;
                let sql = ["SELECT ", "FROM ", "INSERT "];
                if sql.iter().any(|k| said.contains(k)) {
                    continue;
                }
                let Some(word) = inner(said) else {
                    continue;
                };
                let known = ELSEWHERE
                    .iter()
                    .position(|(f, piece)| file.ends_with(f) && said.contains(piece));
                match known {
                    Some(i) => used[i] = true,
                    None => found.push(format!("{word}: “{said}” in {}", file.display())),
                }
            }
        }
        assert!(read > 2000, "only {read} literals were read");
        assert!(
            found.is_empty(),
            "a card or a notice says these. Say it in the words of whoever reads it: {found:#?}"
        );
        for (i, (file, piece)) in ELSEWHERE.iter().enumerate() {
            assert!(used[i], "“{piece}” is not in {file} any more");
        }
    }

    #[test]
    fn inner_words_are_found_in_sentences_only() {
        assert_eq!(inner("task/3 is in no Voyage; at L2 it").unwrap(), "voyage");
        assert_eq!(inner("at L2, the crew").unwrap(), "l2");
        assert!(inner("it is in the World, commit {commit}").is_some());
        assert_eq!(inner(r"no epoch\nyet").unwrap(), "epoch");
        for fine in [
            "sovereign",
            "/improve hull sovereign makes them wait",
            "you undo it",
        ] {
            assert_eq!(inner(fine), None, "{fine}");
        }
    }
}
