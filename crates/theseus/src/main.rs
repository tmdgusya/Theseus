use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use theseus_host::ledger::{ExecutionId, Ledger, Origin, PetitionId, Seq};
use theseus_host::{Engine, Event, Launch, RunOutcome};

#[derive(Parser)]
#[command(
    name = "theseus",
    version,
    about = "Runs scripts durably against a journaled host API."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Append every engine event to this file as a JSON line.
    #[arg(long, global = true)]
    events: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// Run a TypeScript file as a new execution.
    Exec {
        file: PathBuf,
        #[arg(long)]
        db: PathBuf,
        #[arg(long, default_value = "waking")]
        origin: Origin,
    },
    /// Rerun every execution that crashed mid-run or whose petition has been answered.
    Resume {
        #[arg(long)]
        db: PathBuf,
    },
    /// Answer a petition as the sovereign.
    Answer {
        #[arg(long)]
        db: PathBuf,
        petition: i64,
        text: String,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("theseus: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let db = match &cli.command {
        Command::Exec { db, .. } | Command::Resume { db } | Command::Answer { db, .. } => db,
    };
    let mut engine = Engine::new(Ledger::open(db)?);
    if let Some(path) = &cli.events {
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        engine.subscribe(move |event| {
            let mut line = serde_json::to_string(event).expect("events serialize");
            line.push('\n');
            file.write_all(line.as_bytes()).expect("write event log");
        });
    }
    if let Some(crash) = CrashAt::from_env()? {
        engine.subscribe(move |event| {
            if crash.matches(event) {
                std::process::abort();
            }
        });
    }
    match cli.command {
        Command::Exec { file, origin, .. } => {
            let code =
                std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let id = engine.start(Launch {
                code,
                origin,
                role: "operator".into(),
                model: None,
                run_id: None,
            })?;
            print(id, engine.run(id)?);
        }
        Command::Resume { .. } => {
            for id in engine.ledger.resumable()? {
                print(id, engine.run(id)?);
            }
        }
        Command::Answer { petition, text, .. } => engine.answer(PetitionId(petition), &text)?,
    }
    Ok(())
}

fn print(id: ExecutionId, outcome: RunOutcome) {
    let mut line = json!({ "execution": id });
    if let (Value::Object(line), Value::Object(fields)) = (
        &mut line,
        serde_json::to_value(outcome).expect("outcome serializes"),
    ) {
        line.extend(fields);
    }
    println!("{line}");
}

/// Test-only crash injection: `THESEUS_CRASH_AT=<seq>:<after-intent|after-effect|after-outcome>`
/// aborts the process right after that step of call `seq` is committed (or performed).
struct CrashAt {
    seq: Seq,
    after: After,
}

#[derive(Clone, Copy)]
enum After {
    Intent,
    Effect,
    Outcome,
}

impl CrashAt {
    fn from_env() -> Result<Option<CrashAt>, String> {
        let Ok(spec) = std::env::var("THESEUS_CRASH_AT") else {
            return Ok(None);
        };
        let bad = || {
            format!(
                "THESEUS_CRASH_AT={spec:?}: expected <seq>:<after-intent|after-effect|after-outcome>"
            )
        };
        let (seq, point) = spec.split_once(':').ok_or_else(bad)?;
        let after = match point {
            "after-intent" => After::Intent,
            "after-effect" => After::Effect,
            "after-outcome" => After::Outcome,
            _ => return Err(bad()),
        };
        Ok(Some(CrashAt {
            seq: seq.parse().map_err(|_| bad())?,
            after,
        }))
    }

    fn matches(&self, event: &Event) -> bool {
        let seq = match (self.after, event) {
            (After::Intent, Event::JournalIntent { seq, .. })
            | (After::Effect, Event::JournalEffect { seq, .. })
            | (After::Outcome, Event::JournalOutcome { seq, .. }) => *seq,
            _ => return false,
        };
        seq == self.seq
    }
}
