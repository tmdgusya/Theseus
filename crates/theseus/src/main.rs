mod logbook;
mod model;
mod run;
mod why;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;

use clap::{Parser, Subcommand};
use serde::Serialize;
use serde_json::{Value, json};
use theseus_host::canon::Canon;
use theseus_host::ledger::{ExecutionId, Ledger, Origin, PetitionId, Ref, Seq};
use theseus_host::{Engine, Event, Launch, RunOutcome};
use theseus_loop::{Exit, StopReason};

use crate::run::{Failure, Mode, RunArgs, Setup};

#[derive(Parser)]
#[command(
    name = "theseus",
    version,
    about = "An agent whose every action is a journaled script that traces back to its purpose."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Append every event (loop and engine) to this file as a JSON line.
    #[arg(long, global = true)]
    events: Option<PathBuf>,
    /// The ledger.
    #[arg(long, global = true, default_value = ".theseus/ledger.sqlite")]
    db: PathBuf,
    /// The World: the Canon bundle Tasks serve and `canon.*` reads.
    #[arg(long, global = true, default_value = "world")]
    world: PathBuf,
}

#[derive(clap::Args)]
struct Output {
    /// Print progress for people (the default).
    #[arg(long, conflicts_with = "json")]
    print: bool,
    /// Print every event as a JSON line instead.
    #[arg(long)]
    json: bool,
}

impl Output {
    fn mode(&self) -> Mode {
        if self.json { Mode::Json } else { Mode::Print }
    }
}

#[derive(clap::Args)]
struct Models {
    /// Model catalog TOML (default: ~/.config/theseus/models.toml).
    #[arg(long)]
    catalog: Option<PathBuf>,
    /// Model requests a run may make.
    #[arg(long, default_value_t = 50)]
    max_turns: u32,
}

#[derive(Subcommand)]
enum Command {
    /// Work toward a goal: create a Task serving a Goal, and run the agent loop on it.
    Run {
        goal: String,
        /// The Goal (a Canon concept) the Task serves. Default: the World's Vision itself.
        #[arg(long)]
        serves: Option<String>,
        /// A catalog alias or provider/id, or `mock:<file>` for canned turns.
        #[arg(long, default_value = "deep")]
        model: String,
        /// The crew role that signs the run's work.
        #[arg(long, default_value = "crew")]
        role: String,
        #[command(flatten)]
        models: Models,
        #[command(flatten)]
        output: Output,
    },
    /// Run a TypeScript file as a new execution, outside any run.
    Exec {
        file: PathBuf,
        #[arg(long, default_value = "waking")]
        origin: Origin,
    },
    /// Continue every run that has not ended, and rerun every lone execution that crashed or
    /// whose petition has been answered.
    Resume {
        #[command(flatten)]
        models: Models,
        #[command(flatten)]
        output: Output,
    },
    /// Answer a petition as the sovereign. The decision goes into the logbook, signed `captain`.
    Answer { petition: String, text: String },
    /// List the petitions waiting for the sovereign.
    Petitions,
    /// Follow a record back to its purpose: exec/N, exec/N#SEQ, petition/N or log/N.
    Why { target: Ref },
    /// Print the logbook, or seal a day of it into the Canon.
    Log {
        /// Only this day (YYYY-MM-DD, UTC).
        #[arg(long)]
        date: Option<String>,
        #[command(subcommand)]
        action: Option<LogAction>,
    },
}

#[derive(Subcommand)]
enum LogAction {
    /// Render a day's watches to markdown and seal them at <world>/logbook/<date>.md.
    Seal {
        #[arg(long)]
        date: String,
    },
}

