//! The commands that only read: they create no ledger, migrate none, and write nothing to one.

use std::path::Path;

use theseus_host::ledger::{Ledger, OfferId, Ref, TaskId};
use theseus_lang::Lang;

use crate::config::Config;
use crate::print::{inline, show, under};
use crate::{Command, DreamAction, budget, keep, logbook, pictures, plank_target, proposals, why};

/// Prints what `command` asks to see. `None`: it does more than read. `named`: the user named the
/// ledger, so one that is not there is a mistake and not a ship before its first work.
pub fn read(
    command: &Command,
    named: bool,
    db: &Path,
    world: &Path,
    config: &Config,
) -> Option<Result<(), String>> {
    let open = || {
        Ledger::open_existing(db)
            .map_err(|e| format!("{}: {e}", db.display()))?
            .ok_or_else(|| missing(db))
    };
    let shown = match command {
        Command::Petitions
        | Command::Proposals
        | Command::Budget { .. }
        | Command::Log { action: None, .. }
        | Command::Dream {
            action: DreamAction::Status,
        } if !named && !db.exists() => Ok("nothing has been started here yet\n".into()),
        Command::Proposals if !db.exists() => Err(missing(db)),
        Command::Proposals => {
            proposals::list(db, world).map_err(|e| format!("{}: {e}", db.display()))
        }
        Command::Petitions => open().and_then(|l| petitions(&l)),
        Command::Why { target } => open().and_then(|l| trace(&l, db, world, target)),
        Command::Budget { date } => budget::Limits::read(config)
            .and_then(|limits| budget::report(open()?, date.as_deref(), &limits)),
        Command::Log { date, action: None } => open().and_then(|l| {
            let entries = l.logbook(date.as_deref()).map_err(|e| e.to_string())?;
            Ok(logbook::render(&entries, Lang::En))
        }),
        Command::Dream {
            action: DreamAction::Status,
        } => open().and_then(|l| keep::status(l, db, config)),
        _ => return None,
    };
    Some(shown.map(|text| show(&text)))
}

fn missing(db: &Path) -> String {
    format!("there is no ledger at {}", db.display())
}

fn petitions(ledger: &Ledger) -> Result<String, String> {
    let e = |e: theseus_host::ledger::Error| e.to_string();
    let open = ledger.open_petitions().map_err(e)?;
    if open.is_empty() {
        return Ok("no petitions are waiting\n".into());
    }
    let mut out = String::new();
    for p in open {
        let task = match ledger.run_of(p.execution).map_err(e)? {
            Some(run) => {
                let task = ledger.task(ledger.run(run).map_err(e)?.task).map_err(e)?;
                format!(" · {run} · {} {:?}", task.id, task.title)
            }
            None => match ledger.dispatch_by_gate(p.execution).map_err(e)? {
                Some(d) => {
                    let task = ledger.task(d.task).map_err(e)?;
                    format!(" · dispatch gate · {} {:?}", task.id, task.title)
                }
                None => String::new(),
            },
        };
        out.push_str(&format!(
            "{} · {}#{}{task}\n    {}\n",
            p.id,
            p.execution,
            p.seq,
            under(p.question.en(), "    ")
        ));
        if !p.options.is_empty() {
            let options: Vec<String> = p.options.iter().map(|o| inline(o)).collect();
            out.push_str(&format!("    options: {}\n", options.join(" | ")));
        }
    }
    Ok(out)
}

fn trace(ledger: &Ledger, db: &Path, world: &Path, target: &str) -> Result<String, String> {
    if let Some((name, version)) = plank_target(target) {
        return match theseus_night::lineage(db, name, version) {
            Ok(said) => Ok(said.en().to_owned()),
            Err(e) => Err(e.to_string()),
        };
    }
    if let Some(id) = pictures::target(target) {
        return match pictures::why(ledger, id) {
            Ok(said) => Ok(said.en().to_owned()),
            Err(e) => Err(e.to_string()),
        };
    }
    if let Some(task) = target.strip_prefix("task/").and_then(|n| n.parse().ok()) {
        return why::task(ledger, db, world, TaskId(task)).map_err(|e| e.to_string());
    }
    // a card leads to the call that offered it
    let card = target.strip_prefix("offer/").and_then(|n| n.parse().ok());
    let target = match card {
        Some(n) => {
            let card = ledger.act_offer(OfferId(n)).map_err(|e| e.to_string())?;
            Ref::Call(card.execution, card.seq).to_string()
        }
        None => target.to_owned(),
    };
    let target: Ref = target.parse().map_err(|e| {
        format!("{target}: {e}; or name a plank as <plank>@v<N>, such as procedure/guard@v1")
    })?;
    why::why(ledger, db, world, target).map_err(|e| e.to_string())
}
