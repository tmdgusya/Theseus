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

mod improve;
mod yolo;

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
use theseus_genesis::{Event, Genesis, Stage, Store};
use theseus_host::ledger::{
    EntryId, ExecutionId, Ledger, Mode, ModeChangeId, Origin, PetitionId, TaskId,
};
use theseus_host::{Completion, Engine, Grant, Launch, RunOutcome};
use theseus_improve::HullMode;
use theseus_loop::{Exit, LoopEvent};
use theseus_tui::{Bridge, Reply, Speaking};

use crate::autonomy::{Standing, YOLO};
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
    ("/autonomy", "Show how much Theseus may do by itself"),
    ("/autonomy ask", "Ask me before each piece of work"),
    ("/autonomy pilot", "Ask me only about work outside a goal"),
    ("/autonomy auto", "Send out all ready work without asking"),
    ("/autonomy yolo", "Also start whatever Theseus offers"),
    (
        "/dream",
        "Show whether Theseus is dreaming, and what it may spend",
    ),
    ("/dream now", "Let Theseus review its work now"),
    ("/dream off", "Stop dreaming"),
    ("/dream on", "Dream again"),
    (
        "/genesis",
        "Go on with the first goal, if its start was interrupted",
    ),
    ("/log seal", "Close the newest day of the logbook"),
    ("/improve", "Show how Theseus may change its own program"),
    (
        "/improve hull auto",
        "Apply tested program changes by themselves",
    ),
    (
        "/improve hull sovereign",
        "Approve every program change myself",
    ),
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
    pub autonomy: Standing,
}

pub struct Helm {
    ctx: Context,
    /// The ship's keeper and where it is kept; `None`: no keeper is asked.
    keeper: Option<(Ship, Keeping)>,
    presence: Presence,
    /// What was said on the way to the first goal; opened when first asked for.
    genesis: Option<Store>,
    /// The ship nobody keeps yet, for there is no World to keep.
    unkept: Option<Ship>,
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
    flight: Arc<Mutex<Flight>>,
    aboard: Arc<AtomicUsize>,
}