fn main() -> ExitCode {
    match main_with(Cli::parse()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("theseus: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Where events go: an append-only file, stdout as JSON lines, and the crash injector.
pub struct Sink {
    file: Option<File>,
    stdout: bool,
    crash: Option<CrashAt>,
    counts: BTreeMap<String, u32>,
}

impl Sink {
    pub fn emit(&mut self, event: &impl Serialize) {
        let value = serde_json::to_value(event).expect("events serialize");
        let line = format!("{value}\n");
        if let Some(file) = &mut self.file {
            file.write_all(line.as_bytes()).expect("write event log");
        }
        if self.stdout {
            // A reader that went away (`| head`) ends the stream, not the run: the ledger and
            // the event file still record everything.
            let mut out = std::io::stdout().lock();
            self.stdout = out
                .write_all(line.as_bytes())
                .and_then(|()| out.flush())
                .is_ok();
        }
        let name = value["event"].as_str().unwrap_or_default().to_owned();
        let n = self.counts.entry(name.clone()).or_default();
        *n += 1;
        if let Some(crash) = &self.crash
            && crash.matches(&name, value["seq"].as_u64(), *n)
        {
            std::process::abort();
        }
    }
}

fn main_with(cli: Cli) -> Result<ExitCode, Box<dyn std::error::Error>> {
    if let Some(dir) = cli.db.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let json_out = matches!(
        &cli.command,
        Command::Run { output, .. } | Command::Resume { output, .. } if output.json
    );
    let sink = Rc::new(RefCell::new(Sink {
        file: cli
            .events
            .as_ref()
            .map(|p| OpenOptions::new().create(true).append(true).open(p))
            .transpose()?,
        stdout: json_out,
        crash: CrashAt::from_env()?,
        counts: BTreeMap::new(),
    }));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    match cli.command {
        Command::Run {
            goal,
            serves,
            model,
            role,
            models,
            output,
        } => {
            let setup = Setup {
                db: &cli.db,
                catalog: models.catalog.as_deref(),
                max_turns: models.max_turns,
                mode: output.mode(),
                sink,
            };
            let args = RunArgs {
                goal,
                serves,
                model,
                role,
            };
            let exit = runtime.block_on(run::start(args, &cli.world, &setup))?;
            Ok(exit_code(&exit))
        }
        Command::Exec { file, origin } => {
            let mut engine = engine(&cli.db, &cli.world, &sink)?;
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
            Ok(ExitCode::SUCCESS)
        }
        Command::Resume { models, output } => {
            let ledger = Ledger::open(&cli.db)?;
            let setup = Setup {
                db: &cli.db,
                catalog: models.catalog.as_deref(),
                max_turns: models.max_turns,
                mode: output.mode(),
                sink: sink.clone(),
            };
            let mut code = ExitCode::SUCCESS;
            for run in ledger.open_runs()? {
                let exit = runtime.block_on(run::drive(run, &setup))?;
                if exit_code(&exit) != ExitCode::SUCCESS {
                    code = ExitCode::FAILURE;
                }
            }
            let mut engine = engine(&cli.db, &cli.world, &sink)?;
            for id in engine.ledger.resumable()? {
                if engine.ledger.run_of(id)?.is_none() {
                    print(id, engine.run(id)?);
                }
            }
            Ok(code)
        }
        Command::Answer { petition, text } => {
            let id = PetitionId(
                petition
                    .strip_prefix("petition/")
                    .unwrap_or(&petition)
                    .parse()
                    .map_err(|_| format!("not a petition: {petition:?}"))?,
            );
            let mut engine = engine(&cli.db, &cli.world, &sink)?;
            engine.answer(id, &text)?;
            let entry = engine
                .ledger
                .logbook(None)?
                .into_iter()
                .rfind(|e| e.cites == [Ref::Petition(id)] && e.call.is_none());
            match entry {
                Some(e) => println!("{id} answered; the captain's decision is {}", e.id),
                None => println!("{id} answered"),
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Petitions => {
            let ledger = Ledger::open(&cli.db)?;
            let open = ledger.open_petitions()?;
            if open.is_empty() {
                println!("no petitions are waiting");
            }
            for p in open {
                let task = match ledger.run_of(p.execution)? {
                    Some(run) => {
                        let task = ledger.task(ledger.run(run)?.task)?;
                        format!(" · {run} · {} {:?}", task.id, task.title)
                    }
                    None => String::new(),
                };
                println!(
                    "{} · {}#{}{task}\n    {}",
                    p.id, p.execution, p.seq, p.question
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Why { target } => {
            let ledger = Ledger::open(&cli.db)?;
            print!("{}", why::why(&ledger, &cli.world, target)?);
            Ok(ExitCode::SUCCESS)
        }
        Command::Log { date, action: None } => {
            let ledger = Ledger::open(&cli.db)?;
            print!("{}", logbook::render(&ledger.logbook(date.as_deref())?));
            Ok(ExitCode::SUCCESS)
        }
        Command::Log {
            action: Some(LogAction::Seal { date }),
            ..
        } => {
            let ledger = Ledger::open(&cli.db)?;
            let entries = ledger.logbook(Some(&date))?;
            if entries.is_empty() {
                return Err(Box::new(Failure(format!(
                    "no logbook entries on {date}; nothing to seal"
                ))));
            }
            let markdown = logbook::markdown(&date, &entries);
            let mut canon = Canon::open(&cli.world)?;
            let commit = canon.seal_logbook(date.parse()?, &markdown)?;
            println!(
                "sealed {} entries at {}/logbook/{date}.md in commit {commit}",
                entries.len(),
                cli.world.display()
            );
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// A run that ended for want of budget, by a provider failure, or by abort did not finish its
/// work; the process says so in its exit status.
fn exit_code(exit: &Exit) -> ExitCode {
    match exit {
        Exit::Suspended { .. } | Exit::Ended(StopReason::Stop | StopReason::Concluded { .. }) => {
            ExitCode::SUCCESS
        }
        Exit::Ended(_) => ExitCode::FAILURE,
    }
}

/// An engine for executions outside a run: it reads the World when there is one.
fn engine(
    db: &std::path::Path,
    world: &std::path::Path,
    sink: &Rc<RefCell<Sink>>,
) -> Result<Engine, Box<dyn std::error::Error>> {
    let mut engine = Engine::new(Ledger::open(db)?);
    engine.planks.0.insert("binary".into(), run::BINARY.into());
    if world.is_dir() {
        engine.canon = Some(Rc::new(Canon::open(world)?));
    }
    let sink = sink.clone();
    engine.subscribe(move |event: &Event| sink.borrow_mut().emit(event));
    Ok(engine)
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

/// Test-only crash injection. `THESEUS_CRASH_AT=<seq>:<after-intent|after-effect|after-outcome>`
/// aborts the process right after that step of call `seq` is committed (or performed), in any
/// execution. `THESEUS_CRASH_AT=<Event>:<n>` aborts right after the n-th event of that name
/// (loop or engine) this process emits, e.g. `ToolExecutionEnd:1`.
struct CrashAt {
    at: Point,
    n: u64,
}

enum Point {
    Journal(&'static str),
    Event(String),
}

impl CrashAt {
    fn from_env() -> Result<Option<CrashAt>, String> {
        let Ok(spec) = std::env::var("THESEUS_CRASH_AT") else {
            return Ok(None);
        };
        let bad = || {
            format!(
                "THESEUS_CRASH_AT={spec:?}: expected <seq>:<after-intent|after-effect|after-outcome> or <Event>:<n>"
            )
        };
        let (head, tail) = spec.split_once(':').ok_or_else(bad)?;
        let crash = match head.parse::<Seq>() {
            Ok(seq) => CrashAt {
                at: Point::Journal(match tail {
                    "after-intent" => "JournalIntent",
                    "after-effect" => "JournalEffect",
                    "after-outcome" => "JournalOutcome",
                    _ => return Err(bad()),
                }),
                n: u64::from(seq),
            },
            Err(_) => CrashAt {
                at: Point::Event(head.to_owned()),
                n: tail.parse().map_err(|_| bad())?,
            },
        };
        Ok(Some(crash))
    }

    /// `seq` is the event's journal seq, `count` how many events of this name came so far.
    fn matches(&self, name: &str, seq: Option<u64>, count: u32) -> bool {
        match &self.at {
            Point::Journal(event) => *event == name && seq == Some(self.n),
            Point::Event(event) => event == name && u64::from(count) == self.n,
        }
    }
}
