mod autonomy;
mod budget;
mod config;
mod connect;
mod fonts;
mod ground;
mod helm;
mod keep;
mod literals;
mod logbook;
mod panel;
mod pictures;
mod print;
mod proposals;
mod reading;
mod resume;
mod shield;
mod ship;
mod speech;
mod why;
mod words;

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use serde::Serialize;
use serde_json::{Value, json};
use theseus_crew::talk::{self, Talker};
use theseus_crew::{
    CancellationToken, Crew, DispatchOptions, Errand, Fleet, Observer, Order, Sender, Setup, Signal,
};
use theseus_dream::Order as DreamOrder;
use theseus_host::canon::Canon;
use theseus_host::ledger::{
    Autonomy, EntryId, ExecutionId, Hold, Ledger, Mode, Origin, PetitionId, PlankSet, Ref, RunId,
    Seq, Status, TaskId, kept, plain_json,
};
use theseus_host::shield::Shield;
use theseus_host::{Engine, Event, Launch, RunOutcome};
use theseus_lang::Lang;
use theseus_loop::{Exit, StopReason};
use theseus_tui::{Palette, Renderer, TuiOptions};

use crate::words::Wrong;
use config::Config;
use print::{complain, say, show};
use theseus_host::ledger::files;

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
    /// The ledger (default: `.theseus/ledger.sqlite` in the project).
    #[arg(long = "db", global = true, value_name = "DB")]
    db_arg: Option<PathBuf>,
    /// The World: the Canon bundle Tasks serve, `canon.*` reads, and `crew/` overrides roles in
    /// (default: the nearest `world/` from here up to the top of the git repository; in the home
    /// directory, the user's own in `$THESEUS_HOME` or `~/.local/share/theseus`).
    #[arg(long = "world", global = true, value_name = "WORLD")]
    world_arg: Option<PathBuf>,
    #[arg(skip)]
    db: PathBuf,
    #[arg(skip)]
    world: PathBuf,
    /// The name of the project the ship was found in.
    #[arg(skip)]
    project: Option<String>,
    /// Neither `--world` nor `--db` was given.
    #[arg(skip)]
    found: bool,
    /// The ship's configuration; its `[budget]` caps spend (default: config.toml beside
    /// the ledger, over the defaults in ~/.config/theseus/config.toml).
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
    /// Say something to Theseus and print its answer. Work it offers waits for `theseus start`.
    Say {
        text: String,
        /// Begin a new conversation instead of going on with the last one.
        #[arg(long)]
        new: bool,
        /// One model for the answer, with no fallback, as for `theseus run`. Default: the models
        /// of the `theseus` role.
        #[arg(long)]
        model: Option<String>,
        #[command(flatten)]
        models: Models,
        #[command(flatten)]
        output: Output,
    },
    /// Start a Task that Theseus offered in the conversation, and work it to its end.
    Start {
        /// task/N
        task: String,
        /// One model for the run, with no fallback. Default: the role's models.
        #[arg(long)]
        model: Option<String>,
        #[command(flatten)]
        models: Models,
        #[command(flatten)]
        output: Output,
    },
    /// Say something to the crew of a Task that is being worked on, in whatever process. It hears it
    /// after the step it is on.
    Tell {
        /// task/N
        task: String,
        words: String,
    },
    /// Stop a Task that is being worked on, in whatever process, and wait until its crew is back.
    /// What it had done stays, and nothing takes it up again.
    Stop {
        /// task/N
        task: String,
    },
    /// Send proposed Tasks whose dependencies are done to crews of their roles, several at once.
    Dispatch {
        /// Crews at sea at once.
        #[arg(long, default_value_t = 4)]
        max: usize,
        /// L0 asks the sovereign before every dispatch; L1 dispatches Tasks inside a Voyage and
        /// asks for the rest; L2 proposes a Voyage for those and dispatches them too. `ask`, `pilot`
        /// and `auto` name the same levels.
        #[arg(long, default_value = "L1", value_parser = autonomy::level)]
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
    /// Answer every message still waiting, continue every run that has not ended (falling back to the next model where a provider
    /// failed), and rerun every lone execution that crashed or whose petition has been answered.
    Resume {
        #[command(flatten)]
        models: Models,
        #[command(flatten)]
        output: Output,
    },
    /// Answer a petition as the sovereign. The decision goes into the logbook, signed `captain`.
    /// A yes or no takes `approve` or `reject`, with words after a colon if you like.
    Answer { petition: String, text: String },
    /// List the petitions waiting for the sovereign.
    Petitions,
    /// List the changes to the World that crews propose and that wait for you.
    Proposals,
    /// Approve a proposed change: it is written into the World and committed. Run it again for a
    /// change that is approved and could not be written.
    Approve {
        /// proposal/N
        proposal: String,
    },
    /// Turn a proposed change down. Nothing in the World changes.
    Reject {
        /// proposal/N
        proposal: String,
        /// Why, for whoever proposed it.
        reason: Vec<String>,
    },
    /// Follow a record back to its purpose: task/N, exec/N, exec/N#SEQ, petition/N, log/N, proposal/N or offer/N; or a plank
    /// the night applied, `<plank>@v<N>` (such as procedure/guard@v1), back to the waking runs
    /// that motivated it.
    Why { target: String },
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
    /// The bridge: talk with Theseus, and follow its goals, work, history and knowledge live; set
    /// goals, dispatch, answer petitions and ask for corrections. It keeps the ship while it is open:
    /// Theseus sleeps and dreams when the sovereign steps away.
    Tui(TuiArgs),
    /// Keep the ship headless: dream when Theseus sleeps, apply what the night prepared once
    /// nobody sails, and dispatch proposed Tasks on a schedule. Runs until stopped.
    Watch {
        /// Seconds between two dispatch rounds.
        #[arg(long, default_value_t = 600)]
        every: u64,
        /// Crews at sea at once.
        #[arg(long, default_value_t = 4)]
        max: usize,
        /// The autonomy level (see `theseus dispatch`).
        #[arg(long, default_value = "L1", value_parser = autonomy::level)]
        autonomy: Autonomy,
        #[command(flatten)]
        models: Models,
    },
    /// Sleep now, turn dreaming off or on, or see where the dream keeper stands.
    Dream {
        #[command(subcommand)]
        action: DreamAction,
    },
    /// Show whether every character Theseus prints has a font here, or install the missing ones.
    Fonts {
        #[command(subcommand)]
        action: Option<fonts::Command>,
    },
    #[command(flatten)]
    Connect(connect::cli::Command),
}

