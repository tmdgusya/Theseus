//! The engine behind `theseus tui`. What the operator does on the bridge becomes the same ledger
//! and Canon writes the CLI makes: a message is `theseus say`, starting what Theseus offered is
//! `theseus start`, `/task` sets a goal sailing as `theseus run` does, an answer is `theseus
//! answer` followed by what `theseus resume` would do for that petition, `/dispatch` is `theseus
//! dispatch`, `/log seal` is `theseus log seal`, and a correction is `log.correct`, run for the
//! operator.
//!
//! Work that outlasts a key press runs on a thread of its own, with its own runtime and ledger
//! connections, as a crew does under the dispatcher. The TUI sees it through the ledger it polls,
//! and hears how it ended through [`Bridge::news`].
//!
//! The bridge keeps the ship when no other process does ([`Keeping`]): the keeper hears that the
//! sovereign is aboard whenever they say something here, and that they stepped away after
//! [`AWAY`] of silence; crews ask it before they sail; `/dream now|off|on` is `theseus dream`.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use theseus_ai::StreamEvent;
use theseus_crew::talk::{self, Talker};
use theseus_crew::{CancellationToken, CrewEvent, DispatchOptions, Observer, Order, Setup, Signal};
use theseus_dream::Order as DreamOrder;
use theseus_host::ledger::{Autonomy, EntryId, ExecutionId, Ledger, Origin, PetitionId, TaskId};
use theseus_host::{Completion, Engine, Grant, Launch, RunOutcome};
use theseus_loop::{Exit, LoopEvent};
use theseus_tui::{Bridge, Heard, Hidden, Job, Reply, Roster, Speaking};

use crate::connect::desk::Desk;
use crate::connect::{Connector, Trouble};
use crate::keep::{self, Kept, Ship};
use crate::{Shared, exit_code, lock, logbook, print};

/// Who signs what the engine runs at the operator's word outside any run: the scripts of `theseus
/// exec`, and the corrections asked for on the bridge. Never the Captain: the ledger alone signs
/// that name, on the line that records a petition's answer.
pub const OPERATOR: &str = "operator";

/// The slash commands of the bridge, as the TUI lists them.
const COMMANDS: &[(&str, &str)] = &[
    (
        "/task ",
        "Give a crew a task now, without talking it through",
    ),
    ("/start ", "Start a task Theseus offered, such as task/4"),
    ("/later ", "Not yet: leave an offered task for later"),
    ("/stop", "Stop the answer Theseus is giving"),
    ("/new", "Begin a new conversation"),
    ("/dispatch", "Send crews to the tasks that are ready"),
    (
        "/dream",
        "Show whether Theseus is dreaming, and what it may spend",
    ),
    ("/dream now", "Let Theseus review its work now"),
    ("/dream off", "Stop dreaming"),
    ("/dream on", "Dream again"),
    ("/log seal", "Close the newest day of the logbook"),
];

/// No word from the sovereign on the bridge for this long: they have stepped away, and the
/// keeper hears so. Its own `dreaming.idle` counts from there.
const AWAY: Duration = Duration::from_secs(5 * 60);

/// How the bridge stands to the ship's keeper.
pub enum Keeping {
    /// This process keeps the ship: the bridge reports who is aboard, and crews ask it to sail.
    Here(Kept),
    /// Another process does (`theseus watch`); `/dream` goes to it as an order.
    Elsewhere(String),
}

/// Whether the sovereign is at the helm, as the keeper last heard it.
struct Presence {
    last: Instant,
    away: bool,
}

/// The answer being given on this bridge, if any.
#[derive(Default)]
struct Voice {
    /// A thread is answering what waits.
    answering: bool,
    /// Something more was said meanwhile.
    again: bool,
    said: Speaking,
    cancel: CancellationToken,
}

/// What `/task` becomes, and how `/dispatch` sends Tasks out.
#[derive(Clone)]
pub struct Orders {
    pub role: String,
    pub serves: Option<String>,
    pub model: Option<String>,
    pub max: usize,
    pub autonomy: Autonomy,
}

pub struct Helm {
    ctx: Context,
    flight: Arc<Mutex<Flight>>,
    aboard: Arc<AtomicUsize>,
    /// The ship's keeper and where it is kept; `None`: no keeper is asked.
    keeper: Option<(Ship, Keeping)>,
    presence: Presence,
    /// `/models`: how they stand, signing in, storing keys.
    desk: Desk,
}

/// What a voyage's thread takes with it. Each thread opens its own ledger and runtime.
#[derive(Clone)]
struct Context {
    setup: Setup,
    world: PathBuf,
    sink: Shared,
    orders: Orders,
    /// How background work ended, oldest first, until the Console hears it.
    news: Arc<Mutex<Vec<Reply>>>,
    voice: Arc<Mutex<Voice>>,
}

/// A line typed in the box. `/why`, `/help` and `/models` never come here: the TUI answers the
/// first two and walks the third itself.
#[derive(Debug, PartialEq, Eq)]
enum Said<'a> {
    Words(&'a str),
    /// `/task`: straight to a crew.
    Goal(&'a str),
    /// `/start` and `/later` (`false`).
    Decide(TaskId, bool),
    Stop,
    New,
    Dispatch,
    /// `None`: the newest day in the logbook.
    Seal(Option<&'a str>),
    /// `/dream now|off|on`; `None`: `/dream`, where the keeper stands.
    Dream(Option<DreamOrder>),
    Unknown(&'a str),
}

impl Said<'_> {
    fn parse(line: &str) -> Said<'_> {
        let Some(command) = line.strip_prefix('/') else {
            return Said::Words(line);
        };
        if let Some(goal) = command.strip_prefix("task ").map(str::trim)
            && !goal.is_empty()
        {
            return Said::Goal(goal);
        }
        match command.split_whitespace().collect::<Vec<_>>().as_slice() {
            [verb @ ("start" | "later"), task] => {
                match task.strip_prefix("task/").unwrap_or(task).parse() {
                    Ok(n) => Said::Decide(TaskId(n), *verb == "start"),
                    Err(_) => Said::Unknown(line),
                }
            }
            ["stop"] => Said::Stop,
            ["new"] => Said::New,
            ["dispatch"] => Said::Dispatch,
            ["log", "seal"] => Said::Seal(None),
            ["log", "seal", date] => Said::Seal(Some(date)),
            ["dream"] => Said::Dream(None),
            ["dream", order] => match order.parse() {
                Ok(order) => Said::Dream(Some(order)),
                Err(_) => Said::Unknown(line),
            },
            _ => Said::Unknown(line),
        }
    }
}

/// Work that outlasts a key press.
enum Voyage {
    /// A goal from the Console: a new Task, sailed as `theseus run` sails it.
    Start(Order),
    /// A Task offered in the conversation, which the sovereign has started.
    Offer(TaskId),
    /// A Task whose run waited on the Captain, sailed on from where its ledger record stands.
    Sail(TaskId),
    /// An execution outside any run whose petition was answered, run again over its journal.
    Rerun(ExecutionId),
    /// `theseus dispatch`.
    Dispatch,
}

/// The dispatcher of this process. One at a time: it owns the Tasks it dispatched, and two
/// dispatchers would sail one Task twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flight {
    Ashore,
    Out,
    /// Out, and asked for again meanwhile: it goes again as soon as its crews are back.
    Again,
}

/// One thread at work, counted while it lives.
struct Aboard(Arc<AtomicUsize>);

impl Aboard {
    fn new(count: &Arc<AtomicUsize>) -> Aboard {
        count.fetch_add(1, Ordering::SeqCst);
        Aboard(count.clone())
    }
}

