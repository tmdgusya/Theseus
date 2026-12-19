mod budget;
mod helm;
mod logbook;
mod print;
mod why;

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use serde::Serialize;
use serde_json::{Value, json};
use theseus_crew::{Crew, DispatchOptions, Observer, Order, Setup, Signal};
use theseus_host::canon::Canon;
use theseus_host::ledger::{
    Autonomy, EntryId, ExecutionId, Ledger, Origin, PetitionId, PlankSet, Ref, RunId, Seq, Status,
};
use theseus_host::{Engine, Event, Launch, RunOutcome};
use theseus_loop::{Exit, StopReason};
use theseus_tui::{Palette, Renderer, TuiOptions};

/// Which binary this is: the `binary` plank.
pub const BINARY: &str = env!("THESEUS_GIT_SHA");

#[derive(Parser)]
#[command(
    name = "theseus",
    version,
    about = "An agent whose every action is a journaled script that traces back to its purpose."
)]
struct Cli {
    /// Without one, on a terminal: `tui`.
    #[command(subcommand)]
    command: Option<Command>,
    /// Append every event (loop, engine and crew) to this file as a JSON line.
    #[arg(long, global = true)]
    events: Option<PathBuf>,
    /// The ledger.
    #[arg(long, global = true, default_value = ".theseus/ledger.sqlite")]
    db: PathBuf,
    /// The World: the Canon bundle Tasks serve, `canon.*` reads, and `crew/` overrides roles in.
    #[arg(long, global = true, default_value = "world")]
    world: PathBuf,
    /// The ship's configuration; its `[budget]` caps spend (default: config.toml beside the ledger).
    #[arg(long, global = true)]
    config: Option<PathBuf>,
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

#[derive(clap::Args)]
struct Models {
    /// Model catalog TOML (default: ~/.config/theseus/models.toml).
    #[arg(long)]
    catalog: Option<PathBuf>,
    /// Model requests a run may make (default: its role's budget).
    #[arg(long)]
    max_turns: Option<u32>,
}

#[derive(Subcommand)]
enum Command {
    /// Work toward a goal: create a Task serving a Goal, and run a crew of one role on it.
    Run {
        goal: String,
        /// The Goal (a Canon concept) the Task serves. Default: the World's Vision itself.
        #[arg(long)]
        serves: Option<String>,
        /// The crew role that works the Task (see `theseus crew`).
        #[arg(long, default_value = "crew")]
        role: String,
        /// One model for the run, with no fallback: a catalog alias or provider/id, or
        /// `mock:<file>` for canned turns. Default: the role's models, in fallback order.
        #[arg(long)]
        model: Option<String>,
        #[command(flatten)]
        models: Models,
        #[command(flatten)]
        output: Output,
    },
    /// Send proposed Tasks whose dependencies are done to crews of their roles, several at once.
    Dispatch {
        /// Crews at sea at once.
        #[arg(long, default_value_t = 4)]
        max: usize,
        /// L0 asks the sovereign before every dispatch; L1 dispatches Tasks inside a Voyage and
        /// asks for the rest; L2 proposes a Voyage for those and dispatches them too.
        #[arg(long, default_value = "L1")]
        autonomy: Autonomy,
        #[command(flatten)]
        models: Models,
        #[command(flatten)]
        output: Output,
    },
    /// List the crew's roles: what each may call, which models it uses, where it is defined.
    Crew {
        /// Show this role alone, with the exact declarations (.d.ts) its runs are given.
        role: Option<String>,
    },
    /// Run a TypeScript file as a new execution, outside any run.
    Exec {
        file: PathBuf,
        #[arg(long, default_value = "waking")]
        origin: Origin,
    },
    /// Continue every run that has not ended (falling back to the next model where a provider
    /// failed), and rerun every lone execution that crashed or whose petition has been answered.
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
    /// Print the budgets in force and a day's spend against them, by origin, role and model.
    Budget {
        /// The day (YYYY-MM-DD, UTC). Default: today.
        #[arg(long)]
        date: Option<String>,
    },
    /// Print the logbook, or seal a day of it into the Canon.
    Log {
        /// Only this day (YYYY-MM-DD, UTC).
        #[arg(long)]
        date: Option<String>,
        #[command(subcommand)]
        action: Option<LogAction>,
    },
    /// The bridge: watch the World, the Deck and the logbook live; set goals, dispatch, answer
    /// petitions and ask for corrections from the Console.
    Tui(TuiArgs),
}

#[derive(Args)]
struct TuiArgs {
    /// The crew role that works a goal typed in the Console (see `theseus crew`).
    #[arg(long, default_value = "crew")]
    role: String,
    /// The Goal those Tasks serve. Default: the World's Vision itself.
    #[arg(long)]
    serves: Option<String>,
    /// One model for every run the Console starts, as for `theseus run`. Default: the role's.
    #[arg(long)]
    model: Option<String>,
    #[command(flatten)]
    models: Models,
    /// `/dispatch`: crews at sea at once.
    #[arg(long, default_value_t = 4)]
    max: usize,
    /// `/dispatch`: the autonomy level (see `theseus dispatch`).
    #[arg(long, default_value = "L1")]
    autonomy: Autonomy,
    /// aegean, labyrinth, minotaur, ariadne or athena.
    #[arg(long)]
    palette: Option<Palette>,
    /// How the departure splash draws the scene: braille, block, ascii or silhouette.
    #[arg(long)]
    renderer: Option<Renderer>,
    /// A still picture: no waves, stars or oars moving.
    #[arg(long)]
    no_motion: bool,
    /// Open on the views, without the departure splash.
    #[arg(long)]
    no_splash: bool,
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

/// Where events go: an append-only file, stdout as JSON lines, and the crash injector. Crews
/// emit from their own threads; each event is one whole line.
pub struct Sink {
    file: Option<File>,
    stdout: bool,
    crash: Option<CrashAt>,
    counts: BTreeMap<String, u32>,
}

impl Sink {
    /// An event, tagged with the run it belongs to when it comes from one.
    pub fn emit(&mut self, run: Option<RunId>, event: &impl Serialize) {
        let mut value = serde_json::to_value(event).expect("events serialize");
        if let (Some(run), Value::Object(fields)) = (run, &mut value) {
            fields.insert("run".into(), json!(run.to_string()));
        }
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

type Shared = Arc<Mutex<Sink>>;

/// A lock whose holder panicked still guards whole values: each holder writes whole lines and
/// whole entries.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a command prints for people besides the event stream.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Show {
    /// Nothing: `--json` streams the events instead.
    Nothing,
    /// One run's turns, scripts and results.
    Run,
    /// The dispatcher's decisions and the crews coming and going; their turns stay in the events.
    Swarm,
}

impl Output {
    fn show(&self, swarm: bool) -> Show {
        match (self.json, swarm) {
            (true, _) => Show::Nothing,
            (false, false) => Show::Run,
            (false, true) => Show::Swarm,
        }
    }
}

fn observer(sink: &Shared, show: Show) -> Observer {
    let sink = sink.clone();
    Arc::new(move |signal: Signal<'_>| {
        let mut sink = lock(&sink);
        match signal {
            Signal::Loop { run, event } => {
                sink.emit(Some(run), event);
                if show == Show::Run {
                    print::loop_event(event);
                }
            }
            Signal::Host { run, event } => sink.emit(run, event),
            Signal::Crew(event) => {
                sink.emit(None, event);
                if show != Show::Nothing {
                    print::crew_event(event);
                }
            }
        }
    })
}

fn setup(db: &Path, models: Models, observer: Observer) -> Setup {
    let mut planks = PlankSet::default();
    planks.0.insert("binary".into(), BINARY.into());
    Setup {
        db: db.to_path_buf(),
        catalog: models.catalog,
        max_turns: models.max_turns,
        planks,
        observer,
    }
}

fn main_with(cli: Cli) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let command = match cli.command {
        Some(command) => command,
        None if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() => {
            let defaults =
                TuiArgs::augment_args(clap::Command::new("tui")).try_get_matches_from(["tui"])?;
            Command::Tui(TuiArgs::from_arg_matches(&defaults)?)
        }
        None => {
            Cli::command().print_help()?;
            return Ok(ExitCode::from(2));
        }
    };
    if let Some(dir) = cli.db.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    if !matches!(command, Command::Crew { .. }) {
        let config = cli
            .config
            .clone()
            .unwrap_or_else(|| cli.db.with_file_name("config.toml"));
        budget::apply(&Ledger::open(&cli.db)?, &config)?;
    }
    let json_out = matches!(
        &command,
        Command::Run { output, .. } | Command::Resume { output, .. } | Command::Dispatch { output, .. }
            if output.json
    );
    let sink: Shared = Arc::new(Mutex::new(Sink {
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
    match command {
        Command::Run {
            goal,
            serves,
            role,
            model,
            models,
            output,
        } => {
            let show = output.show(false);
            let setup = setup(&cli.db, models, observer(&sink, show));
            let order = Order {
                goal,
                serves,
                role,
                model,
            };
            let (task, exit) = runtime.block_on(theseus_crew::start(&setup, &cli.world, order))?;
            if show == Show::Run {
                print::run_exit(&Ledger::open(&cli.db)?, task, &exit);
            }
            Ok(exit_code(&exit))
        }
        Command::Dispatch {
            max,
            autonomy,
            models,
            output,
        } => {
            let show = output.show(true);
            let setup = setup(&cli.db, models, observer(&sink, show));
            let options = DispatchOptions {
                max,
                autonomy,
                world: cli.world.clone(),
            };
            let tally = runtime.block_on(theseus_crew::dispatch(&setup, &options))?;
            if show != Show::Nothing {
                print::tally(&Ledger::open(&cli.db)?, &tally);
            }
            for (task, failure) in &tally.failures {
                eprintln!("theseus: {task}: {failure}");
            }
            Ok(if tally.failures.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Command::Crew { role } => {
            let crew = if cli.world.is_dir() {
                let canon = Canon::open(&cli.world)?;
                Crew::load(Some(canon.bundle()))?
            } else {
                Crew::builtin()
            };
            match role {
                Some(name) => print!("{}", print::crew_role(crew.role(&name)?)),
                None => print!("{}", print::crew(&crew)),
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Exec { file, origin } => {
            let mut engine = engine(&cli.db, &cli.world, &sink)?;
            let code =
                std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let id = engine.start(Launch {
                code,
                origin,
                role: helm::OPERATOR.into(),
                model: None,
                run_id: None,
            })?;
            print(id, engine.run(id)?);
            Ok(ExitCode::SUCCESS)
        }
        Command::Resume { models, output } => {
            // A fantasy's practice run is never resumed: rerun on the waking engine below, it
            // would perform for real what it only practiced. One a crash left behind is
            // discarded first, without effects.
            let stranded = Ledger::open(&cli.db)?.resumable()?;
            if theseus_fantasy::Practice::open(&cli.db)?.discard_unfinished()? > 0 {
                let ledger = Ledger::open(&cli.db)?;
                for id in stranded {
                    let e = ledger.execution(id)?;
                    if e.status == Status::Failed
                        && let Some(outcome) = e.outcome
                    {
                        print(id, serde_json::from_value(outcome)?);
                    }
                }
            }
            let ledger = Ledger::open(&cli.db)?;
            let show = output.show(false);
            let setup = setup(&cli.db, models, observer(&sink, show));
            let mut code = ExitCode::SUCCESS;
            for run in ledger.open_runs()? {
                let task = ledger.run(run)?.task;
                let exit = runtime.block_on(theseus_crew::sail(&setup, task))?;
                theseus_crew::settle(&setup, &ledger, task)?;
                if show == Show::Run {
                    print::run_exit(&ledger, task, &exit);
                }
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
            match answer(&mut engine, id, &text)? {
                Some(entry) => println!("{id} answered; the captain's decision is {entry}"),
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
                    None => match ledger.dispatch_by_gate(p.execution)? {
                        Some(d) => {
                            let task = ledger.task(d.task)?;
                            format!(" · dispatch gate · {} {:?}", task.id, task.title)
                        }
                        None => String::new(),
                    },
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
        Command::Budget { date } => {
            print!(
                "{}",
                budget::report(&Ledger::open(&cli.db)?, date.as_deref())?
            );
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
            println!(
                "{}",
                logbook::seal(&Ledger::open(&cli.db)?, &cli.world, &date)?
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Tui(args) => {
            let helm = helm::Helm::new(
                setup(&cli.db, args.models, observer(&sink, Show::Nothing)),
                &cli.world,
                sink.clone(),
                helm::Orders {
                    role: args.role,
                    serves: args.serves,
                    model: args.model,
                    max: args.max,
                    autonomy: args.autonomy,
                },
            );
            let aboard = helm.aboard();
            let mut opts = TuiOptions::new(&cli.db, &cli.world, Box::new(helm));
            opts.palette = args.palette.unwrap_or(opts.palette);
            opts.renderer = args.renderer.unwrap_or(opts.renderer);
            opts.motion = !args.no_motion;
            opts.splash = !args.no_splash;
            theseus_tui::run(opts)?;
            let at_sea = aboard.load(std::sync::atomic::Ordering::SeqCst);
            if at_sea > 0 {
                eprintln!(
                    "theseus: {at_sea} voyage(s) still at sea stopped where they stood; `theseus resume` sails them on"
                );
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// `theseus answer`: the sovereign's answer reaches the petition, the parked call and the
/// logbook in one transaction, the logbook line signed by the Captain. Returns that line.
fn answer(
    engine: &mut Engine,
    petition: PetitionId,
    text: &str,
) -> theseus_host::ledger::Result<Option<EntryId>> {
    engine.answer(petition, text)?;
    Ok(engine
        .ledger
        .logbook(None)?
        .into_iter()
        .rfind(|e| e.cites == [Ref::Petition(petition)] && e.call.is_none())
        .map(|e| e.id))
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
fn engine(db: &Path, world: &Path, sink: &Shared) -> Result<Engine, Box<dyn std::error::Error>> {
    let mut engine = Engine::new(Ledger::open(db)?);
    engine.planks.0.insert("binary".into(), BINARY.into());
    if world.is_dir() {
        engine.canon = Some(Rc::new(Canon::open(world)?));
    }
    let sink = sink.clone();
    engine.subscribe(move |event: &Event| lock(&sink).emit(None, event));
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
/// (loop, engine or crew) this process emits, e.g. `ToolExecutionEnd:1`.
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