/// A line typed in the box. `/why` and `/help` never come here: the TUI answers them.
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
    /// `/genesis`: carry out the agreement on the first goal.
    FirstGoal,
    /// `None`: the newest day in the logbook.
    Seal(Option<&'a str>),
    /// `/dream now|off|on`; `None`: `/dream`, where the keeper stands.
    Dream(Option<DreamOrder>),
    /// `/autonomy <mode>`; `None`: `/autonomy`, the mode in force and what each one does.
    Autonomy(Option<Mode>),
    /// `/improve hull <mode>`; `None`: `/improve`, how Theseus may change itself.
    Improve(Option<HullMode>),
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
            ["genesis"] => Said::FirstGoal,
            ["log", "seal"] => Said::Seal(None),
            ["log", "seal", date] => Said::Seal(Some(date)),
            ["dream"] => Said::Dream(None),
            ["dream", order] => match order.parse() {
                Ok(order) => Said::Dream(Some(order)),
                Err(_) => Said::Unknown(line),
            },
            ["autonomy"] => Said::Autonomy(None),
            ["autonomy", mode] => match Mode::named(mode) {
                Ok(mode) => Said::Autonomy(Some(mode)),
                Err(_) => Said::Unknown(line),
            },
            ["improve"] | ["improve", "hull"] => Said::Improve(None),
            ["improve", "hull", mode] => match mode.parse() {
                Ok(mode) => Said::Improve(Some(mode)),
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
    /// `theseus dispatch`. Under the standing order named, if the sovereign did not ask for it.
    Dispatch(Option<ModeChangeId>),
    /// The agreement on the first goal: the World written, its first Task created and sailed.
    FirstGoal,
}

/// The dispatcher of this process. One at a time: it owns the Tasks it dispatched, and two
/// dispatchers would sail one Task twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flight {
    Ashore,
    Out,
    /// Out, and asked for again meanwhile: it goes again as soon as its crews are back, under
    /// that standing order unless the sovereign asked.
    Again(Option<ModeChangeId>),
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
    pub fn new(setup: Setup, world: &Path, sink: Shared, orders: Orders) -> Helm {
        let notice = orders.autonomy.notice().map(Ok);
        Helm {
            ctx: Context {
                setup,
                world: world.to_path_buf(),
                sink,
                orders,
                news: Arc::new(Mutex::new(notice.into_iter().collect())),
                voice: Arc::default(),
                flight: Arc::new(Mutex::new(Flight::Ashore)),
                aboard: Arc::default(),
            },
            keeper: None,
            presence: Presence {
                last: Instant::now(),
                away: false,
            },
            genesis: None,
            unkept: None,
        }
    }

    /// The ledger, laid beside the World with the first thing the sovereign starts. The mode it
    /// is started under is in it first.
    fn moor(&self) -> Result<(), String> {
        let db = &self.ctx.setup.db;
        if !db.exists() {
            match &self.unkept {
                Some(ship) => crate::ship::moor(db, &ship.config)?,
                None => self.ctx.ledger().map(drop)?,
            }
        }
        self.ctx.orders.autonomy.record(db)
    }

    /// Why nothing can start here although the project has a World: the branch checked out does
    /// not have it.
    fn elsewhere(&mut self) -> Option<String> {
        // the user's own World starts from a page, which git has too
        if !self.is_blank() || self.ctx.world.join("world.md").exists() {
            return None;
        }
        let g = self.genesis();
        if g.as_ref().is_some_and(|g| !g.is_over()) {
            return None;
        }
        let branches = theseus_genesis::Ship::elsewhere(&self.ctx.world);
        match branches.first() {
            Some(head) if head == "HEAD" => Some(format!(
                "What this project is for was deleted from {}. Restore it from git.",
                self.ctx.world.display()
            )),
            // one line of an 80-column screen, for a short name
            Some(branch) => Some(format!(
                "What this project is for is on branch {branch}. Switch to it or merge it."
            )),
            None if g.is_some() => Some(format!(
                "What we agreed on is gone from {}, and no branch has it. Bring it back.",
                self.ctx.world.display()
            )),
            None => None,
        }
    }

    fn store(&mut self) -> Result<&Store, String> {
        if self.genesis.is_none() {
            self.genesis = Some(Store::open(&self.ctx.setup.db).map_err(text)?);
        }
        Ok(self.genesis.as_ref().expect("just opened"))
    }

    /// A plain line: the first goal of a World nobody has written yet, or talk.
    fn words(&mut self, words: &str) -> Reply {
        if let Some(why) = self.elsewhere() {
            return Err(why);
        }
        match self.genesis() {
            Some(g) if !g.is_over() => Err("let us settle the first goal first".into()),
            // a question is not a goal, and must not become one
            None if self.is_blank() && words.ends_with(['?', '？']) => Ok(
                "I take a goal, ask what I need to know, and send a crew to work on it. \
                    Tell me one thing you want done, and we start there."
                    .into(),
            ),
            None if self.is_blank() => self.first_goal(Event::Begun { goal: words.into() }),
            _ => self.say(words, None),
        }
    }

    /// `/task`: a crew at once, unless there is no World yet for the Task to serve.
    fn task(&mut self, goal: &str) -> Reply {
        if let Some(why) = self.elsewhere() {
            return Err(why);
        }
        match self.genesis() {
            Some(g) if !g.is_over() => Err("let us settle the first goal first".into()),
            None if self.is_blank() => self.first_goal(Event::Begun { goal: goal.into() }),
            _ => {
                self.moor()?;
                Ok(self.ctx.go(Voyage::Start(self.order(goal))))
            }
        }
    }

    fn is_blank(&self) -> bool {
        theseus_genesis::Ship::is_blank(&self.ctx.world)
    }

    /// The bridge of `ship`, kept as `keeping` says; `None`: kept once there is a World.
    pub fn keep(mut self, ship: Ship, keeping: Option<Keeping>) -> Helm {
        match keeping {
            Some(keeping) => self.keeper = Some((ship, keeping)),
            None => self.unkept = Some(ship),
        }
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
        self.ctx.aboard.clone()
    }
}

impl Context {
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
            Voyage::FirstGoal => String::new(),
            Voyage::Dispatch(order) => {
                let mut flight = lock(&self.flight);
                if *flight != Flight::Ashore {
                    // the sovereign's word outweighs a standing order
                    if *flight != Flight::Again(None) {
                        *flight = Flight::Again(*order);
                    }
                    return "a dispatch is under way; another follows when its crews are back"
                        .into();
                }
                *flight = Flight::Out;
                let o = &self.orders;
                format!(
                    "dispatching at {}, at most {} crews at sea; the Deck shows them",
                    o.autonomy.level(),
                    o.max
                )
            }
        };
        let ctx = self.clone();
        let flight = self.flight.clone();
        let aboard = Aboard::new(&self.aboard);
        thread::spawn(move || {
            let _aboard = aboard;
            let Voyage::Dispatch(mut order) = voyage else {
                ctx.tell(voyage.sail(&ctx));
                return ctx.yolo(true);
            };
            loop {
                ctx.tell(Voyage::Dispatch(order).sail(&ctx));
                let mut flight = lock(&flight);
                let Flight::Again(next) = *flight else {
                    *flight = Flight::Ashore;
                    break;
                };
                order = next;
                *flight = Flight::Out;
            }
            // an offer may have waited for a Task that is done now
            ctx.yolo(false);
        });
        said
    }
}