impl Drop for Aboard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Helm {
    pub fn new(
        mut setup: Setup,
        world: &Path,
        sink: Shared,
        orders: Orders,
        connector: Connector,
    ) -> Helm {
        let connector = Arc::new(connector);
        setup.reach = Some(connector.reach(Trouble::on_the_bridge));
        Helm {
            desk: Desk::new(
                connector,
                setup.clone(),
                world.to_path_buf(),
                orders.model.clone(),
            ),
            ctx: Context {
                setup,
                world: world.to_path_buf(),
                sink,
                orders,
                news: Arc::default(),
                voice: Arc::default(),
            },
            flight: Arc::new(Mutex::new(Flight::Ashore)),
            aboard: Arc::default(),
            keeper: None,
            presence: Presence {
                last: Instant::now(),
                away: false,
            },
        }
    }

    /// The bridge of `ship`, kept as `keeping` says.
    pub fn keep(mut self, ship: Ship, keeping: Keeping) -> Helm {
        self.keeper = Some((ship, keeping));
        self
    }

    /// The sovereign said something on the bridge: they are at the helm.
    fn heard(&mut self) {
        self.presence.last = Instant::now();
        if let Some((_, Keeping::Here(kept))) = &self.keeper
            && self.presence.away
        {
            kept.handle.user_arrived();
            self.presence.away = false;
        }
    }

    /// `/dream now|off|on`: the keeper here obeys at once; one elsewhere is sent the order,
    /// and its answer comes back as news.
    fn dream(&mut self, order: DreamOrder) -> Reply {
        match &self.keeper {
            Some((_, Keeping::Here(kept))) => {
                let said = kept.handle.obey(order)?;
                // `/dream now` is the sovereign stepping away: the next word brings them back.
                if order == DreamOrder::Now {
                    self.presence.away = true;
                }
                Ok(said)
            }
            Some((ship, Keeping::Elsewhere(holder))) => {
                let (ship, ctx) = (ship.clone(), self.ctx.clone());
                thread::spawn(move || ctx.tell(keep::order(&ship, order)));
                Ok(format!("/dream {} goes to {holder}", order.as_str()))
            }
            None => Err("no keeper keeps this ship from here".into()),
        }
    }

    /// `/dream`: where the keeper stands, and what it goes without.
    fn dream_status(&self) -> Reply {
        let (ship, keeping) = self
            .keeper
            .as_ref()
            .ok_or("no keeper keeps this ship from here")?;
        let status = keep::status(ship)?;
        let mut lines: Vec<&str> = status.lines().map(str::trim).collect();
        if let Keeping::Here(kept) = keeping {
            lines.extend(kept.notes.iter().map(String::as_str));
        }
        Ok(lines.join("\n"))
    }

    /// How many threads are still at work. Quitting stops them where they stand, as a crash
    /// would; `theseus resume` takes them up.
    pub fn aboard(&self) -> Arc<AtomicUsize> {
        self.aboard.clone()
    }

    /// Sends a voyage out on a thread of its own; says what went.
    fn go(&self, voyage: Voyage) -> String {
        let said = match &voyage {
            Voyage::Start(order) => format!(
                "a new Task for the {}: {:?}; it shows on the Deck as it sails",
                order.role, order.goal
            ),
            Voyage::Offer(_) => String::new(),
            Voyage::Sail(task) => format!("{task} sails on"),
            Voyage::Rerun(id) => format!("{id} runs on"),
            Voyage::Dispatch => {
                let mut flight = lock(&self.flight);
                if *flight != Flight::Ashore {
                    *flight = Flight::Again;
                    return "a dispatch is under way; another follows when its crews are back"
                        .into();
                }
                *flight = Flight::Out;
                let o = &self.ctx.orders;
                format!(
                    "dispatching at {}, at most {} crews at sea; the Deck shows them",
                    o.autonomy, o.max
                )
            }
        };
        let ctx = self.ctx.clone();
        let flight = self.flight.clone();
        let aboard = Aboard::new(&self.aboard);
        thread::spawn(move || {
            let _aboard = aboard;
            if !matches!(voyage, Voyage::Dispatch) {
                ctx.tell(voyage.sail(&ctx));
                return;
            }
            loop {
                ctx.tell(Voyage::Dispatch.sail(&ctx));
                let mut flight = lock(&flight);
                if *flight != Flight::Again {
                    *flight = Flight::Ashore;
                    return;
                }
                *flight = Flight::Out;
            }
        });
        said
    }

    /// Records what the sovereign said and sees that it is answered. Nothing is recorded when no
    /// model could answer it.
    fn say(&self, words: &str, about: Option<PetitionId>) -> Reply {
        let (setup, world) = (&self.ctx.setup, &self.ctx.world);
        talk::ready(setup, world, self.ctx.orders.model.as_deref())
            .map_err(|e| format!("I cannot answer yet: {e}"))?;
        let conversation = talk::conversation(setup, world).map_err(text)?;
        self.ctx
            .ledger()?
            .say(conversation, words, about)
            .map_err(text)?;
        self.answer_waiting();
        Ok(String::new())
    }

    /// Answers every message that waits, on a thread of its own; one at a time.
    fn answer_waiting(&self) {
        {
            let mut voice = lock(&self.ctx.voice);
            if voice.answering {
                voice.again = true;
                return;
            }
            voice.answering = true;
        }
        let ctx = self.ctx.clone();
        let aboard = Aboard::new(&self.aboard);
        thread::spawn(move || {
            let _aboard = aboard;
            loop {
                if let Err(e) = ctx.converse() {
                    ctx.tell(Err(e));
                }
                let mut voice = lock(&ctx.voice);
                if !std::mem::take(&mut voice.again) {
                    voice.answering = false;
                    return;
                }
            }
        });
    }

    /// Takes up what an earlier process left: messages without an answer, and work the sovereign
    /// started that no crew took up.
    pub fn take_up(self) -> Helm {
        let ready = || -> Result<(bool, Vec<TaskId>), String> {
            let ledger = self.ctx.ledger()?;
            let ashore = talk::left_ashore(&self.ctx.setup).map_err(text)?;
            talk::ready(
                &self.ctx.setup,
                &self.ctx.world,
                self.ctx.orders.model.as_deref(),
            )
            .map_err(text)?;
            let waits = !talk::unfinished(&ledger).map_err(text)?.is_empty();
            Ok((waits, ashore))
        };
        // Without a model nothing can be taken up; the first message says so.
        if let Ok((waits, ashore)) = ready() {
            if waits {
                self.answer_waiting();
            }
            for task in ashore {
                self.go(Voyage::Offer(task));
            }
        }
        self
    }

    fn order(&self, goal: &str) -> Order {
        let o = &self.ctx.orders;
        Order {
            goal: goal.to_owned(),
            serves: o.serves.clone(),
            role: o.role.clone(),
            model: o.model.clone(),
        }
    }

    /// `log.correct`, run for the operator: their words, citing the entry they correct (a cite
    /// of an entry stands for what it cites), signed [`OPERATOR`]. Logbook.tla appends a
    /// correction only as a crew-signed entry, and `CaptainNotForged` keeps the Captain's name
    /// to lines whose every citation is the Captain's decision. A correction cites the records an
    /// entry got wrong, so it is not the Captain's line even when the owner asks for it.
    fn correct(&self, entry: EntryId, note: &str) -> Result<EntryId, String> {
        let code = format!(
            "// The operator asked on the bridge to correct {entry}.\nreturn await log.correct({}, {{ text: {}, cites: [{}] }});\n",
            entry.0,
            Value::from(note),
            Value::from(entry.to_string())
        );
        let mut engine = self.ctx.engine()?;
        engine.grant = Grant::only(["log.correct"]);
        let id = engine
            .start(Launch {
                code,
                origin: Origin::Waking,
                role: OPERATOR.into(),
                model: None,
                run_id: None,
            })
            .map_err(text)?;
        match engine.run(id).map_err(text)? {
            RunOutcome::Done {
                completion: Completion::Return(v),
                ..
            } => v
                .as_i64()
                .map(EntryId)
                .ok_or_else(|| format!("{id} returned {v}, not an entry")),
            RunOutcome::Failed { error, .. } => Err(format!("{}: {}", error.name, error.message)),
            other => Err(format!("{id} ended without an entry: {other:?}")),
        }
    }