#[derive(Subcommand)]
enum DreamAction {
    /// Sleep now, to the morning report, then apply what the dream prepared. Given to the keeper
    /// when `theseus tui` or `theseus watch` keeps the ship.
    Now {
        /// Model catalog TOML (default: ~/.config/theseus/models.toml).
        #[arg(long)]
        catalog: Option<PathBuf>,
    },
    /// Theseus no longer falls asleep; a dream in progress goes straight to its report.
    Off,
    On,
    /// Who keeps the ship, the scheduler, what the day's dreams may still spend, the last dream.
    Status,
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
    /// How much Theseus may do by itself when the bridge opens: ask, pilot, auto or yolo (or L0,
    /// L1, L2). Shift+Tab changes it, and asks before yolo. Default: `autonomy` under `[bridge]` in the configuration,
    /// else pilot.
    #[arg(long, value_parser = Mode::named)]
    autonomy: Option<Mode>,
    /// aegean, labyrinth, minotaur, ariadne or athena.
    #[arg(long)]
    palette: Option<Palette>,
    /// How the opening screen draws the ship: braille, block, ascii or silhouette.
    #[arg(long)]
    renderer: Option<Renderer>,
    /// A still picture: no waves, stars or oars moving.
    #[arg(long)]
    no_motion: bool,
    /// Open at once, without the thread running from the ship to the box.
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
    // a drawing is drawn by a process of its own, which is this
    if let Some(drawn) = theseus_tui::draw_svg(
        std::env::args_os()
            .skip(1)
            .map_while(|a| a.into_string().ok()),
    ) {
        return if drawn {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let mut cli = Cli::parse();
    let under = std::env::var(theseus_host::UNDER).unwrap_or_default();
    if !under.is_empty()
        && let Some(what) = sovereigns(cli.command.as_ref())
    {
        complain!(
            "theseus: `{what}` is for the user to say, and this is a script's command ({under}). A script asks with petition.ask and suggests changes with canon.propose"
        );
        return ExitCode::FAILURE;
    }
    // Connecting a model and installing fonts need no ship, and lay none down.
    if let Some(Command::Connect(_) | Command::Fonts { .. }) = &cli.command {
        let ran = match cli.command {
            Some(Command::Connect(command)) => connect::cli::run(command),
            Some(Command::Fonts { action }) => fonts::run(action.as_ref()).map_err(Wrong::from),
            _ => Ok(()),
        };
        return match ran {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                complain!("theseus: {e}");
                ExitCode::FAILURE
            }
        };
    }
    // before git is run, which may run what a crew left in the repository
    if let Err(e) = shield::follow() {
        complain!("theseus: {}", config::mend(e));
        return ExitCode::FAILURE;
    }
    cli.found = cli.world_arg.is_none() && cli.db_arg.is_none();
    let berth = ship::locate(cli.world_arg.take(), cli.db_arg.take())
        .and_then(|berth| cli.enter(berth.project.as_deref()).map(|()| berth));
    match berth {
        Ok(berth) => (cli.world, cli.db) = (berth.world, berth.db),
        Err(e) => {
            complain!("theseus: {e}");
            return ExitCode::FAILURE;
        }
    }
    match main_with(cli) {
        Ok(code) => code,
        Err(e) => {
            let e = e.to_string();
            complain!("theseus: {e}");
            if !under.is_empty() && e.to_lowercase().contains("read-only") {
                complain!(
                    "theseus: this is a script's command ({under}), and if the shield is on, Theseus's own files are read-only for it. What only reads works, and so does another ledger (--db)"
                );
            }
            ExitCode::FAILURE
        }
    }
}

/// The name of `command` if it decides something in the user's name, and so is not for a crew to
/// run. What only reads is for everyone, and so is `exec`: it runs a script as a crew's own are.
fn sovereigns(command: Option<&Command>) -> Option<&'static str> {
    use connect::cli::Command as Connect;
    Some(match command {
        // the bridge takes the sovereign's word for everything, and may open in yolo
        None | Some(Command::Tui(_)) => "theseus tui",
        Some(command) => match command {
            Command::Approve { .. } => "theseus approve",
            Command::Reject { .. } => "theseus reject",
            Command::Answer { .. } => "theseus answer",
            Command::Start { .. } => "theseus start",
            Command::Stop { .. } => "theseus stop",
            Command::Tell { .. } => "theseus tell",
            Command::Run { .. } => "theseus run",
            Command::Say { .. } => "theseus say",
            Command::Dispatch { .. } => "theseus dispatch",
            Command::Resume { .. } => "theseus resume",
            Command::Watch { .. } => "theseus watch",
            Command::Log {
                action: Some(LogAction::Seal { .. }),
                ..
            } => "theseus log seal",
            Command::Dream {
                action: DreamAction::Now { .. } | DreamAction::Off | DreamAction::On,
            } => "theseus dream",
            Command::Connect(Connect::Login {
                provider: Some(_), ..
            }) => "theseus login",
            Command::Connect(Connect::Logout { .. }) => "theseus logout",
            Command::Fonts {
                action: Some(fonts::Command::Install),
            } => "theseus fonts install",
            Command::Fonts {
                action: Some(fonts::Command::Set { yes: true }),
            } => "theseus fonts set",
            Command::Fonts {
                action: Some(fonts::Command::Undo),
            } => "theseus fonts undo",
            Command::Connect(Connect::Model { alias: Some(_), .. }) => "theseus model",
            Command::Connect(
                Connect::Models { .. } | Connect::Model { .. } | Connect::Login { .. },
            )
            | Command::Tui(_)
            | Command::Crew { .. }
            | Command::Exec { .. }
            | Command::Fonts {
                action: None | Some(fonts::Command::Set { yes: false }),
            }
            | Command::Petitions
            | Command::Proposals
            | Command::Why { .. }
            | Command::Budget { .. }
            | Command::Log { action: None, .. }
            | Command::Dream {
                action: DreamAction::Status,
            } => return None,
        },
    })
}