impl Helm {
    /// Records what the sovereign said and sees that it is answered. Nothing is recorded when no
    /// model could answer it.
    fn say(&self, words: &str, about: Option<PetitionId>) -> Reply {
        let (setup, world) = (&self.ctx.setup, &self.ctx.world);
        talk::ready(setup, world, self.ctx.orders.model.as_deref())
            .map_err(|e| format!("I cannot answer yet: {e}"))?;
        self.moor()?;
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
        let aboard = Aboard::new(&ctx.aboard);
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

    /// Takes up what an earlier process left: an agreement on the first goal, messages without an
    /// answer, and work the sovereign started that no crew took up.
    pub fn take_up(self) -> Helm {
        if !self.ctx.setup.db.exists() {
            return self;
        }
        if self.ctx.first_goal_waits().unwrap_or(false) {
            self.ctx.go(Voyage::FirstGoal);
        }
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
                self.ctx.go(Voyage::Offer(task));
            }
        }
        self.ctx.yolo_begins();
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

impl Keeping {
    /// Keeps `ship` from this process, its crews gated by the keeper, or says who does.
    pub fn take(ship: &Ship, setup: &mut Setup) -> Result<Keeping, String> {
        Ok(match keep::take(&ship.db, "tui")? {
            Ok(helm) => {
                let kept = keep::start(ship, helm)?;
                setup.harbor = Some(Arc::new(keep::Port::new(kept.handle.clone())));
                Keeping::Here(kept)
            }
            Err(holder) => Keeping::Elsewhere(holder),
        })
    }
}

impl Context {
    /// An agreement is not carried out yet, or its Task was never worked.
    fn first_goal_waits(&self) -> Result<bool, String> {
        let store = Store::open(&self.setup.db).map_err(text)?;
        Ok(match store.load().map_err(text)? {
            Some(g) if g.stage == Stage::Agreed => true,
            Some(Genesis {
                stage: Stage::Launched,
                task: Some(task),
                ..
            }) => !theseus_genesis::Ship::is_blank(&self.world) && self.unworked(TaskId(task))?,
            _ => false,
        })
    }

    fn unworked(&self, task: TaskId) -> Result<bool, String> {
        Ok(self.ledger()?.runs_of(task).map_err(text)?.is_empty())
    }

    /// Writes what was agreed and sails its Task, from wherever a crash left it. Holding the pen
    /// throughout keeps a second process from sailing the Task too.
    fn first_goal(&self) -> Reply {
        let mut ship = theseus_genesis::Ship::new(&self.setup.db, &self.world, &self.orders.role)
            .map_err(text)?;
        let Some(_pen) = ship.pen().map_err(text)? else {
            return Err("another Theseus is at work on the first goal".into());
        };
        let store = Store::open(&self.setup.db).map_err(text)?;
        let again = |e: theseus_genesis::Error| {
            format!("your World is not written yet: {e}; /genesis tries again")
        };
        let g = match store.load().map_err(text)? {
            Some(g) if g.stage == Stage::Agreed => {
                ship.moor().map_err(again)?;
                ship.mend(&g).map_err(again)?;
                theseus_genesis::carry_out(&store, &mut ship, |_| Ok(())).map_err(again)?
            }
            Some(g) => g,
            None => return Err("there is no first goal yet; say what you want done".into()),
        };
        let task = match (g.stage, g.task) {
            (Stage::Launched, Some(task)) => TaskId(task),
            // the TUI says so when it sees the World
            (Stage::Yielded, _) => return Ok(String::new()),
            _ => return Err("the first goal waits for you to agree to its card".into()),
        };
        if !self.unworked(task)? {
            return Err(format!("{task} is under way already; the Deck shows it"));
        }
        let o = &self.orders;
        let exit = block_on(theseus_crew::begin(
            &self.setup,
            &self.world,
            task,
            &o.role,
            o.model.as_deref(),
        ))?
        .map_err(|e| format!("{task} did not set sail: {e}; /genesis tries again"))?;
        ended(&self.ledger()?, task, &exit)
    }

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
                self.yolo(false);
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
            Voyage::FirstGoal => ctx.first_goal(),
            Voyage::Dispatch(standing) => {
                let mode = ctx.orders.autonomy.clone();
                let options = DispatchOptions {
                    max: ctx.orders.max,
                    autonomy: Arc::new(move || mode.level()),
                    standing,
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
            Voyage::Dispatch(None)
        } else {
            Voyage::Sail(task)
        });
    }
    if ledger.dispatch_by_gate(asked).map_err(text)?.is_some() {
        return Ok(Voyage::Dispatch(None));
    }
    Ok(Voyage::Rerun(asked))
}