    fn seal(&self, date: Option<&str>) -> Reply {
        let ledger = self.ctx.ledger()?;
        let date = match date {
            Some(d) => d.to_owned(),
            None => ledger
                .logbook(None)
                .map_err(text)?
                .last()
                .and_then(|e| e.at.get(..10))
                .ok_or("the logbook is empty; nothing to seal")?
                .to_owned(),
        };
        logbook::seal(&ledger, &self.ctx.world, &date).map_err(text)
    }
}

impl Context {
    fn ledger(&self) -> Result<Ledger, String> {
        Ledger::open(&self.setup.db).map_err(text)
    }

    fn engine(&self) -> Result<Engine, String> {
        crate::engine(&self.setup.db, &self.world, &self.sink).map_err(text)
    }

    /// Gives every answer that waits, telling [`Voice`] how each one goes.
    fn converse(&self) -> Result<(), String> {
        let model = self.orders.model.as_deref();
        let talker = Talker::take(&self.setup).map_err(text)?;
        for conversation in talk::unfinished(&self.ledger()?).map_err(text)? {
            loop {
                let cancel = CancellationToken::new();
                {
                    let mut voice = lock(&self.voice);
                    voice.said = Speaking::default();
                    voice.cancel = cancel.clone();
                }
                let mut setup = self.setup.clone();
                setup.cancel = cancel;
                setup.observer = self.listener();
                let next = block_on(talker.next(&setup, &self.world, conversation, model))?;
                lock(&self.voice).said = Speaking::default();
                if next
                    .map_err(|e| format!("{e}; /new begins another conversation"))?
                    .is_none()
                {
                    break;
                }
            }
        }
        Ok(())
    }

    /// The setup's observer, which also hears what Theseus is saying.
    fn listener(&self) -> Observer {
        let (then, voice) = (self.setup.observer.clone(), self.voice.clone());
        Arc::new(move |signal: Signal<'_>| {
            match &signal {
                // a retry says it anew
                Signal::Crew(CrewEvent::RunStart { .. }) => {
                    lock(&voice).said = Speaking::default();
                }
                Signal::Loop { event, .. } => match event {
                    LoopEvent::MessageStart { .. } => {
                        let said = &mut lock(&voice).said;
                        if !said.text.is_empty() {
                            said.text.push_str("\n\n");
                        }
                    }
                    LoopEvent::MessageUpdate {
                        update: StreamEvent::TextDelta { delta, .. },
                        ..
                    } => lock(&voice).said.text.push_str(delta),
                    LoopEvent::ToolExecutionStart { .. } => lock(&voice).said.looking = true,
                    LoopEvent::ToolExecutionEnd { .. } => lock(&voice).said.looking = false,
                    _ => {}
                },
                _ => {}
            }
            then(signal);
        })
    }

    fn tell(&self, said: Reply) {
        lock(&self.news).push(said);
    }
}

/// Runs a crew future to its end on this thread. A crew holds the engine's `Rc`s, so each thread
/// runs a single-threaded runtime of its own, as the dispatcher's crews do.
fn block_on<F: Future>(f: F) -> Result<F::Output, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(text)?;
    Ok(runtime.block_on(f))
}

impl Voyage {
    /// Works the voyage to its end; says how it ended.
    fn sail(self, ctx: &Context) -> Reply {
        match self {
            Voyage::Start(order) => {
                let goal = order.goal.clone();
                let (task, exit) = block_on(theseus_crew::start(&ctx.setup, &ctx.world, order))?
                    .map_err(|e| format!("{goal:?} did not set sail: {e}"))?;
                ended(&ctx.ledger()?, task, &exit)
            }
            Voyage::Offer(task) => {
                let model = ctx.orders.model.as_deref();
                let exit = block_on(talk::sail_offer(&ctx.setup, &ctx.world, task, model))?
                    .map_err(|e| format!("{task} did not set sail: {e}"))?;
                ended(&ctx.ledger()?, task, &exit)
            }
            Voyage::Sail(task) => {
                let exit = block_on(theseus_crew::sail(&ctx.setup, task))?
                    .map_err(|e| format!("{task}: {e}"))?;
                let ledger = ctx.ledger()?;
                theseus_crew::settle(&ctx.setup, &ledger, task)
                    .map_err(|e| format!("{task}: {e}"))?;
                ended(&ledger, task, &exit)
            }
            Voyage::Rerun(id) => match ctx.engine()?.run(id).map_err(|e| format!("{id}: {e}"))? {
                RunOutcome::Done { .. } => Ok(format!("{id} ran to its end")),
                RunOutcome::Parked { petition, question } => {
                    Ok(format!("{id} asks again: {petition} {question:?}"))
                }
                RunOutcome::Failed { error, .. } => {
                    Err(format!("{id} failed: {}: {}", error.name, error.message))
                }
                RunOutcome::Diverged { seq, .. } => {
                    Err(format!("{id} diverged from its journal at call #{seq}"))
                }
            },
            Voyage::Dispatch => {
                let options = DispatchOptions {
                    max: ctx.orders.max,
                    autonomy: ctx.orders.autonomy,
                    world: ctx.world.clone(),
                };
                let tally =
                    block_on(theseus_crew::dispatch(&ctx.setup, &options))?.map_err(text)?;
                let mut said = print::tally_lines(&ctx.ledger()?, &tally).join("; ");
                if tally.failures.is_empty() {
                    return Ok(said);
                }
                for (task, failure) in &tally.failures {
                    said.push_str(&format!("; {task}: {failure}"));
                }
                Err(said)
            }
        }
    }
}

/// How a Task's last run ended, in a line: an error when `theseus run` would exit failing. The
/// conversation it was offered in shows the end of it already.
fn ended(ledger: &Ledger, task: TaskId, exit: &Exit) -> Reply {
    let (title, parent) = ledger
        .task(task)
        .map(|t| (t.title, t.parent))
        .unwrap_or_default();
    if matches!(exit, Exit::Ended(_))
        && parent.is_some()
        && parent == ledger.conversation().map_err(text)?
    {
        return Ok(String::new());
    }
    let how = match exit {
        Exit::Suspended { call } => match print::waiting(ledger, task, call) {
            Some(p) => format!("waits for the Captain: {} asks {:?}", p.id, p.question),
            None => print::ending(exit),
        },
        Exit::Ended(_) => print::ending(exit),
    };
    let said = format!("{task} {title:?}: {how}");
    if exit_code(exit) == ExitCode::SUCCESS {
        Ok(said)
    } else {
        Err(said)
    }
}

/// What `theseus resume` would do for `asked`, whose petition was just answered: sail on the
/// Task of its run, or run it again if it belongs to no run. A Task the dispatcher sent out, and
/// a gate it asked through, go back to the dispatcher: it owns them, and one owner sails a Task.
fn resumption(ledger: &Ledger, asked: ExecutionId) -> Result<Voyage, String> {
    if let Some(run) = ledger.run_of(asked).map_err(text)? {
        let task = ledger.run(run).map_err(text)?.task;
        let dispatched = !ledger.dispatches(task).map_err(text)?.is_empty();
        return Ok(if dispatched {
            Voyage::Dispatch
        } else {
            Voyage::Sail(task)
        });
    }
    if ledger.dispatch_by_gate(asked).map_err(text)?.is_some() {
        return Ok(Voyage::Dispatch);
    }
    Ok(Voyage::Rerun(asked))
}

