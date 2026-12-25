//! What the bridge says back, for someone who talks with Theseus and has not read its docs: the
//! work by its title, the user as "you", no record ids. The ledger and the CLI keep their own
//! words.

use std::process::ExitCode;

use theseus_crew::Tally;
use theseus_host::ledger::{DispatchDecision, Ledger, TaskId};
use theseus_loop::{Exit, StopReason};
use theseus_tui::Reply;

use crate::{budget, exit_code, print};

/// A Task by its title.
pub fn named(ledger: &Ledger, task: TaskId) -> String {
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
        Some(id) if id.starts_with("task/") => format!("there is no {id}; Work shows them all"),
        _ => said,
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
                Some(summary) => format!("{work} {how}: {summary}"),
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
        Exit::Ended(StopReason::Budget { turns, spend }) => format!(
            "{work} stopped: {}",
            budget::stopped(u64::from(*turns), spend.as_ref())
        ),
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