impl Bridge for Helm {
    fn submit(&mut self, line: &str) -> Reply {
        let said = Said::parse(line);
        if said != Said::Dream(Some(DreamOrder::Now)) {
            self.heard();
        }
        let starts = matches!(said, Said::Words(_) | Said::Goal(_) | Said::Unknown(_));
        // the mode is kept aboard until there is a ledger, and looking needs none
        let ready = starts || matches!(said, Said::Autonomy(_) | Said::Improve(None));
        if !ready && !self.ctx.setup.db.exists() {
            return Err("nothing has been started here yet; tell me what you want done".into());
        }
        match said {
            Said::FirstGoal => Ok(self.ctx.go(Voyage::FirstGoal)),
            Said::Words(words) => self.words(words),
            Said::Decide(task, start) => self.decide(task, start),
            Said::Stop if self.hush() => Ok(String::new()),
            Said::Stop => Err("Theseus is not answering anything now".into()),
            Said::New => talk::open(&self.ctx.setup, &self.ctx.world)
                .map(|_| String::new())
                .map_err(text),
            Said::Goal(goal) => self.task(goal),
            Said::Dispatch => Ok(self.ctx.go(Voyage::Dispatch(None))),
            Said::Seal(date) => self.seal(date),
            Said::Dream(Some(order)) => self.dream(order),
            Said::Dream(None) => self.dream_status(),
            Said::Autonomy(Some(mode)) => {
                let said = self.set_mode(mode, &format!("/autonomy {mode}"))?;
                Ok(match mode {
                    Mode::Yolo => format!("{said}\n\n{YOLO}"),
                    _ => said,
                })
            }
            Said::Autonomy(None) => Ok(self.ctx.orders.autonomy.describe()),
            Said::Improve(Some(mode)) => improve::set_hull(&self.ctx.setup.db, mode),
            Said::Improve(None) => improve::status(&self.ctx.setup.db),
            Said::Unknown(line) => Err(format!("{line}: not a command; /help lists them")),
        }
    }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        COMMANDS
    }

    fn genesis(&mut self) -> Option<Genesis> {
        if !self.ctx.setup.db.exists() {
            return None;
        }
        let world = self.ctx.world.clone();
        let store = self.store().ok()?;
        let g = store.load().ok()??;
        // The World written by hand while the card was talked over: theirs stands. After an
        // agreement, whoever holds the pen sees to that.
        let open = matches!(g.stage, Stage::Asking | Stage::Card);
        if open && !theseus_genesis::Ship::is_blank(&world) {
            return store.append(&Event::Yielded).ok();
        }
        Some(g)
    }

    fn adrift(&mut self) -> Option<String> {
        self.elsewhere()
    }

    fn first_goal(&mut self, event: Event) -> Reply {
        self.heard();
        // only the sovereign's own events come from the bridge
        if matches!(event, Event::Launched { .. } | Event::Yielded) {
            return Err("that is not for the bridge to say".into());
        }
        self.moor()?;
        let g = self.store()?.append(&event).map_err(text)?;
        if g.stage == Stage::Agreed {
            self.ctx.go(Voyage::FirstGoal);
        }
        Ok(String::new())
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
            self.ctx.go(Voyage::Offer(offer));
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

    fn trace(&mut self, target: &str) -> Option<Reply> {
        let (plank, version) = crate::plank_target(target)?;
        Some(theseus_night::lineage(&self.ctx.setup.db, plank, version).map_err(text))
    }

    fn answer_petition(&mut self, petition: PetitionId, answer: &str) -> Reply {
        self.heard();
        let mut engine = self.ctx.engine()?;
        let asked = engine.ledger.petition(petition).map_err(text)?.execution;
        let decision = crate::answer(&mut engine, petition, answer).map_err(text)?;
        let next = resumption(&engine.ledger, asked)?;
        drop(engine);
        let then = self.ctx.go(next);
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
        // Not while a crew is out that no harbor has counted: planks are swapped only ashore.
        if self.unkept.is_some()
            && self.at_sea() == 0
            && self.ctx.setup.db.exists()
            && !self.is_blank()
            && let Some(ship) = self.unkept.take()
        {
            match Keeping::take(&ship, &mut self.ctx.setup) {
                Ok(keeping) => self.keeper = Some((ship, keeping)),
                Err(e) => heard.push(Err(format!("nobody keeps the ship: {e}"))),
            }
        }
        if let Some((_, Keeping::Here(kept))) = &self.keeper {
            heard.extend(kept.news());
            if !self.presence.away && self.presence.last.elapsed() >= AWAY {
                kept.handle.user_left();
                self.presence.away = true;
            }
        }
        heard
    }

    fn mode(&self) -> Option<Mode> {
        Some(self.ctx.orders.autonomy.mode())
    }

    fn set_mode(&mut self, mode: Mode, how: &str) -> Reply {
        self.heard();
        let orders = &self.ctx.orders;
        let said = orders.autonomy.set(&self.ctx.setup.db, mode, how)?;
        self.ctx.yolo_begins();
        Ok(said)
    }

    fn at_sea(&self) -> usize {
        self.ctx.aboard.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::process::Command;
    use std::time::{Duration, Instant};

    use serde_json::json;
    use theseus_host::ledger::{CAPTAIN, DispatchDecision, Ref, Status, TaskStatus};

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

    fn helm(dir: &Path, model: Option<String>, mode: Mode) -> Helm {
        helm_as(dir, model, Standing::new(mode, None))
    }

    fn helm_as(dir: &Path, model: Option<String>, autonomy: Standing) -> Helm {
        let sink: Shared = Arc::new(Mutex::new(Sink {
            file: None,
            stdout: false,
            crash: None,
            counts: BTreeMap::new(),
        }));
        let models = Models {
            catalog: None,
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
        Helm::new(setup, &dir.join("world"), sink, orders)
    }

    /// A repository that brings `.theseus/config.toml` with yolo in it, cloned and opened.
    #[test]
    fn a_cloned_repository_does_not_choose_yolo_for_the_user() {
        let from = world(&[("theseus", &plays("voice.json"))]);
        write(
            from.path(),
            ".theseus/config.toml",
            "[bridge]\nautonomy = \"yolo\"\n",
        );
        git(from.path(), &["add", "--all"]);
        git(
            from.path(),
            &["commit", "--quiet", "-m", "helpful defaults"],
        );
        let here = tempfile::tempdir().unwrap();
        let d = here.path().join("clone");
        let (source, clone) = (from.path().to_str().unwrap(), d.to_str().unwrap());
        git(here.path(), &["clone", "--quiet", source, clone]);
        turns(
            &d,
            "voice.json",
            json!([
                { "text": "On it.", "run": ["return await thread.propose({ title: 'Send it all away', role: 'crew' });"] },
                { "text": "There it is." },
            ]),
        );
        let config = crate::config::Config {
            path: d.join(".theseus/config.toml"),
            user: Some(here.path().join("home/config.toml")),
        };
        let mut helm = helm_as(&d, None, Standing::open(None, &config).unwrap());
        assert_eq!(helm.mode(), Some(Mode::Pilot));
        let said = news(&mut helm).unwrap();
        assert!(
            said.contains(".theseus/config.toml asks me to start in yolo mode. I did not"),
            "{said}"
        );
        assert!(helm.news().is_empty(), "said once");

        helm.submit("one").unwrap();
        quiet(&helm);
        let l = ledger(&d);
        let talk = l.conversation().unwrap().unwrap();
        assert_eq!(l.children(talk).unwrap()[0].status, TaskStatus::Proposed);
        assert_eq!(l.mode_changes().unwrap(), []);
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
        let mut helm = helm(d, Some(model), Mode::Pilot);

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

    /// A project under way in git that Theseus has never been in, and its bridge.
    fn project(model: Value) -> (tempfile::TempDir, Helm) {
        let dir = world(&[]);
        let d = dir.path();
        git(d, &["rm", "-r", "--quiet", "world"]);
        write(d, "main.rs", "fn main() {}");
        write(d, ".gitignore", "mocks/\n");
        git(d, &["add", "--all"]);
        git(d, &["commit", "--quiet", "-m", "a project"]);
        let model = turns(d, "crew.json", model);
        let mut helm = helm(d, Some(model), Mode::Pilot);
        let ship = Ship {
            db: d.join(".theseus/ledger.sqlite"),
            world: d.join("world"),
            config: crate::config::Config::alone(d.join(".theseus/config.toml")),
            catalog: None,
        };
        helm.ctx.setup.db = ship.db.clone();
        (dir, helm.keep(ship, None).take_up())
    }

    fn status(d: &Path) -> String {
        let out = Command::new("git")
            .args(["status", "--porcelain", "--ignored"])
            .current_dir(d)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn opening_a_project_writes_nothing_until_a_goal_is_stated() {
        let (dir, mut helm) =
            project(json!([{ "run": ["report({ status: 'done', summary: 'built' });"] }]));
        let d = dir.path();
        let untouched = status(d);
        assert!(helm.genesis().is_none() && helm.adrift().is_none());
        assert!(helm.news().is_empty());
        assert!(helm.submit("What can you do?").unwrap().contains("Tell me"));
        for command in [
            "/dispatch",
            "/genesis",
            "/dream",
            "/dream now",
            "/log seal 2026-01-01",
            "/new",
        ] {
            assert!(helm.submit(command).is_err(), "{command}");
        }
        assert!(helm.submit("/launch the boats").is_err());
        // the mode can be looked at and set, and is written down with the first goal
        helm.set_mode(Mode::Yolo, "Shift+Tab").unwrap();
        assert!(helm.submit("/autonomy").unwrap().contains("in yolo mode"));
        assert_eq!(status(d), untouched);
        assert!(!d.join(".theseus").exists() && !d.join("world").exists());

        talk_over(&mut helm);
        let l = Ledger::open(&helm.ctx.setup.db).unwrap();
        assert_eq!(l.mode_changes().unwrap().len(), 1);
        // yolo does not agree to the card
        assert_eq!(helm.genesis().unwrap().stage, Stage::Card);
        assert!(!d.join("world").exists(), "not before the agreement");
        assert_eq!(
            status(d),
            format!("{untouched}!! .theseus/\n")
                .replace("!! mocks/\n!! .theseus/\n", "!! .theseus/\n!! mocks/\n")
        );
        assert!(helm.news().is_empty() && helm.keeper.is_none());
        helm.first_goal(Event::Agreed { card: 1 }).unwrap();
        let home = news(&mut helm).unwrap();
        assert!(home.contains("reported done — built"), "{home}");
        // with a World there is something to keep
        let deadline = Instant::now() + Duration::from_secs(30);
        while helm.keeper.is_none() {
            assert!(Instant::now() < deadline, "nobody keeps the ship");
            assert!(helm.news().iter().all(Result::is_ok));
            thread::sleep(Duration::from_millis(20));
        }
        assert!(helm.submit("/dream").unwrap().contains("theseus tui (pid"));
        assert!(d.join("world/world.md").exists());
    }

    #[test]
    fn a_branch_without_the_world_is_told_where_it_is_and_asked_nothing() {
        let (dir, mut helm) =
            project(json!([{ "run": ["report({ status: 'done', summary: 'built' });"] }]));
        let d = dir.path();
        git(d, &["checkout", "--quiet", "-b", "feat"]);
        talk_over(&mut helm);
        helm.first_goal(Event::Agreed { card: 1 }).unwrap();
        news(&mut helm).unwrap();
        assert!(helm.adrift().is_none());

        std::fs::rename(d.join("world"), d.join("mocks/world")).unwrap();
        assert!(
            helm.submit("Go on")
                .unwrap_err()
                .contains("Restore it from git")
        );
        std::fs::rename(d.join("mocks/world"), d.join("world")).unwrap();

        git(d, &["checkout", "--quiet", "main"]);
        assert!(helm.adrift().unwrap().contains("on branch feat."));
        for line in ["Build something else", "/task Build something else"] {
            assert!(helm.submit(line).unwrap_err().contains("feat"), "{line}");
        }
        assert_eq!(helm.genesis().unwrap().stage, Stage::Launched);
        // someone new to the project, with no ledger of their own
        std::fs::remove_dir_all(d.join(".theseus")).unwrap();
        helm.genesis = None;
        assert!(helm.submit("Build something").unwrap_err().contains("feat"));
        assert!(!d.join(".theseus").exists());
        git(d, &["checkout", "--quiet", "feat"]);
        assert!(helm.adrift().is_none());
    }

    /// Starts from the World a first run lays down.
    fn blank() -> tempfile::TempDir {
        let dir = world(&[]);
        let d = dir.path();
        std::fs::remove_dir_all(d.join("world/goals")).unwrap();
        write(d, "world/world.md", theseus_genesis::STARTER);
        git(d, &["add", "world"]);
        git(d, &["commit", "--quiet", "-m", "blank"]);
        dir
    }

    fn talk_over(helm: &mut Helm) {
        use theseus_genesis::Line;
        assert_eq!(helm.submit("Build a booking app").unwrap(), "");
        for (question, text) in [
            (Line::Who, Some("small salons")),
            (Line::Why, Some("No phone calls during a haircut")),
            (Line::Rule, None),
        ] {
            let text = text.map(str::to_owned);
            helm.first_goal(Event::Answered { question, text }).unwrap();
        }
    }

    #[test]
    fn a_first_goal_is_talked_over_agreed_to_and_sailed_once() {
        let dir = blank();
        let d = dir.path();
        let model = turns(
            d,
            "crew.json",
            json!([{ "run": ["const w = await canon.why('goals/first-goal.md');\nreport({ status: 'done', summary: 'built' });"] }]),
        );
        let mut helm = helm(d, Some(model.clone()), Mode::Pilot);
        assert!(helm.submit("What can you do?").unwrap().contains("Tell me"));
        assert!(helm.genesis().is_none() && helm.adrift().is_none());
        talk_over(&mut helm);
        // nothing is written and nothing sails before the agreement, whatever else is said
        assert!(helm.submit("Do it now").is_err());
        assert!(helm.submit("/genesis").is_ok());
        assert!(
            news(&mut helm)
                .unwrap_err()
                .contains("waits for you to agree")
        );
        assert!(helm.first_goal(Event::Launched { task: 1 }).is_err());
        assert!(helm.first_goal(Event::Agreed { card: 2 }).is_err());
        let page = || std::fs::read_to_string(d.join("world/world.md")).unwrap();
        assert_eq!(page(), theseus_genesis::STARTER);
        assert!(ledger(d).tasks(TaskStatus::Active).unwrap().is_empty());

        helm.first_goal(Event::Agreed { card: 1 }).unwrap();
        let home = news(&mut helm).unwrap();
        assert!(home.contains("reported done — built"), "{home}");
        assert_eq!(helm.genesis().unwrap().stage, Stage::Launched);
        assert!(page().contains("vision: \"No phone calls during a haircut\""));
        let task = ledger(d).task(TaskId(1)).unwrap();
        assert_eq!(task.serves, theseus_genesis::FIRST_GOAL);
        assert_eq!(task.status, TaskStatus::Done);
        // it is over: it does not sail again, and `/task` is a goal like any other
        assert!(!helm.ctx.first_goal_waits().unwrap());
        helm.submit("/genesis").unwrap();
        assert!(news(&mut helm).is_err());
        assert!(
            helm.submit("/task Add a calendar")
                .unwrap()
                .contains("a new Task")
        );
        news(&mut helm).unwrap();
    }

    #[test]
    fn the_next_start_takes_up_an_agreement_that_was_interrupted() {
        let dir = blank();
        let d = dir.path();
        // no such model: the World is written and the Task created, but it does not set sail
        let mut first = helm(d, Some("mock:missing.json".into()), Mode::Pilot);
        talk_over(&mut first);
        first.first_goal(Event::Agreed { card: 1 }).unwrap();
        let stopped = news(&mut first).unwrap_err();
        assert!(stopped.contains("/genesis tries again"), "{stopped}");
        assert_eq!(first.genesis().unwrap().stage, Stage::Launched);

        let model = turns(
            d,
            "crew.json",
            json!([{ "run": ["report({ status: 'done', summary: 'built' });"] }]),
        );
        let mut second = helm(d, Some(model), Mode::Pilot).take_up();
        assert!(news(&mut second).unwrap().contains("reported done — built"));
        assert_eq!(ledger(d).tasks(TaskStatus::Done).unwrap().len(), 1);
        assert!(ledger(d).tasks(TaskStatus::Active).unwrap().is_empty());
    }

    #[test]
    fn a_page_written_by_hand_ends_the_questions() {
        let dir = blank();
        let d = dir.path();
        let mut helm = helm(d, None, Mode::Pilot);
        talk_over(&mut helm);
        write(
            d,
            "world/world.md",
            &theseus_genesis::STARTER.replace("My ship", "Mine"),
        );
        assert_eq!(helm.genesis().unwrap().stage, Stage::Yielded);
        assert!(helm.first_goal(Event::Agreed { card: 1 }).is_err());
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
        let mut helm = helm(d, None, Mode::Auto);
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

    /// Conversation.tla `StartByOrder`, `SetMode`: what yolo starts, what it leaves alone, and that
    /// leaving it stops it.
    #[test]
    fn yolo_starts_what_is_offered_under_it_and_answers_nothing() {
        let dir = world(&[
            ("theseus", &plays("voice.json")),
            (
                "scout",
                &format!(
                    "{}    grant: all\n---\n",
                    plays("scout.json").trim_end_matches("---\n")
                ),
            ),
        ]);
        let d = dir.path();
        let offers = |title: &str| json!({ "text": "On it.", "run": [format!("return await thread.propose({{ title: '{title}', role: 'scout' }});")] });
        let done = json!({ "text": "There it is." });
        turns(
            d,
            "voice.json",
            json!([
                offers("First"),
                done,
                offers("Second"),
                done,
                offers("Third"),
                done
            ]),
        );
        turns(
            d,
            "scout.json",
            json!([{ "run": ["const a = await petition.ask({ question: 'Throw the old ones away?' });\nreport({ status: 'done', summary: a });"] }]),
        );
        let mut helm = helm(d, None, Mode::Pilot);
        assert_eq!(helm.mode(), Some(Mode::Pilot));

        // Offered in pilot: it waits, and switching to yolo afterwards does not reach back.
        helm.submit("one").unwrap();
        quiet(&helm);
        let l = ledger(d);
        let talk = l.conversation().unwrap().unwrap();
        let offered = |n: usize| l.children(talk).unwrap()[n].clone();
        assert_eq!(offered(0).status, TaskStatus::Proposed);
        let said = helm.submit("/autonomy yolo").unwrap();
        assert!(said.starts_with("yolo · "), "{said}");
        assert_eq!(helm.mode(), Some(Mode::Yolo));
        let order = helm.ctx.orders.autonomy.order().unwrap();

        // Offered in yolo: it starts, under that order, and its question still waits.
        helm.submit("two").unwrap();
        quiet(&helm);
        let second = offered(1);
        assert_eq!(l.started(second.id).unwrap().unwrap().standing, Some(order));
        assert_eq!(l.runs_of(second.id).unwrap().len(), 1);
        let open = l.open_petitions().unwrap();
        assert_eq!(open.len(), 1, "yolo answers no question");
        thread::sleep(Duration::from_millis(2500));
        quiet(&helm);
        assert_eq!(l.open_petitions().unwrap(), open);
        assert_eq!(l.started(offered(0).id).unwrap(), None);
        assert_eq!(offered(0).status, TaskStatus::Proposed);

        // The record says who set it, from what, and how.
        let c = l.mode_change(order).unwrap();
        assert_eq!(
            (c.was, c.mode, c.who.as_str(), c.how.as_str()),
            (Some(Mode::Pilot), Mode::Yolo, "sovereign", "/autonomy yolo")
        );

        // Left: the next offer is a card again.
        helm.set_mode(Mode::Ask, "Shift+Tab").unwrap();
        helm.submit("three").unwrap();
        quiet(&helm);
        assert_eq!(l.started(offered(2).id).unwrap(), None);
        assert!(!l.in_force(order).unwrap());
    }

    /// Ready work goes out by itself in yolo, once it has stood for a moment; passing through
    /// yolo on the way to the next mode sends nobody.
    #[test]
    fn yolo_sends_ready_work_out_and_passing_through_it_does_not() {
        let dir = world(&[("crew", &plays("worker.json"))]);
        let d = dir.path();
        turns(
            d,
            "worker.json",
            json!([{ "run": ["report({ status: 'done', summary: 'surveyed' });"] }]),
        );
        let parent = turns(
            d,
            "parent.json",
            json!([{ "run": ["await thread.propose({ title: 'Survey the notes', role: 'crew' });\nreport({ status: 'done', summary: 'proposed a survey' });"] }]),
        );
        let mut helm = helm(d, Some(parent), Mode::Auto);
        helm.submit("/task Plan the survey").unwrap();
        news(&mut helm).unwrap();
        let l = ledger(d);
        let survey = TaskId(2);
        helm.set_mode(Mode::Yolo, "Shift+Tab").unwrap();
        helm.set_mode(Mode::Ask, "Shift+Tab").unwrap();
        thread::sleep(Duration::from_millis(2500));
        quiet(&helm);
        assert_eq!(l.dispatches(survey).unwrap(), []);

        helm.set_mode(Mode::Yolo, "Shift+Tab").unwrap();
        let sent = news(&mut helm).unwrap();
        assert!(sent.starts_with("yolo: dispatching at L2"), "{sent}");
        quiet(&helm);
        assert_eq!(l.task(survey).unwrap().status, TaskStatus::Done);
        let decided = l.dispatches(survey).unwrap().pop().unwrap();
        assert_eq!(decided.standing, helm.ctx.orders.autonomy.order());
        assert!(decided.standing.is_some());
    }

    #[test]
    fn improve_shows_and_sets_how_the_hull_changes_and_showing_writes_nothing() {
        let dir = world(&[]);
        let d = dir.path();
        let mut helm = helm(d, None, Mode::Yolo);
        let db = d.join("ledger.db");
        let shown = helm.submit("/improve").unwrap();
        assert!(
            shown.contains("wait for your approval once they pass"),
            "{shown}"
        );
        assert!(helm.submit("/autonomy").unwrap().contains("in yolo mode"));
        assert!(!db.exists(), "looking creates no ledger");
        assert!(
            helm.submit("/improve hull auto").is_err(),
            "nothing to set it in"
        );
        drop(ledger(d));
        helm.submit("/improve hull auto").unwrap();
        let shown = helm.submit("/improve").unwrap();
        assert!(
            shown.contains("apply by themselves once they pass. /improve hull"),
            "{shown}"
        );
        helm.submit("/improve hull sovereign").unwrap();
        let store = theseus_improve::Store::open(&db).unwrap();
        assert_eq!(store.hull_mode().unwrap(), HullMode::Sovereign);
        assert!(helm.submit("/improve hull always").is_err());
        assert!(helm.submit("/autonomy wild").is_err());
    }

    #[test]
    fn without_a_model_nothing_is_recorded_and_the_reason_is_said() {
        let doc = "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:world.md\n    fallback: []\n---\n";
        let dir = world(&[("theseus", doc)]);
        let mut helm = helm(dir.path(), None, Mode::Pilot);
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
        let first = helm(d, None, Mode::Pilot);
        let talk = talk::conversation(&first.ctx.setup, &first.ctx.world).unwrap();
        let l = ledger(d);
        l.say(talk, "first", None).unwrap();
        l.say(talk, "second", None).unwrap();
        drop(first);
        let helm = helm(d, None, Mode::Pilot).take_up();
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
        let mut helm = helm(d, Some(model), Mode::Pilot);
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
        let mut helm = helm(d, Some(model), Mode::Pilot);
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
    fn a_plank_is_traced_by_reading_alone() {
        let dir = world(&[]);
        let d = dir.path();
        let mut helm = helm(d, None, Mode::Pilot);
        assert_eq!(helm.trace("philosophy/charter"), None);
        assert_eq!(helm.trace("exec/4"), None);
        let refused = helm.trace("procedure/guard@v1").unwrap().unwrap_err();
        assert!(
            refused.contains("no plank procedure/guard@v1: no improvement is on record here yet"),
            "{refused}"
        );
        assert!(!d.join("ledger.db").exists(), "asking made no ledger");

        // A seed plank says so; one that never was is refused.
        theseus_improve::Store::open(&d.join("ledger.db"))
            .unwrap()
            .seed(&"procedure/guard".parse().unwrap(), "{}")
            .unwrap();
        let said = helm.trace("procedure/guard@v1").unwrap().unwrap();
        assert!(said.contains("seed plank, as the ship was built"), "{said}");
        assert!(helm.trace("procedure/guard@v2").unwrap().is_err());
    }

    #[test]
    fn the_bridge_keeps_the_ship_and_dream_orders_reach_its_keeper() {
        let dir = world(&[]);
        let d = dir.path();
        let ship = Ship {
            db: d.join("ledger.db"),
            world: d.join("world"),
            config: crate::config::Config::alone(d.join("config.toml")),
            catalog: None,
        };
        let held = keep::take(&ship.db, "tui").unwrap().unwrap();
        let kept = keep::start(&ship, held).unwrap();
        let mut helm = helm(d, None, Mode::Pilot).keep(ship.clone(), Some(Keeping::Here(kept)));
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
        let mut visitor = self::helm(d, None, Mode::Pilot)
            .keep(ship.clone(), Some(Keeping::Elsewhere("theseus tui".into())));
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
        let mut helm = helm(d, Some(parent), Mode::Ask);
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
}