impl Bridge for Helm {
    fn submit(&mut self, line: &str) -> Reply {
        let said = Said::parse(line);
        if said != Said::Dream(Some(DreamOrder::Now)) {
            self.heard();
        }
        match said {
            Said::Words(words) => self.say(words, None),
            Said::Decide(task, start) => self.decide(task, start),
            Said::Stop if self.hush() => Ok(String::new()),
            Said::Stop => Err("Theseus is not answering anything now".into()),
            Said::New => talk::open(&self.ctx.setup, &self.ctx.world)
                .map(|_| String::new())
                .map_err(text),
            Said::Goal(goal) => {
                let order = self.order(goal);
                theseus_crew::can_start(&self.ctx.setup, &self.ctx.world, &order).map_err(text)?;
                Ok(self.go(Voyage::Start(order)))
            }
            Said::Dispatch => Ok(self.go(Voyage::Dispatch)),
            Said::Seal(date) => self.seal(date),
            Said::Dream(Some(order)) => self.dream(order),
            Said::Dream(None) => self.dream_status(),
            Said::Unknown(line) => Err(format!("{line}: not a command; /help lists them")),
        }
    }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        COMMANDS
    }

    fn discuss(&mut self, petition: PetitionId, words: &str) -> Reply {
        self.heard();
        self.say(words, Some(petition))
    }

    fn decide(&mut self, offer: TaskId, start: bool) -> Reply {
        self.heard();
        let ctx = &self.ctx;
        if start {
            let model = ctx.orders.model.as_deref();
            talk::start_offer(&ctx.setup, &ctx.world, offer, model).map_err(text)?;
            self.go(Voyage::Offer(offer));
        } else {
            ctx.ledger()?.decide_offer(offer, false).map_err(text)?;
        }
        Ok(String::new())
    }

    fn speaking(&self) -> Option<Speaking> {
        let voice = lock(&self.ctx.voice);
        voice.answering.then(|| voice.said.clone())
    }

    fn hush(&mut self) -> bool {
        let voice = lock(&self.ctx.voice);
        voice.cancel.cancel();
        voice.answering
    }

    fn answer_petition(&mut self, petition: PetitionId, answer: &str) -> Reply {
        self.heard();
        let mut engine = self.ctx.engine()?;
        let asked = engine.ledger.petition(petition).map_err(text)?.execution;
        let decision = crate::answer(&mut engine, petition, answer).map_err(text)?;
        let next = resumption(&engine.ledger, asked)?;
        drop(engine);
        let then = self.go(next);
        Ok(match decision {
            Some(entry) => {
                format!("{petition} answered; the Captain's decision is {entry}; {then}")
            }
            None => format!("{petition} answered; {then}"),
        })
    }

    fn request_correction(&mut self, entry: EntryId, note: &str) -> Reply {
        self.heard();
        let correction = self.correct(entry, note)?;
        Ok(format!("{correction} corrects {entry}, signed {OPERATOR}"))
    }

    fn news(&mut self) -> Vec<Reply> {
        let mut heard = std::mem::take(&mut *lock(&self.ctx.news));
        if let Some((_, Keeping::Here(kept))) = &self.keeper {
            heard.extend(kept.news());
            if !self.presence.away && self.presence.last.elapsed() >= AWAY {
                kept.handle.user_left();
                self.presence.away = true;
            }
        }
        heard
    }

    fn at_sea(&self) -> usize {
        self.aboard.load(Ordering::SeqCst)
    }

    fn roster(&mut self) -> Option<Arc<Roster>> {
        self.desk.roster()
    }

    fn heard(&mut self) -> Vec<(Job, Heard)> {
        self.desk.heard()
    }

    fn sign_in(&mut self, job: Job, provider: &str) {
        self.desk.sign_in(job, provider);
    }

    fn answer(&mut self, job: Job, answer: Hidden) {
        self.desk.answer(job, answer);
    }

    fn store_key(
        &mut self,
        job: Job,
        provider: &str,
        key: Hidden,
        settings: Vec<(String, String)>,
    ) {
        self.desk.store_key(job, provider, key, settings);
    }

    fn cancel(&mut self, job: Job) {
        self.desk.cancel(job);
    }

    fn set_alias(&mut self, alias: &str, model: &str) -> Reply {
        let mut said = self.desk.set_alias(alias, model)?;
        if alias == "deep" && matches!(self.keeper, Some((_, Keeping::Here(_)))) {
            // The keeper chose what it thinks with when it started.
            said.push_str("; dreams use it from the next start");
        }
        Ok(said)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::process::Command;
    use std::time::{Duration, Instant};

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::KeyCode;
    use serde_json::json;
    use theseus_ai::Keyring;
    use theseus_host::ledger::{CAPTAIN, DispatchDecision, Ref, Status, TaskStatus};

    use theseus_tui::{Tui, TuiOptions};

    use super::*;
    use crate::{Models, Show, Sink, observer, setup};

    fn write(root: &Path, rel: &str, text: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
    }

    /// A World in git whose Voyage serves an Epoch that serves the Vision, with `crew/` docs.
    fn world(crew: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let w = dir.path().join("world");
        write(
            &w,
            "world.md",
            "---\ntype: World\ntitle: Notes\nstatus: stable\ntheseus:\n  vision: Keep the notes tidy.\n---\n\n# Notes\n",
        );
        write(
            &w,
            "goals/epoch.md",
            "---\ntype: Goal\ntitle: Trustworthy notes\nstatus: stable\ntheseus:\n  horizon: epoch\n  relations:\n    - {rel: serves, to: ../world.md}\n---\n\nNotes anyone can trust.\n",
        );
        for (name, doc) in crew {
            write(&w, &format!("crew/{name}.md"), doc);
        }
        git(dir.path(), &["init", "--quiet", "--initial-branch=main"]);
        git(dir.path(), &["config", "user.name", "Test"]);
        git(
            dir.path(),
            &["config", "user.email", "test@example.invalid"],
        );
        git(dir.path(), &["config", "commit.gpgsign", "false"]);
        git(dir.path(), &["add", "world"]);
        git(dir.path(), &["commit", "--quiet", "-m", "seed"]);
        dir
    }

    fn turns(dir: &Path, name: &str, turns: Value) -> String {
        let path = dir.join("mocks").join(name);
        write(dir, &format!("mocks/{name}"), &turns.to_string());
        format!("mock:{}", path.display())
    }

    fn helm(dir: &Path, model: Option<String>, autonomy: Autonomy) -> Helm {
        let sink: Shared = Arc::new(Mutex::new(Sink {
            file: None,
            stdout: false,
            crash: None,
            counts: BTreeMap::new(),
        }));
        // Nothing here reads this machine's own models or credentials.
        let catalog = dir.join("models.toml");
        write(dir, "models.toml", "");
        let models = Models {
            catalog: Some(catalog.clone()),
            max_turns: None,
        };
        let setup = setup(
            &dir.join("ledger.db"),
            models,
            observer(&sink, Show::Nothing),
        );
        let orders = Orders {
            role: "crew".into(),
            serves: None,
            model,
            max: 2,
            autonomy,
        };
        let home = dir.display().to_string();
        let keyring = Keyring::with_env(move |name| (name == "HOME").then(|| home.clone()));
        let connector = Connector::with(Some(catalog), keyring);
        Helm::new(setup, &dir.join("world"), sink, orders, connector)
    }

    /// The next thing the engine has to say about work it took up.
    fn news(helm: &mut Helm) -> Reply {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let mut heard = helm.news();
            if !heard.is_empty() {
                assert_eq!(heard.len(), 1, "{heard:?}");
                return heard.remove(0);
            }
            assert!(Instant::now() < deadline, "no news in 60s");
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn ledger(dir: &Path) -> Ledger {
        Ledger::open(&dir.join("ledger.db")).unwrap()
    }

    #[test]
    fn a_goal_sails_waits_for_the_captain_and_comes_home_once_answered() {
        let dir = world(&[]);
        let d = dir.path();
        let model = turns(
            d,
            "crew.json",
            json!([{ "run": ["await log.write({ kind: 'event', text: 'Looked at the notes.', cites: ['exec/1'] });\nconst a = await petition.ask({ question: 'Sort them?' });\nreport({ status: 'done', summary: `the sovereign said ${a}` });"] }]),
        );
        let mut helm = helm(d, Some(model), Autonomy::L1);

        let said = helm.submit("/task Sort the notes").unwrap();
        assert!(said.contains("a new Task for the crew"), "{said}");
        let parked = news(&mut helm).unwrap();
        assert!(
            parked.contains(
                "task/1 \"Sort the notes\": waits for the Captain: petition/1 asks \"Sort them?\""
            ),
            "{parked}"
        );
        assert_eq!(ledger(d).open_petitions().unwrap().len(), 1);

        let said = helm.answer_petition(PetitionId(1), "yes").unwrap();
        assert_eq!(
            said,
            "petition/1 answered; the Captain's decision is log/2; task/1 sails on"
        );
        let home = news(&mut helm).unwrap();
        assert!(
            home.contains("reported done — the sovereign said yes"),
            "{home}"
        );
        let l = ledger(d);
        assert_eq!(l.task(TaskId(1)).unwrap().status, TaskStatus::Done);
        let decision = l.log_entry(EntryId(2)).unwrap().unwrap();
        assert_eq!(decision.signer, CAPTAIN);
        assert_eq!(decision.cites, [Ref::Petition(PetitionId(1))]);
        assert!(helm.answer_petition(PetitionId(1), "again").is_err());
    }

    /// A role doc that plays canned turns from `mocks/<file>`.
    fn plays(file: &str) -> String {
        format!(
            "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/{file}\n    fallback: []\n---\n"
        )
    }

    fn quiet(helm: &Helm) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while helm.speaking().is_some() || helm.at_sea() > 0 {
            assert!(Instant::now() < deadline, "still at it after 60s");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_message_is_answered_and_work_waits_for_the_sovereign() {
        let dir = world(&[
            ("theseus", &plays("voice.json")),
            ("scout", &plays("scout.json")),
        ]);
        let d = dir.path();
        turns(
            d,
            "voice.json",
            json!([
                { "text": "Hello. What shall we work on?" },
                { "text": "Let me look.", "run": ["return await thread.propose({ title: 'Survey the notes', role: 'scout' });"] },
                { "text": "I would send a scout to survey them." },
                { "text": "It is about the order. That is yours to decide." },
                { "text": "The survey found three." },
            ]),
        );
        turns(
            d,
            "scout.json",
            json!([{ "run": ["report({ status: 'done', summary: 'three notes, all pears' });"] }]),
        );
        let mut helm = helm(d, None, Autonomy::L2);
        assert_eq!(helm.submit("hello").unwrap(), "");
        quiet(&helm);
        let l = ledger(d);
        let talk = l.conversation().unwrap().unwrap();
        let said = |n: usize| {
            let all = l.talk(talk).unwrap();
            let message = all
                .iter()
                .filter(|m| m.text.is_some() && m.offer.is_none())
                .nth(n);
            talk::answer(&l, message.unwrap()).unwrap()
        };
        assert_eq!(said(0), "Hello. What shall we work on?");
        assert_eq!(l.children(talk).unwrap(), [], "a greeting is not work");

        helm.submit("How many notes are there?").unwrap();
        quiet(&helm);
        assert_eq!(
            said(1),
            "Let me look.\n\nI would send a scout to survey them."
        );
        let offer = l.children(talk).unwrap().remove(0);
        assert_eq!(offer.status, TaskStatus::Proposed);
        // No dispatcher takes it, at any autonomy, and "not yet" leaves it open.
        helm.submit("/dispatch").unwrap();
        news(&mut helm).unwrap();
        quiet(&helm);
        helm.decide(offer.id, false).unwrap();
        assert_eq!(l.task(offer.id).unwrap().status, TaskStatus::Proposed);
        assert!(l.runs_of(offer.id).unwrap().is_empty());

        helm.submit(&format!("/start {}", offer.id)).unwrap();
        quiet(&helm);
        assert_eq!(l.task(offer.id).unwrap().status, TaskStatus::Done);
        assert!(helm.decide(offer.id, true).is_err(), "started once");
        // the conversation shows it, so the engine does not say it a second time
        assert!(helm.news().iter().all(|n| n == &Ok(String::new())));

        // Talking a petition over leaves it open.
        let mut engine =
            crate::engine(&d.join("ledger.db"), &d.join("world"), &helm.ctx.sink).unwrap();
        let lone = engine
            .start(Launch {
                code: "return await petition.ask({ question: 'Sort by size?' });".into(),
                origin: Origin::Waking,
                role: OPERATOR.into(),
                model: None,
                run_id: None,
            })
            .unwrap();
        engine.run(lone).unwrap();
        helm.discuss(PetitionId(1), "What is this about?").unwrap();
        quiet(&helm);
        assert_eq!(said(2), "It is about the order. That is yours to decide.");
        assert_eq!(l.open_petitions().unwrap().len(), 1);

        // What the model was shown: the words, the news between them, the petition.
        let shown = |n: usize| {
            let runs = l.runs_of(talk).unwrap();
            l.session(runs[n].id).unwrap()[0].body.to_string()
        };
        assert!(shown(0).contains("hello"), "{}", shown(0));
        let third = shown(2);
        for part in [
            "the sovereign said not yet to task/2",
            "the sovereign started task/2",
            "ended done, reported: three notes, all pears",
            "talking over petition/1",
            "What is this about?",
        ] {
            assert!(third.contains(part), "{part}: {third}");
        }
        helm.submit("So how many?").unwrap();
        quiet(&helm);
        assert!(!shown(3).contains("not yet to"), "news is told once");

        // Every request is metered against the conversation's Task.
        let spent = l.spend(theseus_host::ledger::SpendOf::Task(talk)).unwrap();
        assert_eq!(spent.requests, 5);

        // A new conversation starts empty; the old one stays.
        helm.submit("/new").unwrap();
        let fresh = l.conversation().unwrap().unwrap();
        assert_ne!(fresh, talk);
        assert!(l.talk(fresh).unwrap().is_empty());
    }

    #[test]
    fn without_a_model_nothing_is_recorded_and_the_reason_is_said() {
        let doc = "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:world.md\n    fallback: []\n---\n";
        let dir = world(&[("theseus", doc)]);
        let mut helm = helm(dir.path(), None, Autonomy::L1);
        let refused = helm.submit("hello").unwrap_err();
        assert!(
            refused.starts_with("I cannot answer yet: no model is connected."),
            "{refused}"
        );
        assert_eq!(ledger(dir.path()).conversation().unwrap(), None);
        assert!(helm.submit("/stop").is_err());
    }

    #[test]
    fn a_message_left_by_a_dead_process_is_answered_when_the_bridge_opens() {
        let dir = world(&[("theseus", &plays("voice.json"))]);
        let d = dir.path();
        turns(
            d,
            "voice.json",
            json!([{ "text": "one" }, { "text": "two" }]),
        );
        let first = helm(d, None, Autonomy::L1);
        let talk = talk::conversation(&first.ctx.setup, &first.ctx.world).unwrap();
        let l = ledger(d);
        l.say(talk, "first", None).unwrap();
        l.say(talk, "second", None).unwrap();
        drop(first);
        let helm = helm(d, None, Autonomy::L1).take_up();
        quiet(&helm);
        let answers: Vec<String> = l
            .talk(talk)
            .unwrap()
            .iter()
            .map(|m| talk::answer(&l, m).unwrap())
            .collect();
        assert_eq!(answers, ["one", "two"]);
    }

    #[test]
    fn a_correction_is_appended_for_the_operator_and_never_signed_captain() {
        let dir = world(&[]);
        let d = dir.path();
        let model = turns(
            d,
            "crew.json",
            json!([{ "run": ["await log.write({ kind: 'event', text: 'Read three notes.', cites: ['exec/1'] });\nconst a = await petition.ask({ question: 'Sort them?' });\nreport({ status: 'done', summary: a });"] }]),
        );
        let mut helm = helm(d, Some(model), Autonomy::L1);
        helm.submit("/task Sort the notes").unwrap();
        news(&mut helm).unwrap();
        helm.answer_petition(PetitionId(1), "yes").unwrap();
        news(&mut helm).unwrap();

        let said = helm
            .request_correction(EntryId(1), "Read four notes, not three.")
            .unwrap();
        assert_eq!(said, "log/3 corrects log/1, signed operator");
        let l = ledger(d);
        let original = l.log_entry(EntryId(1)).unwrap().unwrap();
        assert_eq!(original.text, "Read three notes.");
        let c = l.log_entry(EntryId(3)).unwrap().unwrap();
        assert_eq!(
            (c.text.as_str(), c.kind.as_str(), c.signer.as_str()),
            ("Read four notes, not three.", "event", OPERATOR)
        );
        assert_eq!(c.corrects, Some(EntryId(1)));
        assert_eq!(c.cites, [Ref::Log(EntryId(1))]);
        assert!(!c.dream);

        // Correcting the Captain's own line still does not sign for the Captain.
        helm.request_correction(EntryId(2), "The answer was yes, sort them.")
            .unwrap();
        let c = l.log_entry(EntryId(4)).unwrap().unwrap();
        assert_eq!(
            (c.signer.as_str(), c.corrects),
            (OPERATOR, Some(EntryId(2)))
        );

        let refused = helm.request_correction(EntryId(99), "nothing").unwrap_err();
        assert!(refused.contains("log/99"), "{refused}");
        assert_eq!(l.logbook(None).unwrap().len(), 4);
    }

    #[test]
    fn the_console_seals_the_logbook_and_refuses_what_it_does_not_know() {
        let dir = world(&[]);
        let d = dir.path();
        let model = turns(
            d,
            "crew.json",
            json!([{ "run": ["await log.write({ kind: 'event', text: 'Tidied.', cites: ['exec/1'] });\nreport({ status: 'done', summary: 'tidied' });"] }]),
        );
        let mut helm = helm(d, Some(model), Autonomy::L1);
        assert!(helm.submit("/log seal").is_err(), "nothing to seal yet");
        helm.submit("/task Tidy").unwrap();
        assert!(news(&mut helm).unwrap().contains("reported done"));

        let day = ledger(d).logbook(None).unwrap()[0].at[..10].to_owned();
        let sealed = helm.submit("/log seal").unwrap();
        assert!(sealed.starts_with("sealed 1 entries at "), "{sealed}");
        let page = std::fs::read_to_string(d.join(format!("world/logbook/{day}.md"))).unwrap();
        assert!(page.contains("Tidied."), "{page}");
        assert!(
            helm.submit(&format!("/log seal {day}")).is_err(),
            "sealed once"
        );

        // every command the TUI lists is one the bridge takes
        for (command, _) in helm.commands() {
            let line = match command.strip_suffix(' ') {
                Some(wants) => format!("{wants} 4"),
                None => (*command).to_owned(),
            };
            assert!(
                !matches!(Said::parse(&line), Said::Unknown(_) | Said::Words(_)),
                "{command}"
            );
        }
        assert!(helm.submit("/launch the boats").is_err());
    }

    #[test]
    fn the_bridge_keeps_the_ship_and_dream_orders_reach_its_keeper() {
        let dir = world(&[]);
        let d = dir.path();
        let ship = Ship {
            db: d.join("ledger.db"),
            world: d.join("world"),
            config: d.join("config.toml"),
            catalog: Some(d.join("models.toml")),
        };
        let held = keep::take(&ship.db, "tui").unwrap().unwrap();
        let kept = keep::start(&ship, held).unwrap();
        let mut helm = helm(d, None, Autonomy::L1).keep(ship.clone(), Keeping::Here(kept));
        // What the keeper goes without, `/dream` says, not the first screen: this World's
        // repository has no exam set.
        assert!(helm.news().is_empty());
        let status = helm.submit("/dream").unwrap();
        assert!(
            status.contains("\nthe night rehearses nothing: no exam set"),
            "{status}"
        );

        let refused = helm.submit("/dream now").unwrap_err();
        assert!(refused.contains("no experience to digest yet"), "{refused}");
        assert_eq!(helm.submit("/dream off").unwrap(), "dreaming is off");
        let status = helm.submit("/dream").unwrap();
        assert!(status.contains("keeper    theseus tui (pid"), "{status}");
        assert!(status.contains("dreaming  off · awake"), "{status}");
        assert_eq!(helm.submit("/dream on").unwrap(), "dreaming is on");
        assert!(helm.submit("/dream sideways").is_err());

        // A second bridge on the same ledger: the first keeps the ship, and orders go to it.
        let mut visitor = self::helm(d, None, Autonomy::L1)
            .keep(ship.clone(), Keeping::Elsewhere("theseus tui".into()));
        assert!(visitor.news().is_empty());
        assert_eq!(
            visitor.submit("/dream off").unwrap(),
            "/dream off goes to theseus tui"
        );
        let answered = news(&mut visitor).unwrap();
        assert!(
            answered.contains("keeps this ship and took the order: dreaming is off"),
            "{answered}"
        );
        assert!(keep::status(&ship).unwrap().contains("dreaming  off"));
    }

    #[test]
    fn answers_go_back_to_whoever_owns_the_work_the_dispatcher_or_a_lone_execution() {
        let crew = "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/worker.json\n    fallback: []\n    grant: all\n---\n";
        let dir = world(&[("crew", crew)]);
        let d = dir.path();
        turns(
            d,
            "worker.json",
            json!([{ "run": ["const a = await petition.ask({ question: 'Survey the east shelf too?' });\nreport({ status: 'done', summary: `surveyed; ${a}` });"] }]),
        );
        let parent = turns(
            d,
            "parent.json",
            json!([{ "run": ["await thread.propose({ title: 'Survey the notes', role: 'crew' });\nreport({ status: 'done', summary: 'proposed a survey' });"] }]),
        );
        let mut helm = helm(d, Some(parent), Autonomy::L0);
        helm.submit("/task Plan the survey").unwrap();
        assert!(news(&mut helm).unwrap().contains("reported done"));

        // L0 asks before it dispatches: the gate's petition, answered, goes back to the dispatcher.
        assert!(
            helm.submit("/dispatch")
                .unwrap()
                .starts_with("dispatching at L0")
        );
        let asked = news(&mut helm).unwrap();
        assert!(
            asked.contains("1 asked") && asked.contains("petition/1"),
            "{asked}"
        );
        let said = helm.answer_petition(PetitionId(1), "approve").unwrap();
        assert!(
            said.ends_with("dispatching at L0, at most 2 crews at sea; the Deck shows them"),
            "{said}"
        );
        let sailed = news(&mut helm).unwrap();
        assert!(
            sailed.contains("1 dispatched") && sailed.contains("petition/2"),
            "{sailed}"
        );

        // The crew's own petition: its Task is the dispatcher's, so the dispatcher sails it on.
        let said = helm.answer_petition(PetitionId(2), "yes").unwrap();
        assert!(said.contains("dispatching at L0"), "{said}");
        assert!(news(&mut helm).unwrap().contains("1 crews came back"));
        let l = ledger(d);
        assert_eq!(l.task(TaskId(2)).unwrap().status, TaskStatus::Done);
        let decision = l.dispatches(TaskId(2)).unwrap().pop().unwrap().decision;
        assert_eq!(decision, DispatchDecision::Dispatched);

        // An execution outside any run is run again over its journal.
        let mut engine =
            crate::engine(&d.join("ledger.db"), &d.join("world"), &helm.ctx.sink).unwrap();
        let lone = engine
            .start(Launch {
                code: "return await petition.ask({ question: 'Ring the bell?' });".into(),
                origin: Origin::Waking,
                role: OPERATOR.into(),
                model: None,
                run_id: None,
            })
            .unwrap();
        assert!(matches!(
            engine.run(lone).unwrap(),
            RunOutcome::Parked { .. }
        ));
        let said = helm.answer_petition(PetitionId(3), "ring").unwrap();
        assert!(said.ends_with(&format!("{lone} runs on")), "{said}");
        assert_eq!(news(&mut helm).unwrap(), format!("{lone} ran to its end"));
        let e = l.execution(lone).unwrap();
        assert_eq!(e.status, Status::Done);
        assert_eq!(e.outcome.unwrap()["completion"]["return"], "ring");
    }

    /// Runs the test `name` again in a process of its own whose environment holds only `home`,
    /// for what reads the process's own settings. `true` in that process.
    fn at_home(name: &str) -> bool {
        const MARK: &str = "THESEUS_TEST_AT_HOME";
        if std::env::var_os(MARK).is_some() {
            return true;
        }
        let home = tempfile::tempdir().unwrap();
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", home.path())
            .env(MARK, "1")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        false
    }

    /// A provider's server on this machine: in a conversation it answers in text, and a crew's
    /// request with a report. Returns its address and the requests it got.
    fn provider_server() -> (String, Arc<Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let hits: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = hits.clone();
        thread::spawn(move || {
            for socket in listener.incoming() {
                let mut socket = socket.unwrap();
                let (mut bytes, mut chunk) = (Vec::new(), [0; 4096]);
                let text = loop {
                    let n = socket.read(&mut chunk).unwrap();
                    bytes.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    let length = text.lines().find_map(|l| {
                        let (name, value) = l.split_once(": ")?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().unwrap())
                    });
                    let body = text.split_once("\r\n\r\n").map(|(_, body)| body.len());
                    if n == 0 || body.is_some_and(|got| got >= length.unwrap_or(0)) {
                        break text;
                    }
                };
                let talk = text.contains("talking with the sovereign");
                lock(&log).push(text);
                let code = json!({"code": "report({ status: 'done', summary: 'sorted' });"});
                let call = json!({"choices": [{"index": 0, "finish_reason": "tool_calls", "delta": {
                    "tool_calls": [{"index": 0, "id": "c1", "type": "function",
                        "function": {"name": "run", "arguments": code.to_string()}}]}}]});
                let words = json!({"choices": [{"index": 0, "finish_reason": "stop",
                    "delta": {"content": "By date, I would say."}}]});
                let reply = if talk { words } else { call };
                let body = format!("data: {reply}\n\ndata: [DONE]\n\n");
                let head =
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close";
                write!(
                    socket,
                    "{head}\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (address, hits)
    }

    /// The bridge as the operator sees it: keys in, screens out.
    struct Bridged {
        tui: Tui,
        term: Terminal<TestBackend>,
        seen: String,
    }

    impl Bridged {
        fn new(d: &Path, helm: Helm) -> Bridged {
            let mut opts = TuiOptions::new(d.join("ledger.db"), d.join("world"), Box::new(helm));
            opts.motion = false;
            opts.splash = false;
            opts.poll = Duration::from_millis(20);
            Bridged {
                tui: Tui::new(opts).unwrap(),
                term: Terminal::new(TestBackend::new(100, 30)).unwrap(),
                seen: String::new(),
            }
        }

        fn screen(&mut self) -> String {
            self.tui.refresh_if_due();
            self.term.draw(|f| self.tui.render(f)).unwrap();
            let screen = self.term.backend().to_string();
            self.seen.push_str(&screen);
            screen
        }

        /// Waits until the screen says `what`.
        fn until(&mut self, what: &str) -> String {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                let screen = self.screen();
                if screen.contains(what) {
                    return screen;
                }
                assert!(Instant::now() < deadline, "no {what:?} in 60s:\n{screen}");
                thread::sleep(Duration::from_millis(20));
            }
        }

        fn press(&mut self, code: KeyCode) {
            assert!(self.tui.key(code.into()));
        }

        /// Types a line and sends it.
        fn say(&mut self, line: &str) {
            line.chars().for_each(|c| self.press(KeyCode::Char(c)));
            self.screen();
            self.press(KeyCode::Enter);
        }
    }

    /// What the request named `name` in its headers.
    fn header<'a>(request: &'a str, name: &str) -> Option<&'a str> {
        let mut lines = request.lines().take_while(|l| !l.is_empty());
        lines
            .find_map(|l| l.split_once(": ").filter(|(n, _)| *n == name))
            .map(|(_, value)| value)
    }

    /// The bridge on a World with nothing given: the models and credentials are those of the
    /// process's own home.
    fn helm_at_home(d: &Path) -> Helm {
        let sink: Shared = Arc::new(Mutex::new(Sink {
            file: Some(std::fs::File::create(d.join("events.jsonl")).unwrap()),
            stdout: false,
            crash: None,
            counts: BTreeMap::new(),
        }));
        let nothing_given = Models {
            catalog: None,
            max_turns: None,
        };
        let setup = setup(
            &d.join("ledger.db"),
            nothing_given,
            observer(&sink, Show::Nothing),
        );
        let orders = Orders {
            role: "crew".into(),
            serves: None,
            model: None,
            max: 1,
            autonomy: Autonomy::L1,
        };
        Helm::new(setup, &d.join("world"), sink, orders, Connector::new(None))
    }

    fn config() -> PathBuf {
        PathBuf::from(std::env::var_os("HOME").unwrap()).join(".config/theseus")
    }

    #[test]
    fn a_first_model_is_connected_on_the_bridge_and_a_message_reaches_it() {
        const KEY: &str = "sk-harbor-secret-1234";
        if !at_home(
            "helm::tests::a_first_model_is_connected_on_the_bridge_and_a_message_reaches_it",
        ) {
            return;
        }
        let dir = world(&[]);
        let d = dir.path();
        let (address, hits) = provider_server();
        let models = format!(
            "# mine\n[providers.harbor]\nname = \"Harbor\"\napi = \"openai-completions\"\nbase_url = \"{address}/{{HARBOR_ACCOUNT}}\"\napi_key_env = \"HARBOR_KEY\"\n\n[providers.harbor.models.mini]\ncontext_window = 32000\nmax_output = 4096\ncompat = {{ session_headers = true }}\n"
        );
        write(&config(), "models.toml", &models);
        let mut bridge = Bridged::new(d, helm_at_home(d));

        // The opening screen says so, and a message is refused with the same words and kept.
        let why = "no model is connected. `deep` names no model yet; /models connects one";
        let screen = bridge.until(&format!("✗ {why}"));
        assert!(screen.contains("What shall we work on?"), "{screen}");
        assert!(
            screen.contains("✗ deep no model · ✗ fast no model"),
            "{screen}"
        );
        bridge.say("How do I sort the notes?");
        let screen = bridge.screen();
        assert!(
            screen.contains(
                "✗  I cannot answer yet: no model is connected. `deep` names no model yet;"
            ),
            "{screen}"
        );
        assert!(screen.contains("› How do I sort the notes?"), "{screen}");
        assert_eq!(ledger(d).conversation().unwrap(), None);

        bridge.say("/models");
        bridge.until("Which one gets a model?");
        bridge.press(KeyCode::Enter);
        bridge.until("Whose model?");
        bridge.say("harb");
        bridge.until("━ HARBOR_ACCOUNT ━");
        bridge.say("a1");
        bridge.until("━ API key ━");
        bridge.tui.paste(&format!("{KEY}\n"));
        bridge.until(&"•".repeat(KEY.len()));
        bridge.press(KeyCode::Enter);
        bridge.until("Which model is `deep`?");
        bridge.press(KeyCode::Enter);
        let screen = bridge.until("deep is harbor/mini; fast had none and is it too");
        assert!(screen.contains("deep mini · fast mini"), "{screen}");
        let written = std::fs::read_to_string(config().join("models.toml")).unwrap();
        assert_eq!(
            written,
            format!("{models}\n[aliases]\ndeep = \"harbor/mini\"\nfast = \"harbor/mini\"\n")
        );

        // The message is there again, goes out, and its answer shows under it.
        assert!(screen.contains("› How do I sort the notes?"), "{screen}");
        bridge.press(KeyCode::Enter);
        let screen = bridge.until("│  By date, I would say.");
        assert!(screen.contains("●  How do I sort the notes?"), "{screen}");
        bridge.say("Thanks");
        bridge.until("●  Thanks");
        let talk = ledger(d).conversation().unwrap().unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while ledger(d).waiting_message(talk).unwrap().is_some()
            || ledger(d).runs_of(talk).unwrap().len() < 2
        {
            assert!(Instant::now() < deadline, "no second answer in 60s");
            thread::sleep(Duration::from_millis(10));
        }
        bridge.say("/task Sort the notes");
        bridge.until("reported done — sorted");

        // Answers share the name of their conversation, which is what a prompt cache is found by;
        // other work goes by its run.
        let hits = lock(&hits).clone();
        let l = ledger(d);
        let work = l.tasks(TaskStatus::Done).unwrap().remove(0);
        let run = l.runs_of(work.id).unwrap().remove(0).id;
        let sessions: Vec<_> = hits.iter().map(|h| header(h, "session_id")).collect();
        let (talk, run) = (talk.to_string(), run.to_string());
        assert_eq!(sessions, [Some(&*talk), Some(&*talk), Some(&*run)]);
        assert!(hits[1].contains("By date, I would say."), "{}", hits[1]);
        for hit in &hits {
            assert!(hit.starts_with("POST /a1/chat/completions "), "{hit}");
            assert_eq!(
                header(hit, "authorization"),
                Some(&*format!("Bearer {KEY}"))
            );
        }

        // The key is in the credential store and nowhere else.
        let stored = std::fs::read_to_string(config().join("auth.json")).unwrap();
        assert!(stored.contains(KEY));
        assert!(!bridge.seen.contains(KEY));
        for entry in std::fs::read_dir(d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let bytes = std::fs::read(&path).unwrap();
                let found = bytes.windows(KEY.len()).any(|w| w == KEY.as_bytes());
                assert!(!found, "the key is in {}", path.display());
            }
        }
    }

    #[test]
    fn a_message_an_offer_and_a_task_are_refused_alike_and_leave_nothing_behind() {
        let dir = world(&[("theseus", &plays("voice.json"))]);
        let d = dir.path();
        turns(
            d,
            "voice.json",
            json!([
                { "text": "Yes.", "run": ["return await thread.propose({ title: 'Survey', role: 'scout' });"] },
                { "text": "A scout could." },
            ]),
        );
        let catalog = "[aliases]\ndeep = \"anthropic/claude-opus-5-5\"\nfast = \"anthropic/claude-haiku-4-5\"\n";
        let mut helm = helm(d, None, Autonomy::L1);
        write(d, "models.toml", catalog);
        helm.submit("Is there work?").unwrap();
        quiet(&helm);
        std::fs::remove_file(d.join("world/crew/theseus.md")).unwrap();

        let why =
            "`deep` is anthropic/claude-opus-5-5, and Anthropic has no key; /models connects one";
        let l = ledger(d);
        let talk = l.conversation().unwrap().unwrap();
        let offer = l.children(talk).unwrap().remove(0).id;
        let before = l.talk(talk).unwrap().len();
        assert_eq!(
            helm.submit("And now?").unwrap_err(),
            format!("I cannot answer yet: no model is connected. {why}")
        );
        // a scout asks for `fast` first
        let fast =
            "`fast` is anthropic/claude-haiku-4-5, and Anthropic has no key; /models connects one";
        assert_eq!(helm.submit(&format!("/start {offer}")).unwrap_err(), fast);
        assert_eq!(helm.decide(offer, true).unwrap_err(), fast);
        assert_eq!(helm.submit("/task Sort the notes").unwrap_err(), why);
        assert_eq!(helm.at_sea(), 0);
        assert_eq!(l.talk(talk).unwrap().len(), before);
        assert_eq!(l.task(offer).unwrap().status, TaskStatus::Proposed);
        assert_eq!(l.children(talk).unwrap().len(), 1);
        assert!(l.tasks(TaskStatus::Failed).unwrap().is_empty());
        assert!(l.task(TaskId(offer.0 + 1)).is_err(), "no Task was made");
        // The bridge refuses to name a model whose provider is not ready, whatever the TUI thinks.
        let refused = helm.set_alias("fast", "anthropic/claude-opus-5-5");
        assert_eq!(refused.unwrap_err(), "Anthropic has no key");
    }

    #[test]
    fn a_fallback_that_is_connected_does_what_the_first_model_cannot() {
        if !at_home("helm::tests::a_fallback_that_is_connected_does_what_the_first_model_cannot") {
            return;
        }
        let doc =
            "---\ntype: Crew Role\ntheseus:\n  role:\n    model: deep\n    fallback: [fast]\n---\n";
        let dir = world(&[("crew", doc)]);
        let d = dir.path();
        let (address, hits) = provider_server();
        let models = format!(
            "[providers.dock]\napi = \"openai-completions\"\nbase_url = \"{address}\"\n[providers.dock.models.mini]\ncontext_window = 32000\nmax_output = 4096\n[aliases]\ndeep = \"anthropic/claude-opus-5-5\"\nfast = \"dock/mini\"\n"
        );
        write(&config(), "models.toml", &models);
        let mut helm = helm_at_home(d);
        helm.submit("hello").unwrap();
        quiet(&helm);
        helm.submit("/task Sort the notes").unwrap();
        assert!(news(&mut helm).unwrap().contains("reported done"));
        assert_eq!(lock(&hits).len(), 2);
        let l = ledger(d);
        let work = l.tasks(TaskStatus::Done).unwrap().remove(0);
        for task in [l.conversation().unwrap().unwrap(), work.id] {
            let runs = l.runs_of(task).unwrap();
            assert_eq!((runs.len(), runs[0].model.as_str()), (1, "fast"), "{task}");
        }
    }
}