impl Cli {
    /// Works from the top of `project`, whichever of its folders Theseus was started in. Paths
    /// given on the command line keep meaning what they meant there.
    fn enter(&mut self, project: Option<&Path>) -> Result<(), String> {
        let Some(project) = project else {
            return Ok(());
        };
        self.project = project
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        let from = std::env::current_dir().map_err(ship::nowhere)?;
        if from == project {
            return Ok(());
        }
        let place = |p: &mut PathBuf| *p = from.join(&*p);
        let canned = |spec: &mut String| {
            if let Some(file) = spec.strip_prefix("mock:") {
                *spec = format!("mock:{}", from.join(file).display());
            }
        };
        self.events.iter_mut().for_each(place);
        self.config.iter_mut().for_each(place);
        match &mut self.command {
            Some(
                Command::Run { model, models, .. }
                | Command::Say { model, models, .. }
                | Command::Start { model, models, .. },
            ) => {
                model.iter_mut().for_each(canned);
                models.catalog.iter_mut().for_each(place);
            }
            Some(Command::Tui(TuiArgs { model, models, .. })) => {
                model.iter_mut().for_each(canned);
                models.catalog.iter_mut().for_each(place);
            }
            Some(
                Command::Dispatch { models, .. }
                | Command::Resume { models, .. }
                | Command::Watch { models, .. },
            ) => models.catalog.iter_mut().for_each(place),
            Some(Command::Dream {
                action: DreamAction::Now { catalog },
            }) => catalog.iter_mut().for_each(place),
            Some(Command::Exec { file, .. }) => place(file),
            _ => {}
        }
        std::env::set_current_dir(project).map_err(|e| format!("{}: {e}", project.display()))
    }
}

/// What a command comes to in a project where nothing was started: `None` when it can go ahead.
fn nothing_yet(command: &Command, project: &str, world: &Path) -> Result<Option<ExitCode>, String> {
    let nothing = format!("nothing has been started in {project} yet");
    match command {
        Command::Tui(_)
        | Command::Crew { .. }
        | Command::Exec { .. }
        | Command::Fonts { .. }
        | Command::Connect(_)
        // answered also where there is no World yet, and told why when it cannot be
        | Command::Say { .. } => Ok(None),
        Command::Run { .. } | Command::Watch { .. } => {
            if theseus_genesis::Ship::is_blank(world) {
                return Err(format!(
                    "{nothing}: run `theseus` there and state the first goal"
                ));
            }
            Ok(None)
        }
        Command::Petitions
        | Command::Proposals
        | Command::Budget { .. }
        | Command::Log { action: None, .. }
        | Command::Resume { .. }
        | Command::Dispatch { .. }
        | Command::Dream {
            action: DreamAction::Status,
        } => {
            say!("{nothing}");
            Ok(Some(ExitCode::SUCCESS))
        }
        Command::Start { .. }
        | Command::Stop { .. }
        | Command::Tell { .. }
        | Command::Answer { .. }
        | Command::Approve { .. }
        | Command::Reject { .. }
        | Command::Why { .. }
        | Command::Log { .. }
        | Command::Dream { .. } => Err(nothing),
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
        theseus_crew::without_bytes(&mut value);
        let line = format!("{value}\n");
        if let Some(file) = &mut self.file {
            file.write_all(line.as_bytes()).expect("write event log");
        }
        if self.stdout {
            // A reader that went away (`| head`) ends the stream, not the run: the ledger and
            // the event file still record everything.
            let mut out = std::io::stdout().lock();
            self.stdout = out
                .write_all(format!("{}\n", plain_json(line.trim_end())).as_bytes())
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
        harbor: None,
        standing: None,
        reach: None,
        cancel: CancellationToken::new(),
        fleet: Fleet::default(),
        speaks: Default::default(),
    }
}

/// A plank the night applied, named as the morning report names it: `<plank>@v<N>`, or
/// `plank/<plank>@v<N>`.
fn plank_target(target: &str) -> Option<(&str, u32)> {
    let target = target.strip_prefix("plank/").unwrap_or(target);
    let (name, version) = target.rsplit_once("@v")?;
    Some((name, version.parse().ok()?)).filter(|(name, _)| name.contains('/'))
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
    let config = match &cli.config {
        Some(path) => Config::alone(path),
        None if cli.found => Config::over_defaults(cli.db.with_file_name("config.toml")),
        None => Config::alone(cli.db.with_file_name("config.toml")),
    };
    shield::keep(&cli.db);
    // Looking at a project writes nothing to it.
    if let (Some(project), false) = (&cli.project, cli.db.exists())
        && let Some(code) = nothing_yet(&command, project, &cli.world)?
    {
        return Ok(code);
    }
    if let Some(read) = reading::read(&command, !cli.found, &cli.db, &cli.world, &config) {
        return Ok(read.map(|()| ExitCode::SUCCESS)?);
    }
    // the bridge has its own place to say it
    if !matches!(command, Command::Tui(_)) {
        Shield::ours().when_down(|why| complain!("theseus: {}", shield::down(why).en()));
    }
    match command {
        Command::Crew { .. } => {}
        Command::Approve { .. } | Command::Reject { .. } if !cli.db.exists() => {
            return Err("nothing was proposed yet".into());
        }
        // it makes one once it is sure of an answer
        Command::Tui(_) | Command::Say { .. } if !cli.db.exists() => {}
        _ => ship::moor(&cli.db, &config)?,
    }
    let ship = |catalog: Option<PathBuf>| keep::Ship {
        db: cli.db.clone(),
        world: cli.world.clone(),
        config: config.clone(),
        catalog,
    };
    let json_out = matches!(
        &command,
        Command::Run { output, .. } | Command::Say { output, .. } | Command::Start { output, .. } | Command::Resume { output, .. } | Command::Dispatch { output, .. }
            if output.json
    );
    let sink: Shared = Arc::new(Mutex::new(Sink {
        file: cli
            .events
            .as_ref()
            .map(|p| files::open_with(OpenOptions::new().create(true).append(true), p))
            .transpose()?,
        stdout: json_out,
        crash: CrashAt::from_env()?,
        counts: BTreeMap::new(),
    }));
    let scribe = proposals::Scribe {
        db: &cli.db,
        world: &cli.world,
        sink: &sink,
        patience: proposals::PATIENCE,
    };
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
        Command::Say {
            text,
            new,
            model,
            models,
            output,
        } => {
            let show = output.show(false);
            let setup = connected(setup(&cli.db, models, observer(&sink, Show::Nothing)));
            let model = model.as_deref();
            let blank = theseus_genesis::Ship::is_blank(&cli.world);
            if blank
                && !cli.world.join("world.md").exists()
                && let Some(why) = ship::gone(&cli.world, &cli.db, false)
            {
                return Err(why.en().into());
            }
            talk::ready(&setup, &cli.world, model)?;
            if !cli.db.exists() {
                ship::moor(&cli.db, &config)?;
            }
            let conversation = if new {
                talk::open(&setup, &cli.world)?
            } else {
                talk::conversation(&setup, &cli.world)?
            };
            let ledger = Ledger::open(&cli.db)?;
            let said = ledger.say(conversation, &text, None)?;
            answer_waiting(&runtime, &setup, &cli.world, conversation, model)?;
            let message = ledger
                .talk(conversation)?
                .into_iter()
                .find(|m| m.id == said)
                .ok_or("the message is not in the ledger")?;
            let run = message.reply.ok_or("the message was not taken up")?;
            let exit = Exit::Ended(serde_json::from_value(
                ledger
                    .run(ledger.last_attempt(run)?)?
                    .stop
                    .ok_or("the answer did not end")?,
            )?);
            if show == Show::Run {
                print::show(&print::reply(&ledger, &message, &exit)?);
            }
            Ok(exit_code(&exit))
        }
        Command::Start {
            task,
            model,
            models,
            output,
        } => {
            let id = task_id(&task)?;
            let show = output.show(false);
            let setup = connected(setup(&cli.db, models, observer(&sink, show)));
            talk::start_offer(&setup, &cli.world, id, model.as_deref())?;
            let exit =
                runtime.block_on(talk::sail_offer(&setup, &cli.world, id, model.as_deref()))?;
            if show == Show::Run {
                print::run_exit(&Ledger::open(&cli.db)?, id, &exit);
            }
            Ok(exit_code(&exit))
        }
        Command::Tell { task, words } => {
            let ledger = Ledger::open(&cli.db)?;
            let word = ledger.say_to(task_id(&task)?, &words, &[])?;
            say!("said ({word}); its crew hears it after the step it is on: theseus why {word}");
            Ok(ExitCode::SUCCESS)
        }
        Command::Stop { task } => {
            let id = task_id(&task)?;
            let none = Models {
                catalog: None,
                max_turns: None,
            };
            let setup = setup(&cli.db, none, observer(&sink, Show::Nothing));
            let done =
                runtime.block_on(theseus_crew::stop(&setup, &cli.world, Autonomy::L1, id))?;
            let parts = (done
                .returning
                .iter()
                .chain(&done.ended)
                .chain(&done.declined))
            .filter(|t| **t != id)
            .copied()
            .collect::<Vec<_>>();
            for task in done.returning {
                runtime.block_on(theseus_crew::put_ashore(&setup, task))?;
            }
            let ledger = Ledger::open(&cli.db)?;
            let title = |t: TaskId| Ok::<_, theseus_host::ledger::Error>(ledger.task(t)?.title);
            say!("{id} {:?} stopped; what it had done stays", title(id)?);
            for part in parts {
                say!("  with it: {part} {:?}", title(part)?);
            }
            Ok(ExitCode::SUCCESS)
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
                autonomy: theseus_crew::fixed(autonomy),
                errand: Errand::new(Sender::Word),
                world: cli.world.clone(),
            };
            let tally = runtime.block_on(theseus_crew::dispatch(&setup, &options))?;
            if show != Show::Nothing {
                print::tally(&Ledger::open(&cli.db)?, &tally);
            }
            for (task, failure) in &tally.failures {
                complain!("theseus: {task}: {failure}");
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
                Crew::load(Some(canon.bundle()))
            } else {
                Crew::builtin()
            };
            match role {
                Some(name) => show(&print::crew_role(crew.role(&name)?)),
                None => show(&print::crew(&crew)),
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Exec { file, origin } => {
            let mut engine = engine(&cli.db, &cli.world, &sink)?;
            let code =
                files::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            // The rigging in force: its procedures declared ahead of the script, and stamped.
            let rig =
                theseus_night::rigging(&theseus_improve::Store::open(&cli.db)?, helm::OPERATOR)?;
            engine.planks.0.extend(rig.planks.0);
            let id = engine.start(Launch {
                code: format!("{}{code}", rig.prelude),
                origin,
                role: helm::OPERATOR.into(),
                model: None,
                run_id: None,
            })?;
            let _hold = Hold::execution(&cli.db, id)?;
            print(id, engine.run(id)?);
            Ok(ExitCode::SUCCESS)
        }
        Command::Resume { models, output } => {
            // A fantasy's practice run is never resumed: rerun on the waking engine below, it
            // would perform for real what it only practiced. One a crash left behind is
            // discarded first, without effects.
            // One the keeper practices now is its own to end.
            let stranded = Ledger::open(&cli.db)?.resumable()?;
            if !kept(&cli.db) && theseus_fantasy::Practice::open(&cli.db)?.discard_unfinished()? > 0
            {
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
            for conversation in resume::Left::read(&setup, &ledger)?.talks {
                answer_waiting(&runtime, &setup, &cli.world, conversation, None)?;
            }
            for task in talk::left_ashore(&setup)? {
                let exit = runtime.block_on(talk::sail_offer(&setup, &cli.world, task, None))?;
                if show == Show::Run {
                    print::run_exit(&ledger, task, &exit);
                }
            }
            runtime.block_on(theseus_crew::clear_up(&setup))?;
            let left = resume::Left::read(&setup, &ledger)?;
            for task in left.tasks.into_iter().chain(left.waiting) {
                let exit = runtime.block_on(theseus_crew::sail(&setup, task))?;
                theseus_crew::settle(&setup, &ledger, task)?;
                if show == Show::Run {
                    print::run_exit(&ledger, task, &exit);
                }
                if exit_code(&exit) != ExitCode::SUCCESS {
                    code = ExitCode::FAILURE;
                }
            }
            for (task, why) in left.stuck {
                complain!("theseus: {task} cannot go on yet: {}", why.en());
                code = ExitCode::FAILURE;
            }
            let mut engine = engine(&cli.db, &cli.world, &sink)?;
            for id in left.scripts {
                let _hold = Hold::execution(&cli.db, id)?;
                print(id, engine.run(id)?);
            }
            for said in scribe.finish() {
                match said {
                    Ok(said) => say!("{}", said.en()),
                    Err(said) => {
                        complain!("theseus: {said}");
                        code = ExitCode::FAILURE;
                    }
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
                Some(entry) => say!("{id} answered; the captain's decision is {entry}"),
                None => say!("{id} answered"),
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Approve { proposal } => {
            let id = proposals::parse_id(&proposal)?;
            say!("{}", scribe.end(scribe.approve(id)?)?.en());
            Ok(ExitCode::SUCCESS)
        }
        Command::Reject { proposal, reason } => {
            let id = proposals::parse_id(&proposal)?;
            let decided = scribe.decide(id, "reject", &reason.join(" "))?;
            say!("{}", scribe.end(decided)?.en());
            Ok(ExitCode::SUCCESS)
        }
        Command::Dream { action } => {
            let (order, catalog) = match action {
                DreamAction::Status => unreachable!("it only reads"),
                DreamAction::Now { catalog } => (DreamOrder::Now, catalog),
                DreamAction::Off => (DreamOrder::Off, None),
                DreamAction::On => (DreamOrder::On, None),
            };
            say!("{}", keep::order(&ship(catalog), order)?.en());
            Ok(ExitCode::SUCCESS)
        }
        Command::Watch {
            every,
            max,
            autonomy,
            models,
        } => {
            let helm = keep::take(&cli.db, "watch")?
                .map_err(|holder| format!("{} keeps this ship already", holder.en()))?;
            let kept = keep::start(&ship(models.catalog.clone()), helm)?;
            // Nobody is at the helm of a ship kept headless.
            kept.handle.user_left();
            let mut setup = setup(&cli.db, models, observer(&sink, Show::Swarm));
            setup.harbor = Some(Arc::new(keep::Port::new(kept.handle.clone())));
            let options = DispatchOptions {
                max,
                autonomy: theseus_crew::fixed(autonomy),
                errand: Errand::new(Sender::Word),
                world: cli.world.clone(),
            };
            say!(
                "theseus watch keeps {}: dreams when Theseus sleeps, dispatches at {autonomy} every {every}s",
                cli.db.display()
            );
            watch(
                &runtime,
                &kept,
                &setup,
                &options,
                Duration::from_secs(every.max(1)),
            )
        }
        Command::Log {
            action: Some(LogAction::Seal { date }),
            ..
        } => {
            say!(
                "{}",
                logbook::seal(&Ledger::open(&cli.db)?, &cli.world, &date)?.en()
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Fonts { action } => {
            fonts::run(action.as_ref())?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Petitions
        | Command::Proposals
        | Command::Why { .. }
        | Command::Budget { .. }
        | Command::Log { action: None, .. } => unreachable!("they only read"),
        Command::Connect(command) => {
            connect::cli::run(command)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Tui(args) => {
            // it draws the screen, and must not stand still
            theseus_host::ledger::be_brief();
            let connector = connect::Connector::new(args.models.catalog.as_deref());
            let ship = ship(args.models.catalog.clone());
            let limits = budget::Limits::read(&config).map_err(config::mend)?;
            let autonomy =
                autonomy::Standing::open(args.autonomy, &config).map_err(config::mend)?;
            let speech = speech::Speech::open(config::users_own()).map_err(config::mend)?;
            autonomy.record(&cli.db)?;
            let panel = panel::Panel::open(&config).map_err(config::mend)?;
            let mut setup = setup(&cli.db, args.models, observer(&sink, Show::Nothing));
            // Before there is a World there is nothing to keep; the bridge takes the keeper's
            // place once there is.
            let ready = cli.db.exists() && !theseus_genesis::Ship::is_blank(&cli.world);
            let keeping = match ready {
                true => Some(helm::Keeping::take(&ship, &mut setup)?),
                false => None,
            };
            let helm = helm::Helm::new(
                setup,
                &cli.world,
                sink.clone(),
                helm::Orders {
                    role: args.role,
                    serves: args.serves,
                    model: args.model,
                    max: args.max,
                    autonomy,
                    panel,
                },
                connector,
            )
            .limits(Ok(limits))
            .with_speech(speech)
            .with_fonts(fonts::Machine::this())
            .keep(ship, keeping)
            .shielded()
            .take_up();
            let aboard = helm.aboard();
            let mut opts = TuiOptions::aside(&cli.db, &cli.world, Box::new(helm));
            opts.palette = args.palette.unwrap_or(opts.palette);
            opts.renderer = args.renderer.unwrap_or(opts.renderer);
            opts.project = cli.project;
            opts.locale = Lang::of_locale(|name| std::env::var(name).ok());
            opts.motion = !args.no_motion;
            opts.splash = !args.no_splash;
            theseus_tui::run(opts)?;
            let at_sea = aboard.load(std::sync::atomic::Ordering::SeqCst);
            if at_sea > 0 {
                complain!(
                    "Work was cut off: Theseus closed before it was done.\nIt goes on when you open Theseus here again."
                );
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn task_id(task: &str) -> Result<TaskId, String> {
    let n = task.strip_prefix("task/").unwrap_or(task).parse();
    n.map(TaskId).map_err(|_| format!("not a Task: {task:?}"))
}

/// `setup`, which records nothing for a model that cannot be called and names the command that
/// connects it.
fn connected(setup: Setup) -> Setup {
    let connector = Arc::new(connect::Connector::new(setup.catalog.as_deref()));
    Setup {
        reach: Some(connector.reach(false)),
        ..setup
    }
}

/// Answers everything that waits in `conversation`, in order.
fn answer_waiting(
    runtime: &tokio::runtime::Runtime,
    setup: &Setup,
    world: &Path,
    conversation: TaskId,
    model: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let talker = Talker::take(setup)?;
    while runtime
        .block_on(talker.next(setup, world, conversation, model))?
        .is_some()
    {}
    Ok(())
}

/// `theseus watch`: a dispatch round every `every`, saying what it did when it did something,
/// and what the keeper has to say as it says it. Runs until the process is stopped; whatever
/// it stops in the middle of, `theseus resume` and the next sleep take up.
fn watch(
    runtime: &tokio::runtime::Runtime,
    kept: &keep::Kept,
    setup: &theseus_crew::Setup,
    options: &DispatchOptions,
    every: Duration,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let say = |said: theseus_tui::Reply| match said {
        Ok(s) => say!("{} {}", stamp(), s.en()),
        Err(s) => complain!("{} {}", stamp(), s.en()),
    };
    // Starting it was the word to send what is ready. That ends when they stop everything.
    let stops = || Ledger::open(&setup.db)?.last_all_stop();
    let (began, mut told) = (stops()?, false);
    loop {
        kept.news().into_iter().for_each(say);
        if stops()? != began {
            if !told {
                say(Ok("everything was stopped, so nothing is dispatched any more; start `theseus watch` again to go on".into()));
                told = true;
            }
            pause(kept, every, say);
            continue;
        }
        match runtime.block_on(theseus_crew::dispatch(setup, options)) {
            Ok(tally)
                if tally.decided.is_empty()
                    && tally.sailed.is_empty()
                    && tally.ashore.is_empty()
                    && tally.stuck.is_empty() => {}
            Ok(tally) => {
                for line in print::tally_lines(&Ledger::open(&setup.db)?, &tally) {
                    say(Ok(line.into()));
                }
                for (task, failure) in &tally.failures {
                    say(Err(format!("{task}: {failure}").into()));
                }
            }
            Err(e) => say(Err(format!("dispatch: {e}").into())),
        }
        pause(kept, every, say);
    }
}

/// Waits for `every`, and says what the keeper has to tell meanwhile.
fn pause(kept: &keep::Kept, every: Duration, say: impl Fn(theseus_tui::Reply)) {
    let until = Instant::now() + every;
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(250).min(every));
        kept.news().into_iter().for_each(&say);
    }
}

fn stamp() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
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
fn engine(db: &Path, world: &Path, sink: &Shared) -> Result<Engine, Wrong> {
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
    println!("{}", plain_json(&line.to_string()));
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
