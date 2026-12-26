//! The engine behind `theseus tui`. What the operator does on the bridge becomes the same ledger
//! and Canon writes the CLI makes: a message is `theseus say`, starting what Theseus offered is
//! `theseus start`, `/task` orders work in the conversation and starts it at once, an answer is `theseus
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

mod crews;
mod fonts;
mod improve;
mod parts;
mod pictures;
mod port;
mod writing;
mod yolo;

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use theseus_ai::StreamEvent;
use theseus_crew::talk::{self, Talker};
use theseus_crew::{
    CancellationToken, Crew, CrewEvent, DispatchOptions, Errand, Observer, Order, Seat, Sender,
    Setup, Signal,
};
use theseus_dream::Order as DreamOrder;
use theseus_genesis::{Event, Genesis, Stage, Store, place};
use theseus_host::canon::Canon;
use theseus_host::ledger::{
    ActOption, EntryId, ExecutionId, Ledger, Mode, OfferId, Origin, PetitionId, ProposalId, Ref,
    RulePick, Seen, TalkKind, TaskId, Verdict, answered_elsewhere,
};
use theseus_host::shield::{Shield, State};
use theseus_host::{Completion, Engine, GoalOrder, GoalStep, Grant, Launch, RunOutcome};
use theseus_improve::HullMode;
use theseus_lang::{Lang, Phrase, Setting};
use theseus_loop::{Exit, LoopEvent};
use theseus_tui::{
    Bridge, Command, Eyes, Heard, Hidden, Job, Live, Reply, Roster, Speaking, Wake, WithPictures,
    is_command,
};

use crate::budget::Limits;
use crate::connect::Connector;
use crate::connect::desk::Desk;

mod acts;

use crate::autonomy::{Standing, yolo_begins};
use crate::ground::Ground;
use crate::keep::{self, Kept, Ship};
use crate::panel::Panel;
use crate::proposals::{self, Scribe};
use crate::speech::Speech;
use crate::words::{Came, Wrong};
use crate::{Shared, lock, shield, words};
use writing::{WRITING, Writing};

/// Who signs what the engine runs at the operator's word outside any run: the scripts of `theseus
/// exec`, and the corrections asked for on the bridge. Never the Captain: the ledger alone signs
/// that name, on the line that records a petition's answer.
pub const OPERATOR: &str = "operator";

/// The slash commands of the bridge, as the TUI lists them.
const COMMANDS: &[Command] = &[
    ("/task ", |l| l.cmd.task),
    ("/goal ", |l| l.cmd.goal),
    ("/always ", |l| l.cmd.always),
    ("/forget ", |l| l.cmd.forget),
    ("/approve ", |l| l.cmd.approve),
    ("/reject ", |l| l.cmd.reject),
    ("/start ", |l| l.cmd.start),
    ("/later ", |l| l.cmd.later),
    ("/answer ", |l| l.cmd.answer),
    ("/tell ", |l| l.cmd.tell),
    ("/stop", |l| l.cmd.stop),
    ("/stop ", |l| l.cmd.stop_task),
    ("/stop all", |l| l.cmd.stop_all),
    ("/resume", |l| l.cmd.resume),
    ("/again ", |l| l.cmd.again),
    ("/new", |l| l.cmd.new),
    ("/back", |l| l.cmd.back),
    ("/dispatch", |l| l.cmd.dispatch),
    ("/autonomy", |l| l.cmd.autonomy),
    ("/autonomy ask", |l| l.cmd.ask),
    ("/autonomy pilot", |l| l.cmd.pilot),
    ("/autonomy auto", |l| l.cmd.auto),
    ("/autonomy yolo", |l| l.cmd.yolo),
    ("/panel", |l| l.cmd.panel),
    ("/panel off", |l| l.cmd.panel_off),
    ("/panel on", |l| l.cmd.panel_on),
    ("/shield", |l| l.cmd.shield),
    ("/shield on", |l| l.cmd.shield_on),
    ("/shield off", |l| l.cmd.shield_off),
    ("/dream", |l| l.cmd.dream),
    ("/dream now", |l| l.cmd.dream_now),
    ("/dream off", |l| l.cmd.dream_off),
    ("/dream on", |l| l.cmd.dream_on),
    ("/genesis", |l| l.cmd.genesis),
    ("/log seal", |l| l.cmd.seal),
    ("/budget", |l| l.cmd.budget),
    ("/budget day ", |l| l.cmd.budget_day),
    ("/crew", |l| l.cmd.crew),
    ("/crew ", |l| l.cmd.crew_one),
    ("/improve", |l| l.cmd.improve),
    ("/improve hull auto", |l| l.cmd.hull_auto),
    ("/improve hull sovereign", |l| l.cmd.hull_sovereign),
    ("/language", |l| l.cmd.language),
    ("/language ko", |l| l.cmd.language_ko),
    ("/language en", |l| l.cmd.language_en),
    ("/language auto", |l| l.cmd.language_auto),
    ("/fonts", |l| l.cmd.fonts),
    ("/fonts install", |l| l.cmd.fonts_install),
    ("/fonts set", |l| l.cmd.fonts_set),
    ("/fonts undo", |l| l.cmd.fonts_undo),
];

/// No word from the sovereign on the bridge for this long: they have stepped away, and the
/// keeper hears so. Its own `dreaming.idle` counts from there.
const AWAY: Duration = Duration::from_secs(5 * 60);

/// How the bridge stands to the ship's keeper.
pub enum Keeping {
    /// This process keeps the ship: the bridge reports who is aboard, and crews ask it to sail.
    Here(Kept),
    /// Another process does (`theseus watch`); `/dream` goes to it as an order.
    Elsewhere(Phrase),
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
    /// It is this process's turn to answer: no other one is at it.
    mine: bool,
    /// Something more was said meanwhile.
    again: bool,
    said: Speaking,
    cancel: CancellationToken,
    /// Tells the bridge that there is more to hear.
    wake: Option<Wake>,
}

/// The bridge is told that what is said is another now.
fn more_to_hear(voice: &Mutex<Voice>) {
    let wake = lock(voice).wake.clone();
    if let Some(wake) = wake {
        wake();
    }
}

/// This process gives the answers while it lives.
struct Speaks(Arc<Mutex<Voice>>);

impl Speaks {
    fn here(voice: &Arc<Mutex<Voice>>) -> Speaks {
        lock(voice).mine = true;
        Speaks(voice.clone())
    }
}

impl Drop for Speaks {
    fn drop(&mut self) {
        lock(&self.0).mine = false;
        more_to_hear(&self.0);
    }
}

/// What `/task` becomes, and how `/dispatch` sends Tasks out.
#[derive(Clone)]
pub struct Orders {
    pub role: String,
    pub serves: Option<String>,
    pub model: Option<String>,
    pub max: usize,
    pub autonomy: Standing,
    pub panel: Panel,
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
    /// What the configuration says about spending, or what is wrong with it.
    limits: Result<Limits, Wrong>,
    /// `/models`: how they stand, signing in, storing keys.
    desk: Desk,
    connector: Arc<Connector>,
    /// `None` only while it is looked at.
    ground: Option<Ground>,
    /// Whether the terminal has fonts for what the bridge shows. `None`: nobody asked.
    fonts: Option<fonts::Fonts>,
    speech: Speech,
}

/// What a voyage's thread takes with it. Each thread opens its own ledger and runtime.
#[derive(Clone)]
struct Context {
    setup: Setup,
    world: PathBuf,
    sink: Shared,
    orders: Orders,
    /// How background work ended, oldest first, until the Console hears it.
    news: Arc<Mutex<Vec<Came>>>,
    /// Some of it failed, and the ground has not been looked at since.
    hurt: Arc<AtomicBool>,
    /// Held while the first goal is put down and worked on.
    founding: Arc<Mutex<()>>,
    voice: Arc<Mutex<Voice>>,
    flight: Arc<Mutex<Flight>>,
    aboard: Arc<AtomicUsize>,
    /// Yolo has offers to start as soon as a crew is back.
    offers_wait: Arc<AtomicBool>,
    /// What goes out as soon as crews may leave again.
    held: Arc<Mutex<Vec<Voyage>>>,
    /// Why work that was started has no crew, by what its last voyage said.
    refused: Arc<Mutex<BTreeMap<TaskId, Phrase>>>,
    /// Work that goes on as soon as there is a seat for its crew.
    queued: Arc<Mutex<BTreeSet<TaskId>>>,
}

/// A command that does nothing without what it is about.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Lacks {
    Task,
    Start,
    Tell,
    Later,
}

impl Lacks {
    /// What to write after it.
    fn said(self, lang: Lang) -> &'static str {
        match self {
            Lacks::Task => lang.helm.task_what,
            Lacks::Start => lang.helm.start_what,
            Lacks::Tell => lang.helm.tell_what,
            Lacks::Later => lang.helm.later_what,
        }
    }
}

/// A line typed in the box. `/why`, `/help` and `/models` never come here: the TUI answers the
/// first two and walks the third itself.
#[derive(Debug, PartialEq)]
enum Said<'a> {
    Words(&'a str),
    /// `/task`: straight to a crew.
    Goal(&'a str),
    /// A command without what it needs, and what to say about it.
    Short(Lacks),
    /// `/goal`: a Goal in the World, in the sovereign's own words.
    SetGoal(&'a str),
    /// `/goal done goals/x.md`, and `drop` and `reopen`.
    Step(GoalStep, &'a str),
    /// `/forget always/rule-3.md`: a rule holds no more.
    Forget(&'a str),
    /// `/approve proposal/N` and `/reject proposal/N why`: the verb, and the words after it.
    Review(ProposalId, &'a str, &'a str),
    /// `/start` and `/later` (`false`).
    Decide(TaskId, bool),
    /// `/start` with the parts of started work that a card named.
    Parts(Vec<TaskId>),
    /// `/tell`: words for the crew of a piece of work.
    Tell(TaskId, &'a str),
    Stop,
    New,
    /// `/back`: to the conversation it names, or the one before.
    Back(Option<TaskId>),
    Dispatch,
    /// `/answer`: a question that waits, and the answer to it.
    Answer(PetitionId, &'a str),
    /// `/genesis`: carry out the agreement on the first goal.
    FirstGoal,
    /// `/genesis <goal>`: these words are the first goal.
    Begin(&'a str),
    /// `None`: the newest day in the logbook.
    Seal(Option<&'a str>),
    /// `/dream now|off|on`; `None`: `/dream`, where the keeper stands.
    Dream(Option<DreamOrder>),
    /// `/stop task/N`, `/resume`, `/budget` and the like.
    Crews(crews::Ask<'a>),
    /// `/autonomy <mode>`; `None`: `/autonomy`, the mode in force and what each one does.
    Autonomy(Option<Mode>),
    /// `/panel on` and `/panel off`; `None`: `/panel`, how it stands.
    Panel(Option<bool>),
    /// `/shield on|off`; `None`: `/shield`, how it stands and what it keeps.
    Shield(Option<bool>),
    /// `/improve hull <mode>`; `None`: `/improve`, how Theseus may change itself.
    Improve(Option<HullMode>),
    /// `/language ko` and the like; `None`: `/language`, which one the bridge speaks.
    Language(Option<Setting>),
    /// `/fonts`, `/fonts install` and the like.
    Fonts(fonts::Ask),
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
        if let Some(goal) = command.strip_prefix("goal ").map(str::trim)
            && !goal.is_empty()
        {
            if let Some((step, id)) = GoalStep::parse(goal) {
                return Said::Step(step, id);
            }
            return Said::SetGoal(goal);
        }
        if let Some(goal) = command.strip_prefix("genesis ").map(str::trim)
            && !goal.is_empty()
        {
            return Said::Begin(goal);
        }
        if let Some((proposal, verb, words)) = proposals::typed(command) {
            return Said::Review(proposal, verb, words);
        }
        // what is to hold from now on is said in the talk, and picked on the card that comes of it
        if command
            .strip_prefix("always ")
            .is_some_and(|w| !w.trim().is_empty())
        {
            return Said::Words(command);
        }
        if let ["forget", id] = command.split_whitespace().collect::<Vec<_>>()[..]
            && id.ends_with(".md")
        {
            return Said::Forget(id);
        }
        let words: Vec<_> = command.split_whitespace().collect();
        if let Some(ask) = crews::Ask::parse(&words) {
            return Said::Crews(ask);
        }
        if let Some(rest) = command.strip_prefix("answer ") {
            return match rest.trim().split_once(char::is_whitespace) {
                Some((asked, answer)) => match asked.trim_start_matches("petition/").parse() {
                    Ok(n) => Said::Answer(PetitionId(n), answer.trim()),
                    Err(_) => Said::Unknown(line),
                },
                None => Said::Unknown(line),
            };
        }
        let id = |s: &str| s.strip_prefix("task/").unwrap_or(s).parse().map(TaskId);
        if let Some(rest) = command.strip_prefix("tell ")
            && let Some((task, words)) = rest.trim().split_once(char::is_whitespace)
        {
            return match id(task) {
                Ok(task) => Said::Tell(task, words.trim()),
                Err(_) => Said::Unknown(line),
            };
        }
        match command.split_whitespace().collect::<Vec<_>>().as_slice() {
            [verb @ ("start" | "later"), task] => match id(task) {
                Ok(task) => Said::Decide(task, *verb == "start"),
                Err(_) => Said::Unknown(line),
            },
            ["start", first, second, rest @ ..] => {
                let parts = [first, second].into_iter().chain(rest).map(|s| id(s));
                parts
                    .collect::<Result<_, _>>()
                    .map_or(Said::Unknown(line), Said::Parts)
            }
            ["back"] => Said::Back(None),
            ["back", talk] => match id(talk) {
                Ok(talk) => Said::Back(Some(talk)),
                Err(_) => Said::Unknown(line),
            },
            ["task"] => Said::Short(Lacks::Task),
            ["start"] => Said::Short(Lacks::Start),
            ["tell", ..] => Said::Short(Lacks::Tell),
            ["later"] => Said::Short(Lacks::Later),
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
            ["language"] => Said::Language(None),
            ["language", set] => match Setting::parse(set) {
                Some(set) => Said::Language(Some(set)),
                None => Said::Unknown(line),
            },
            ["panel"] => Said::Panel(None),
            ["panel", "on"] => Said::Panel(Some(true)),
            ["panel", "off"] => Said::Panel(Some(false)),
            ["shield"] => Said::Shield(None),
            ["shield", "on"] => Said::Shield(Some(true)),
            ["shield", "off"] => Said::Shield(Some(false)),
            ["fonts"] => Said::Fonts(fonts::Ask::Show),
            ["fonts", "install"] => Said::Fonts(fonts::Ask::Install),
            ["fonts", "set"] => Said::Fonts(fonts::Ask::Set),
            ["fonts", "undo"] => Said::Fonts(fonts::Ask::Undo),
            ["improve"] | ["improve", "hull"] => Said::Improve(None),
            ["improve", "hull", mode] => match mode.parse() {
                Ok(mode) => Said::Improve(Some(mode)),
                Err(_) => Said::Unknown(line),
            },
            _ if !is_command(line) => Said::Words(line),
            _ => Said::Unknown(line),
        }
    }
}

/// When the work that goes on again was cut off.
#[derive(Clone, Copy)]
enum Cut {
    Closed,
    JustNow,
}

/// What a crew could not do with its work.
#[derive(Clone, Copy)]
enum Go {
    Start,
    On,
}

/// Work that outlasts a key press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Voyage {
    /// A Task of the conversation, which the sovereign has started or ordered outright.
    Offer(TaskId),
    /// A Task whose run waited on the Captain, sailed on from where its ledger record stands.
    Sail(TaskId),
    /// An execution outside any run whose petition was answered, run again over its journal.
    Rerun(ExecutionId),
    /// `theseus dispatch`.
    Dispatch(Sender),
    /// The agreement on the first goal: the World written, its first Task created and sailed.
    FirstGoal,
}

/// The dispatcher of this process. One at a time: it owns the Tasks it dispatched, and two
/// dispatchers would sail one Task twice.
enum Flight {
    Ashore,
    /// Whoever asks for crews meanwhile asks this one.
    Out(Errand),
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

/// What of the `pasted` pieces of `line` is in `words`, with which it ends.
fn pasted_into(line: &str, words: &str, pasted: &[String]) -> Vec<String> {
    let line = line.trim_end();
    let from = line.len() - words.len();
    let cut = |piece: &String| {
        let whole = piece.trim();
        let ends = line.match_indices(whole).map(|(at, _)| at + whole.len());
        match ends.max() {
            Some(end) if end < from + whole.len() => {
                let part = line.get(from..end).filter(|p| !p.trim().is_empty())?;
                // what is left of a page is still a page's
                let own = theseus_host::ledger::is_own(piece);
                Some(part.to_owned() + if own { "" } else { "\n" })
            }
            _ => Some(piece.clone()),
        }
    };
    pasted.iter().filter_map(cut).collect()
}

/// An error of any part, for the bridge.
fn text(e: impl Into<Wrong>) -> Wrong {
    e.into()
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
        setup.reach = Some(connector.reach(true));
        let notice = orders.autonomy.notice().map(Ok);
        Helm {
            desk: Desk::new(
                connector.clone(),
                setup.clone(),
                world.to_path_buf(),
                orders.model.clone(),
            ),
            connector,
            ground: Some(Ground::under(&setup.db, world)),
            ctx: Context {
                setup,
                world: world.to_path_buf(),
                sink,
                orders,
                news: Arc::new(Mutex::new(notice.into_iter().collect())),
                hurt: Arc::default(),
                founding: Arc::default(),
                voice: Arc::default(),
                flight: Arc::new(Mutex::new(Flight::Ashore)),
                aboard: Arc::default(),
                offers_wait: Arc::default(),
                held: Arc::default(),
                refused: Arc::default(),
                queued: Arc::default(),
            },
            keeper: None,
            presence: Presence {
                last: Instant::now(),
                away: false,
            },
            genesis: None,
            unkept: None,
            limits: Err(Phrase::of(|l| l.helm.no_budgets).into()),
            fonts: None,
            speech: Speech::default(),
        }
    }

    /// With the language the user set, and where they set it.
    pub fn with_speech(mut self, speech: Speech) -> Helm {
        self.speech = speech;
        self
    }

    /// With what the configuration says about spending, for `/budget`.
    pub fn limits(mut self, limits: Result<Limits, Wrong>) -> Helm {
        self.limits = limits;
        self
    }

    /// The ledger, laid beside the World with the first thing the sovereign starts. The mode it
    /// is started under is in it first.
    fn moor(&self) -> Result<(), Wrong> {
        let db = &self.ctx.setup.db;
        if !db.exists() {
            match &self.unkept {
                Some(ship) => crate::ship::moor(db, &ship.config)?,
                None => self.ctx.ledger().map(drop)?,
            }
        }
        Ok(self.ctx.orders.autonomy.record(db)?)
    }

    /// Why nothing can start here although the project has a World: the branch checked out does
    /// not have it.
    fn elsewhere(&mut self) -> Option<Phrase> {
        // the user's own World starts from a page, which git has too
        if !self.is_blank() || self.ctx.world.join("world.md").exists() {
            return None;
        }
        let g = self.genesis();
        if g.as_ref().is_some_and(|g| !g.is_over()) {
            return None;
        }
        crate::ship::gone(&self.ctx.world, &self.ctx.setup.db, g.is_some())
    }

    fn store(&mut self) -> Result<&Store, Wrong> {
        if self.genesis.is_none() {
            self.genesis = Some(Store::open(&self.ctx.setup.db).map_err(text)?);
        }
        Ok(self.genesis.as_ref().expect("just opened"))
    }

    /// The first goal, in words typed or picked on the card `offer`.
    fn begin(&mut self, goal: &str, offer: Option<i64>) -> Reply {
        if let Some(why) = self.elsewhere() {
            return Err(why);
        }
        match self.genesis() {
            Some(g) if !g.is_over() => Err(Phrase::of(|l| l.helm.first_goal_first)),
            None if self.is_blank() => self.first_goal(Event::Begun {
                goal: goal.into(),
                offer,
                project: None,
            }),
            _ => Err(Phrase::of(|l| l.helm.has_first_goal)),
        }
    }

    /// Something was said in the conversation, so what follows is talk too, also where there is no
    /// World yet.
    fn talks(&self) -> bool {
        self.ctx.setup.db.exists()
            && self.ctx.ledger().is_ok_and(|l| {
                let talk = l.conversation().ok().flatten();
                let said = talk.and_then(|t| l.talk(t).ok()).unwrap_or_default();
                said.iter().any(|m| m.kind == TalkKind::Said)
            })
    }

    /// A model could answer now.
    fn can_answer(&self) -> bool {
        let model = self.ctx.orders.model.as_deref();
        talk::ready(&self.ctx.setup, &self.ctx.world, model).is_ok()
    }

    /// A plain line: the first goal of a World nobody has written yet, or talk. There a question
    /// is talk, and so is all that follows one (GenesisTalk.tla `SayTalk`).
    fn words(&mut self, words: &str) -> Reply {
        if let Some(why) = self.elsewhere() {
            return Err(why);
        }
        let asks = theseus_genesis::asks(words) == theseus_genesis::Asks::Yes;
        match self.genesis() {
            Some(g) if !g.is_over() => Err(Phrase::of(|l| l.helm.first_goal_first)),
            None if self.is_blank() && self.talks() => self.say(words, None),
            // a question is not a goal, and must not become one
            None if self.is_blank() && asks && !self.can_answer() => {
                Ok(Phrase::of(|l| l.helm.i_take_a_goal))
            }
            None if self.is_blank() && !asks => self.begin(words, None),
            _ => self.say(words, None),
        }
    }

    /// `/task`: a crew at once, unless there is no World yet for the Task to serve.
    fn task(&mut self, goal: &str) -> Reply {
        if let Some(why) = self.elsewhere() {
            return Err(why);
        }
        match self.genesis() {
            Some(g) if !g.is_over() => Err(Phrase::of(|l| l.helm.first_goal_first)),
            None if self.is_blank() => self.first_goal(Event::Begun {
                goal: goal.into(),
                offer: None,
                project: None,
            }),
            _ => {
                let order = self.order(goal);
                theseus_crew::can_start(&self.ctx.setup, &self.ctx.world, &order).map_err(text)?;
                self.moor()?;
                let (setup, world) = (&self.ctx.setup, &self.ctx.world);
                let task = talk::order(setup, world, &order).map_err(text)?;
                Ok(self.ctx.go(Voyage::Offer(task)))
            }
        }
    }

    /// `/goal`: before there is a World, the first goal, which lays it down.
    fn set_goal(&mut self, words: &str) -> Reply {
        if let Some(why) = self.elsewhere() {
            return Err(why);
        }
        match self.genesis() {
            Some(g) if !g.is_over() => Err(Phrase::of(|l| l.helm.first_goal_first)),
            None if self.is_blank() => self.first_goal(Event::Begun {
                goal: words.into(),
                offer: None,
                project: None,
            }),
            _ => {
                // said at once, not from the thread that writes
                GoalOrder::parse(words)?;
                self.moor()?;
                Ok(self.ctx.write(Writing::Goal(words.to_owned()), None))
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
                let said = kept.handle.obey(order).map_err(|why| match order {
                    DreamOrder::Now if kept.handle.clock().vars.off => {
                        Phrase::with(|lang| lang.helm.turns_on(&why.is(lang)))
                    }
                    _ => why,
                })?;
                // `/dream now` is the sovereign stepping away: the next word brings them back.
                if order == DreamOrder::Now {
                    self.presence.away = true;
                }
                Ok(said)
            }
            Some((ship, Keeping::Elsewhere(holder))) => {
                let (ship, ctx) = (ship.clone(), self.ctx.clone());
                thread::spawn(move || ctx.tell(keep::order(&ship, order)));
                Ok(Phrase::with(|lang| lang.helm.passed_on(&holder.is(lang))))
            }
            None => Err(Phrase::of(|l| l.helm.no_dream_here)),
        }
    }

    /// `/dream`: where the keeper stands, and what it goes without.
    fn dream_status(&self) -> Reply {
        let (ship, keeping) = self
            .keeper
            .as_ref()
            .ok_or_else(|| Phrase::of(|l| l.helm.no_dream_known))?;
        let said = keep::told(ship)?;
        let Keeping::Here(kept) = keeping else {
            return Ok(said);
        };
        Ok(Phrase::with(|lang| {
            let mut lines = vec![said.is(lang).to_owned()];
            let notes = kept.notes.iter().map(|n| lang.dream.noted(&n.is(lang)));
            lines.extend(notes);
            lines.join("\n")
        }))
    }

    /// How many threads are still at work. Quitting stops them where they stand, as a crash
    /// would; the next bridge on this ledger goes on with them ([`Helm::take_up`]).
    pub fn aboard(&self) -> Arc<AtomicUsize> {
        self.ctx.aboard.clone()
    }
}

impl Context {
    /// Sends a voyage out on a thread of its own; says what went.
    fn go(&self, voyage: Voyage) -> Phrase {
        self.go_in(voyage, None)
    }

    /// [`Context::go`] for a voyage that has a seat, given up when it is over.
    fn go_in(&self, voyage: Voyage, seat: Option<Seat>) -> Phrase {
        let said = match &voyage {
            Voyage::Offer(_) | Voyage::Sail(_) | Voyage::Rerun(_) | Voyage::FirstGoal => {
                Phrase::default()
            }
            Voyage::Dispatch(sender) => {
                let mut flight = lock(&self.flight);
                if let Flight::Out(errand) = &*flight {
                    errand.ask(*sender);
                    return Phrase::of(|l| l.helm.out_already);
                }
                *flight = Flight::Out(Errand::new(*sender));
                Phrase::of(|l| l.helm.sending(&self.orders.max))
            }
        };
        let ctx = self.clone();
        let flight = self.flight.clone();
        let aboard = Aboard::new(&self.aboard);
        thread::spawn(move || {
            let _aboard = aboard;
            let Voyage::Dispatch(_) = voyage else {
                ctx.tell(voyage.sail(&ctx));
                drop(seat);
                return ctx.crew_is_back();
            };
            loop {
                ctx.tell(voyage.sail(&ctx));
                let mut flight = lock(&flight);
                // asked for once more as it came to its end
                match &*flight {
                    Flight::Out(errand) if errand.waits() => {}
                    _ => {
                        *flight = Flight::Ashore;
                        break;
                    }
                }
            }
            // an offer may have waited for a Task that is done now
            ctx.yolo(false);
        });
        said
    }
}

impl Helm {
    fn say(&self, words: &str, about: Option<Ref>) -> Reply {
        self.say_with(WithPictures {
            words: words.to_owned(),
            about,
            ..WithPictures::default()
        })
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

    /// Carries out what was decided about proposals and an earlier process did not get to, on a
    /// thread of its own.
    fn finish_proposals(&self) {
        let ctx = self.ctx.clone();
        let aboard = Aboard::new(&self.ctx.aboard);
        thread::spawn(move || {
            let _aboard = aboard;
            for said in ctx.scribe().finish() {
                ctx.tell(said);
            }
        });
    }

    /// Tries the shield if the user has it on, while the screen is drawn, and tells them once each
    /// time that it cannot be had.
    pub fn shielded(self) -> Helm {
        let ctx = self.ctx.clone();
        let shield = Shield::ours();
        shield.when_down(move |why| ctx.tell(Reply::Ok(shield::down(why))));
        shield.settle_aside();
        self
    }

    /// Takes up what an earlier process left: an agreement on the first goal, messages without an
    /// answer, work the sovereign started that no crew took up, and work that was cut off.
    pub fn take_up(self) -> Helm {
        if self.ctx.setup.db.exists() {
            self.go_on_with_all(Cut::Closed);
            self.ctx.yolo_begins();
        }
        self
    }

    /// Goes on with whatever is in the middle, cut off `then`.
    fn go_on_with_all(&self, then: Cut) {
        self.finish_proposals();
        let first = self.ctx.first_goal_waits().unwrap_or(false);
        if first && self.ctx.founding.try_lock().is_ok() {
            self.ctx.go(Voyage::FirstGoal);
        }
        // the first goal's Task is started too, and its own voyage sails it
        let goal = |task: TaskId| first && self.ctx.is_first_goal(task);
        if let Err(e) = self.go_on(|task| !goal(task), then) {
            self.ctx.tell(Err(e));
        }
    }

    /// Whether something the sovereign agreed to is not in the World yet.
    fn waits_for_git(&self) -> bool {
        let unfinished = |l: Ledger| Ok(l.proposals()?.iter().any(|p| p.unfinished()));
        let unfinished = Ledger::open_existing(&self.ctx.setup.db)
            .and_then(|l| l.map_or(Ok(false), unfinished))
            .unwrap_or(false);
        unfinished || self.ctx.first_goal_waits().unwrap_or(false)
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
    fn correct(&self, entry: EntryId, note: &str) -> Result<EntryId, Wrong> {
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
        let _hold = self.ctx.hold(id)?;
        match engine.run(id).map_err(text)? {
            RunOutcome::Done {
                completion: Completion::Return(v),
                ..
            } => v
                .as_i64()
                .map(EntryId)
                .ok_or_else(|| format!("{id} returned {v}, not an entry").into()),
            RunOutcome::Failed { error, .. } => {
                Err(format!("{}: {}", error.name, error.message).into())
            }
            other => Err(format!("{id} ended without an entry: {other:?}").into()),
        }
    }
}

impl Keeping {
    /// Keeps `ship` from this process, its crews gated by the keeper, or says who does.
    pub fn take(ship: &Ship, setup: &mut Setup) -> Result<Keeping, Wrong> {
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
    fn scribe(&self) -> Scribe<'_> {
        Scribe {
            db: &self.setup.db,
            world: &self.world,
            sink: &self.sink,
            patience: WRITING,
        }
    }

    /// An agreement is not carried out yet, or its Task was never worked.
    fn first_goal_waits(&self) -> Result<bool, Wrong> {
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

    fn is_first_goal(&self, task: TaskId) -> bool {
        let of_it = |t: theseus_host::ledger::Task| {
            t.serves == theseus_genesis::FIRST_GOAL && t.created_by.is_none()
        };
        self.ledger().is_ok_and(|l| l.task(task).is_ok_and(of_it))
    }

    /// `task` was never worked on, and may be.
    fn unworked(&self, task: TaskId) -> Result<bool, Wrong> {
        let ledger = self.ledger()?;
        let begun = !ledger.runs_of(task).map_err(text)?.is_empty();
        Ok(!begun && !ledger.is_stopped(task).map_err(text)?)
    }

    /// Writes what was agreed and sails its Task, from wherever a crash left it. Holding the pen
    /// throughout keeps a second process from sailing the Task too.
    fn first_goal(&self) -> Came {
        let mut ship = theseus_genesis::Ship::new(&self.setup.db, &self.world, &self.orders.role)
            .map_err(text)?;
        let Some(_pen) = ship.pen().map_err(text)? else {
            return Err(Phrase::of(|l| l.helm.first_elsewhere).into());
        };
        let store = Store::open(&self.setup.db).map_err(text)?;
        let again = |e: theseus_genesis::Error| {
            let e = Wrong::from(e);
            e.with(|lang, why| lang.helm.world_not_written(&why))
        };
        let g = match store.load().map_err(text)? {
            Some(g) if g.stage == Stage::Agreed => {
                ship.moor().map_err(again)?;
                ship.mend(&g).map_err(again)?;
                theseus_genesis::carry_out(&store, &mut ship, |_| Ok(())).map_err(again)?
            }
            Some(g) => g,
            None => return Err(Phrase::of(|l| l.helm.no_first_goal).into()),
        };
        let task = match (g.stage, g.task) {
            (Stage::Launched, Some(task)) => TaskId(task),
            // the TUI says so when it sees the World
            (Stage::Yielded, _) => return Ok(Phrase::default()),
            _ => return Err(Phrase::of(|l| l.helm.agree_first).into()),
        };
        if !self.unworked(task)? {
            return Err(Phrase::of(|l| l.helm.first_under_way).into());
        }
        let o = &self.orders;
        let exit = block_on(theseus_crew::begin(
            &self.setup,
            &self.world,
            task,
            &o.role,
            o.model.as_deref(),
        ))?
        .map_err(|e| Wrong::from(e).with(|lang, why| lang.helm.first_not_started(&why)))?;
        offered(&self.ledger()?, task, &exit)
    }

    fn ledger(&self) -> Result<Ledger, Wrong> {
        Ledger::open(&self.setup.db).map_err(text)
    }

    fn engine(&self) -> Result<Engine, Wrong> {
        crate::engine(&self.setup.db, &self.world, &self.sink)
    }

    /// `/tell`, typed or picked on a card.
    fn tell_by_line(&self, task: TaskId, words: &str, pasted: &[String]) -> Reply {
        self.tell_crew(task, words, pasted)?;
        Ok(Phrase::of(|l| l.helm.told))
    }

    /// Words.tla `Say`: the crew of `task` hears it after the step it is on.
    fn tell_crew(&self, task: TaskId, words: &str, pasted: &[String]) -> Reply {
        self.ledger()?.say_to(task, words, pasted).map_err(text)?;
        Ok(Phrase::default())
    }

    /// Gives every answer that waits, telling [`Voice`] how each one goes.
    fn converse(&self) -> Result<(), Wrong> {
        let model = self.orders.model.as_deref();
        let talker = Talker::take(&self.setup)
            .map_err(text)?
            .of(&self.orders.autonomy.bridge());
        let _mine = Speaks::here(&self.voice);
        for conversation in talk::unfinished(&self.ledger()?).map_err(text)? {
            loop {
                let cancel = CancellationToken::new();
                {
                    let mut voice = lock(&self.voice);
                    voice.said = Speaking::default();
                    voice.cancel = cancel.clone();
                }
                let mut setup = self.setup.clone();
                setup.standing = Some(self.standing());
                setup.cancel = cancel;
                setup.observer = self.listener();
                let next = block_on(talker.next(&setup, &self.world, conversation, model))?;
                lock(&self.voice).said = Speaking::default();
                if next
                    .map_err(|e| Wrong::from(e).with(|lang, why| lang.helm.new_begins(&why)))?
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
            more_to_hear(&voice);
            then(signal);
        })
    }

    /// A Task by its title.
    fn named(&self, task: TaskId) -> Phrase {
        self.ledger()
            .map_or_else(|_| task.to_string().into(), |l| words::named(&l, task))
    }

    fn tell(&self, said: Result<Phrase, impl Into<Wrong>>) {
        let said = said.map_err(Into::into);
        if said.is_err() {
            self.hurt.store(true, Ordering::SeqCst);
        }
        lock(&self.news).push(said);
    }
}

/// Runs a crew future to its end on this thread. A crew holds the engine's `Rc`s, so each thread
/// runs a single-threaded runtime of its own, as the dispatcher's crews do.
fn block_on<F: Future>(f: F) -> Result<F::Output, Wrong> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(text)?;
    Ok(runtime.block_on(f))
}

impl Voyage {
    /// Works the voyage to its end; says how it ended.
    fn sail(self, ctx: &Context) -> Came {
        if let Some(task) = self.task() {
            lock(&ctx.refused).remove(&task);
        }
        match self {
            Voyage::Offer(task) => {
                let model = ctx.orders.model.as_deref();
                let exit = block_on(talk::sail_offer(&ctx.setup, &ctx.world, task, model))?
                    .map_err(|e| ctx.refuse(task, Go::Start, e));
                if exit.is_err() && ctx.shut() && ctx.unmanned(task) {
                    ctx.keep_back(self);
                    return Ok(Phrase::default());
                }
                let exit = exit?;
                offered(&ctx.ledger()?, task, &exit)
            }
            Voyage::Sail(task) => {
                let exit = block_on(theseus_crew::sail(&ctx.setup, task))?
                    .map_err(|e| ctx.refuse(task, Go::On, e))?;
                let ledger = ctx.ledger()?;
                theseus_crew::settle(&ctx.setup, &ledger, task)
                    .map_err(|e| ctx.refuse(task, Go::On, e))?;
                offered(&ledger, task, &exit)
            }
            Voyage::Rerun(id) => {
                let hold = ctx.hold(id)?;
                let outcome = ctx.engine()?.run(id).map_err(|e| format!("{id}: {e}"))?;
                drop(hold);
                match outcome {
                    RunOutcome::Done { .. } => Ok(Phrase::of(|l| l.helm.asked_finished)),
                    RunOutcome::Parked { .. } => Ok(Phrase::default()),
                    RunOutcome::Failed { error, .. } => {
                        Err(Phrase::of(|l| l.helm.asked_failed(&error.name, &error.message)).into())
                    }
                    RunOutcome::Diverged { seq, .. } => {
                        Err(Phrase::of(|l| l.helm.asked_diverged(&id, &seq)).into())
                    }
                }
            }
            Voyage::FirstGoal => {
                let _founding = lock(&ctx.founding);
                ctx.first_goal()
            }
            Voyage::Dispatch(sender) => {
                let errand = match &*lock(&ctx.flight) {
                    Flight::Out(errand) => errand.clone(),
                    Flight::Ashore => Errand::new(sender),
                };
                let mode = ctx.orders.autonomy.clone();
                let halts = ctx.setup.fleet.halts();
                let options = DispatchOptions {
                    max: ctx.orders.max,
                    autonomy: Arc::new(move || mode.level()),
                    errand: errand.clone(),
                    world: ctx.world.clone(),
                };
                let mut tally =
                    block_on(theseus_crew::dispatch(&ctx.setup, &options))?.map_err(text)?;
                // unless everything was stopped meanwhile
                if !tally.ashore.is_empty() && ctx.setup.fleet.halts() == halts {
                    ctx.keep_back(Voyage::Dispatch(errand.sender()));
                }
                // said when it was found
                tally.stuck.retain(|(task, why)| ctx.stuck(*task, why));
                let idle = tally.decided.is_empty()
                    && tally.sailed.is_empty()
                    && tally.ashore.is_empty()
                    && tally.stuck.is_empty()
                    && tally.failures.is_empty();
                // nobody asked, so there is nothing to say
                if idle && errand.sender() != Sender::Word {
                    return Ok(Phrase::default());
                }
                words::dispatched(&ctx.ledger()?, &tally)
            }
        }
    }
}

/// How a Task's last run ended; nothing for one offered in the conversation, which shows the end
/// of it already.
fn offered(ledger: &Ledger, task: TaskId, exit: &Exit) -> Came {
    let parent = ledger.task(task).map_err(text)?.parent;
    // The ledger posts the result to its own conversation. The TUI decides whether
    // that talk is visible when it reads the update, not when the crew finishes.
    if matches!(exit, Exit::Ended(_))
        && let Some(parent) = parent
        && ledger.is_conversation(parent).map_err(text)?
    {
        return Ok(Phrase::default());
    }
    words::ended(ledger, task, exit)
}

/// What `theseus resume` would do for `asked`, whose petition was just answered: sail on the
/// Task of its run, or run it again if it belongs to no run. A Task the dispatcher sent out, and
/// a gate it asked through, go back to the dispatcher: it owns them, and one owner sails a Task.
/// An answer speaks for that Task alone, unless the dispatcher was out for whatever is ready.
fn resumption(ledger: &Ledger, asked: ExecutionId) -> Result<Voyage, Wrong> {
    let back = |d| {
        let word = ledger.word_holds(&d).map_err(text)?;
        let sender = if word { Sender::Word } else { Sender::Picks };
        Ok(Voyage::Dispatch(sender))
    };
    if let Some(run) = ledger.run_of(asked).map_err(text)? {
        let task = ledger.run(run).map_err(text)?.task;
        return match ledger.dispatches(task).map_err(text)?.pop() {
            Some(dispatched) => back(dispatched),
            None => Ok(Voyage::Sail(task)),
        };
    }
    if let Some(gate) = ledger.dispatch_by_gate(asked).map_err(text)? {
        return back(gate);
    }
    Ok(Voyage::Rerun(asked))
}

impl Live for Context {
    fn speaking(&self) -> Option<Speaking> {
        let voice = lock(&self.voice);
        (voice.answering && voice.mine).then(|| voice.said.clone())
    }

    fn hush(&self) -> bool {
        let voice = lock(&self.voice);
        let mine = voice.answering && voice.mine;
        if mine {
            voice.cancel.cancel();
        }
        mine
    }

    fn mode(&self) -> Option<Mode> {
        Some(self.orders.autonomy.mode())
    }

    fn panel(&self) -> bool {
        self.orders.panel.is_shown()
    }

    fn shield(&self) -> bool {
        Shield::ours().state() == State::Up
    }

    fn at_sea(&self) -> usize {
        self.aboard.load(Ordering::SeqCst)
    }
}

impl Bridge for Helm {
    fn ground(&mut self, doubt: bool) -> Option<theseus_tui::Trouble> {
        let doubt = self.ctx.hurt.swap(false, Ordering::SeqCst) || doubt;
        let mut ground = self.ground.take()?;
        let seen = ground.look(doubt, || self.waits_for_git());
        let trouble = ground.trouble().cloned();
        self.ground = Some(ground);
        for said in seen.news {
            self.ctx.tell(Ok::<_, Wrong>(said));
        }
        if seen.back && self.ctx.setup.db.exists() {
            self.go_on_with_all(Cut::JustNow);
        }
        trouble
    }

    fn submit(&mut self, line: &str) -> Reply {
        let said = Said::parse(line);
        if said != Said::Dream(Some(DreamOrder::Now)) {
            self.heard();
        }
        let starts = matches!(
            said,
            Said::Words(_) | Said::Goal(_) | Said::SetGoal(_) | Said::Begin(_) | Said::Unknown(_)
        );
        // the mode and the panel are kept aboard, and looking needs no ledger
        let ready = starts
            || matches!(
                said,
                Said::New
                    | Said::Autonomy(_)
                    | Said::Panel(_)
                    | Said::Improve(None)
                    | Said::Language(_)
                    | Said::Shield(_)
                    | Said::Fonts(_)
            )
            || matches!(&said, Said::Crews(ask) if ask.only_reads());
        if !ready && !self.ctx.setup.db.exists() {
            return Err(Phrase::of(|l| l.helm.nothing_started));
        }
        if let Said::Words(words) | Said::Goal(words) | Said::SetGoal(words) = &said {
            self.fonts_read(words);
        }
        match said {
            Said::FirstGoal => Ok(self.ctx.go(Voyage::FirstGoal)),
            Said::Begin(goal) => self.begin(goal, None),
            Said::Words(words) => self.words(words),
            // a part has no card of its own to be started from
            Said::Decide(task, true) if self.ctx.is_part(task)? => self.start_parts(&[task]),
            Said::Decide(task, start) => {
                self.decide(task, start, false)?;
                Ok(match start {
                    true => self.ctx.parts_will_wait(task),
                    false => Phrase::default(),
                })
            }
            Said::Parts(parts) => self.start_parts(&parts),
            Said::Stop if self.hush() => Ok(Phrase::default()),
            Said::Stop if answered_elsewhere(&self.ctx.setup.db) => {
                Err(Phrase::of(|l| l.helm.answering_elsewhere))
            }
            Said::Stop => Err(self.nothing_to_hush()?),
            Said::Short(what) => Err(Phrase::with(|lang| what.said(lang))),
            Said::Tell(task, words) => self.ctx.tell_by_line(task, words, &[]),
            Said::New => match self.genesis() {
                // the talk so far is about a goal that is not agreed on: it goes with the talk
                Some(g) if g.is_open() => {
                    let said = self.first_goal(Event::StartedOver)?;
                    if self.talks() {
                        talk::open(&self.ctx.setup, &self.ctx.world).map_err(text)?;
                    }
                    Ok(said)
                }
                Some(g) if !g.is_over() => Err(Phrase::of(|l| l.helm.starting)),
                None if self.is_blank() && !self.talks() => Ok(Phrase::of(|l| l.helm.new_talk)),
                _ => talk::open(&self.ctx.setup, &self.ctx.world)
                    .map(|_| Phrase::default())
                    .map_err(|e| text(e).why),
            },
            Said::Back(to) => self.ctx.back(to),
            Said::Goal(goal) => self.task(goal),
            Said::Review(proposal, verb, words) => {
                let decided = self.ctx.scribe().decide(proposal, verb, words)?;
                Ok(self.ctx.carry_out(decided))
            }
            Said::SetGoal(words) => self.set_goal(words),
            Said::Step(step, id) => match self.ctx.moot(&said) {
                Some(why) => Err(why),
                None => Ok(self.ctx.write(Writing::Step(id.to_owned(), step), None)),
            },
            Said::Forget(id) => Ok(self.ctx.write(Writing::Forget(id.to_owned()), None)),
            Said::Dispatch => Ok(self.ctx.go(Voyage::Dispatch(Sender::Word))),
            Said::Seal(date) => {
                let day = self.ctx.day(date.map(str::to_owned))?;
                Ok(self.ctx.write(Writing::Seal(Some(day)), None))
            }
            Said::Dream(Some(order)) => self.dream(order),
            Said::Dream(None) => self.dream_status(),
            Said::Crews(ask) => self.crews(ask),
            Said::Autonomy(Some(mode)) => {
                let begins = mode == Mode::Yolo && self.mode() != Some(mode);
                let said = self.set_mode(mode, &format!("/autonomy {mode}"))?;
                Ok(if begins { yolo_begins() } else { said })
            }
            Said::Autonomy(None) => Ok(self.ctx.orders.autonomy.describe()),
            Said::Panel(Some(shown)) => Ok(self.ctx.orders.panel.show(shown)),
            Said::Panel(None) => Ok(self.ctx.orders.panel.describe()),
            Said::Shield(Some(on)) => shield::turn(on, &self.ctx.setup.db, line.trim()),
            Said::Shield(None) => Ok(shield::describe(&self.ctx.setup.db)),
            Said::Improve(Some(mode)) => improve::set_hull(&self.ctx.setup.db, mode),
            Said::Improve(None) => improve::status(&self.ctx.setup.db),
            Said::Language(Some(set)) => Ok(self.speech.set(set)),
            Said::Language(None) => Ok(self.speech.told()),
            Said::Fonts(ask) => self.fonts_said(ask),
            Said::Answer(petition, answer) => self.answer_petition(petition, answer),
            Said::Unknown(line) => Err(Phrase::of(|l| l.helm.not_a_command(&line))),
        }
    }

    fn commands(&self) -> &'static [Command] {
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

    fn adrift(&mut self) -> Option<Phrase> {
        self.elsewhere()
    }

    fn trouble(&mut self) -> Vec<(String, Phrase)> {
        // an empty World, or none, has no roles of its own
        let Ok(canon) = Canon::open(&self.ctx.world) else {
            return Vec::new();
        };
        let crew = Crew::load(Some(canon.bundle()));
        crew.problems().to_vec()
    }

    fn first_goal(&mut self, mut event: Event) -> Reply {
        self.heard();
        // only the sovereign's own events come from the bridge
        if matches!(
            event,
            Event::Tidied { .. } | Event::Launched { .. } | Event::Yielded
        ) {
            return Err(Phrase::of(|l| l.helm.not_for_bridge));
        }
        // before a question is asked, and again before anything is written
        if matches!(event, Event::Begun { .. } | Event::Agreed { .. }) {
            place::berth(&self.ctx.world)?;
        }
        if let Event::Begun { goal, project, .. } = &mut event {
            *project = Some(place::name(&self.ctx.world));
            self.fonts_read(goal);
        }
        // The questions need no model. The agreement sends a crew, so it waits for one.
        if matches!(event, Event::Agreed { .. }) {
            let (ctx, o) = (&self.ctx, &self.ctx.orders);
            theseus_crew::connected(&ctx.setup, &ctx.world, &o.role, o.model.as_deref())
                .map_err(text)?;
        }
        self.moor()?;
        let g = self.store()?.append(&event).map_err(text)?;
        if g.stage == Stage::Agreed {
            self.ctx.go(Voyage::FirstGoal);
        }
        Ok(Phrase::default())
    }

    fn say_with(&mut self, mut said: WithPictures) -> Reply {
        // a pasted id does not make a command talk, and `/always` is said without its slash
        if said.about.is_none() && said.pictures.is_empty() {
            match Said::parse(&said.words) {
                Said::Words(words) if words.len() < said.words.len() => {
                    said.words = words.to_owned();
                    for piece in &mut said.pasted {
                        *piece = piece.trim_start_matches('/').to_owned();
                    }
                }
                Said::Words(_) => {}
                Said::Tell(task, words) => {
                    self.heard();
                    let pasted = pasted_into(&said.words, words, &said.pasted);
                    return self.ctx.tell_by_line(task, words, &pasted);
                }
                _ => return self.submit(&said.words),
            }
        }
        self.fonts_read(&said.words);
        self.heard();
        // a crew at work is told in words only; Theseus gets the pictures
        if let Some(Ref::Task(work)) = said.about
            && said.pictures.is_empty()
            && self.ctx.ledger()?.takes_words(work).map_err(text)?
        {
            return self.ctx.tell_crew(work, &said.words, &said.pasted);
        }
        if self.genesis().is_some_and(|g| g.stage == Stage::Agreed) {
            return Err(Phrase::of(|l| l.helm.writing_down));
        }
        // with no model to answer yet, pasted words are a goal like typed ones
        let begins = self.is_blank() && self.genesis().is_none() && said.pictures.is_empty();
        if begins && !said.pasted.is_empty() && !self.can_answer() {
            return self.words(&said.words);
        }
        if let Some(why) = self.elsewhere() {
            return Err(why);
        }
        Helm::say_with(self, said)
    }

    fn eyes(&self) -> Option<Eyes> {
        self.who_sees()
    }

    fn discuss(&mut self, petition: PetitionId, words: &str) -> Reply {
        self.heard();
        self.say(words, Some(Ref::Petition(petition)))
    }

    fn decide(&mut self, offer: TaskId, start: bool, plans: bool) -> Reply {
        self.heard();
        let ctx = &self.ctx;
        if start {
            let model = ctx.orders.model.as_deref();
            let started = match plans {
                true => talk::start_with_plans(&ctx.setup, &ctx.world, offer, model),
                false => talk::start_offer(&ctx.setup, &ctx.world, offer, model),
            };
            started.map_err(text)?;
            self.ctx.go(Voyage::Offer(offer));
        } else {
            ctx.ledger()?.decide_offer(offer, false).map_err(text)?;
        }
        Ok(Phrase::default())
    }

    fn again(&mut self, work: TaskId, plans: bool) -> Reply {
        self.heard();
        Helm::again(self, work, plans)
    }

    fn plans(&self, offer: TaskId) -> bool {
        talk::plans(&self.ctx.setup, &self.ctx.world, offer).unwrap_or(false)
    }

    fn choose(&mut self, offer: OfferId, option: Option<usize>) -> Reply {
        acts::choose(self, offer, option)
    }

    fn moot(&self, line: &str) -> Option<Phrase> {
        match Said::parse(line) {
            Said::Fonts(ask) => self.fonts_moot(ask),
            Said::Language(Some(set)) => {
                let so = set == self.speech.setting();
                so.then(|| Phrase::of(|l| l.crews.so_already))
            }
            said => self.ctx.moot(&said),
        }
    }

    fn speaking(&self) -> Option<Speaking> {
        self.ctx.speaking()
    }

    fn live(&mut self, wake: Wake) -> Option<Arc<dyn Live>> {
        lock(&self.ctx.voice).wake = Some(wake);
        Some(Arc::new(self.ctx.clone()))
    }

    fn hush(&mut self) -> bool {
        self.ctx.hush()
    }

    fn trace(&mut self, target: &str) -> Option<Reply> {
        if let Some(id) = crate::pictures::target(target) {
            if !self.ctx.setup.db.exists() {
                return Some(Err(Phrase::of(|l| l.helm.nothing_said(&id))));
            }
            let ledger = self.ctx.ledger();
            let why = ledger.and_then(|l| crate::pictures::why(&l, id).map_err(text));
            return Some(why.map_err(Phrase::from));
        }
        let (plank, version) = crate::plank_target(target)?;
        let why = theseus_night::lineage(&self.ctx.setup.db, plank, version);
        Some(why.map_err(|e| text(e).into()))
    }

    fn answer_petition(&mut self, petition: PetitionId, answer: &str) -> Reply {
        self.heard();
        let mut engine = self.ctx.engine()?;
        let question = engine.ledger.petition(petition).map_err(text)?;
        let yes = (question.asks_verdict() || question.options.is_empty())
            .then(|| Verdict::said(answer).map(|(v, _)| v == Verdict::Approved))
            .flatten();
        let asked = question.execution;
        crate::answer(&mut engine, petition, answer).map_err(text)?;
        let next = resumption(&engine.ledger, asked)?;
        let gate = engine.ledger.dispatch_by_gate(asked).map_err(text)?;
        let work = match (&gate, engine.ledger.run_of(asked).map_err(text)?) {
            (Some(gate), _) => Some(gate.task),
            (None, Some(run)) => Some(engine.ledger.run(run).map_err(text)?.task),
            (None, None) => None,
        };
        let work = work.map(|task| words::named(&engine.ledger, task));
        drop(engine);
        // what the dispatcher sent out goes on once it has a seat
        let full = matches!(next, Voyage::Dispatch(_)) && self.ctx.full();
        self.ctx.go(next);
        let gate = gate.is_some();
        let comes = match work {
            Some(work) if gate && yes != Some(true) => {
                Phrase::with(|lang| lang.helm.not_start(&work.is(lang)))
            }
            Some(work) if full => Phrase::with(|lang| lang.helm.on_when_free(&work.is(lang))),
            Some(work) if gate => Phrase::with(|lang| lang.helm.starts_now(&work.is(lang))),
            Some(work) if yes == Some(false) => {
                Phrase::with(|lang| lang.helm.on_without(&work.is(lang)))
            }
            Some(work) => Phrase::with(|lang| lang.helm.goes_on(&work.is(lang))),
            None if yes == Some(false) => Phrase::of(|l| l.helm.leaves_it),
            None => Phrase::of(|l| l.helm.asked_goes_on),
        };
        Ok(match yes {
            Some(true) => Phrase::with(|lang| lang.helm.approved(&comes.is(lang))),
            Some(false) => Phrase::with(|lang| lang.helm.rejected(&comes.is(lang))),
            None => comes,
        })
    }

    fn discuss_proposal(&mut self, proposal: ProposalId, words: &str) -> Reply {
        self.heard();
        self.say(words, Some(Ref::Proposal(proposal)))
    }

    fn discuss_work(&mut self, work: TaskId, words: &str) -> Reply {
        self.heard();
        // to its crew while one can hear it, and to Theseus else (Words.tla `Takes`)
        match self.ctx.ledger()?.takes_words(work).map_err(text)? {
            true => self.ctx.tell_crew(work, words, &[]),
            false => self.say(words, Some(Ref::Task(work))),
        }
    }

    fn answer_left(&mut self) {
        let model = self.ctx.orders.model.as_deref();
        match talk::ready(&self.ctx.setup, &self.ctx.world, model) {
            Ok(_) => self.answer_waiting(),
            Err(e) => self.ctx.tell(Err(
                Wrong::from(e).with(|lang, why| lang.helm.cannot_answer_yet(&why))
            )),
        }
    }

    fn decide_proposal(&mut self, proposal: ProposalId, answer: &str) -> Reply {
        self.heard();
        let decided = self.ctx.scribe().answer(proposal, answer)?;
        Ok(self.ctx.carry_out(decided))
    }

    fn settle_rules(&mut self, picks: &[(Seen, RulePick)]) -> Reply {
        self.heard();
        let ledger = self.ctx.ledger()?;
        let ids = ledger.pick_rules(picks).map_err(text)?;
        let mut all = ledger.rule_picks().map_err(text)?;
        all.retain(|p| ids.contains(&p.id) && p.pick != RulePick::Leave);
        if !all.is_empty() {
            self.ctx.write(Writing::Pages(all), None);
        }
        Ok(Phrase::default())
    }

    fn request_correction(&mut self, entry: EntryId, note: &str) -> Reply {
        self.heard();
        self.correct(entry, note)?;
        Ok(Phrase::of(|l| l.helm.corrected))
    }

    fn news(&mut self) -> Vec<Reply> {
        // the user may have turned it on or off in another window, or in the file
        Shield::ours().settle_aside();
        let mut heard = std::mem::take(&mut *lock(&self.ctx.news));
        // the ledger has no word to take: why is said by itself, with what to do about it
        let of_it = |r: &Came| r.as_ref().is_err_and(|e| e.of_file);
        if heard.iter().any(of_it)
            && self
                .ground(true)
                .is_some_and(|t| theseus_tui::Trouble::keeps_nothing(&t))
        {
            heard.retain(|r| !of_it(r));
        }
        // Not while a crew is out that no harbor has counted: planks are swapped only ashore.
        let stands = |h: &Helm| h.ground.as_ref().is_none_or(|g| g.trouble().is_none());
        if self.unkept.is_some()
            && stands(self)
            && self.at_sea() == 0
            && self.ctx.setup.db.exists()
            && !self.is_blank()
            && let Some(ship) = self.unkept.take()
        {
            match Keeping::take(&ship, &mut self.ctx.setup) {
                Ok(keeping) => self.keeper = Some((ship, keeping)),
                Err(e) => {
                    // what gave way is said by itself, and this is tried again when it is back
                    self.ground(true);
                    match stands(self) {
                        true => {
                            heard.push(Err(e.with(|lang, why| lang.helm.cannot_dream(&why))));
                        }
                        false => self.unkept = Some(ship),
                    }
                }
            }
        }
        if let Some((_, Keeping::Here(kept))) = &self.keeper {
            heard.extend(kept.news().into_iter().map(|r| r.map_err(Wrong::from)));
            if !self.presence.away && self.presence.last.elapsed() >= AWAY {
                kept.handle.user_left();
                self.presence.away = true;
            }
        }
        self.ctx.send_held();
        heard.into_iter().map(|r| r.map_err(Phrase::from)).collect()
    }

    fn mode(&self) -> Option<Mode> {
        Live::mode(&self.ctx)
    }

    fn language(&self) -> Option<Setting> {
        Some(self.speech.setting())
    }

    fn speaks(&mut self, lang: Lang) {
        self.speech.spoken = lang;
        self.ctx.setup.speaks.set(lang);
    }

    fn panel(&self) -> bool {
        Live::panel(&self.ctx)
    }

    fn shield(&self) -> bool {
        Live::shield(&self.ctx)
    }

    fn set_mode(&mut self, mode: Mode, how: &str) -> Reply {
        self.heard();
        let orders = &self.ctx.orders;
        let said = orders.autonomy.set(&self.ctx.setup.db, mode, how.into())?;
        self.ctx.yolo_begins();
        self.ctx.promises_hold(mode);
        Ok(said)
    }

    fn yolo(&self) -> Option<ActOption> {
        theseus_host::bridge::card("autonomy.yolo")
    }

    fn refused(&self) -> BTreeMap<TaskId, Phrase> {
        let mut why = lock(&self.ctx.refused).clone();
        for task in lock(&self.ctx.queued).iter() {
            why.insert(*task, Phrase::of(|l| l.helm.when_crew_back));
        }
        why
    }

    fn queued(&self) -> BTreeSet<TaskId> {
        lock(&self.ctx.queued).clone()
    }

    fn dreaming(&self) -> Option<bool> {
        let Some((_, Keeping::Here(kept))) = &self.keeper else {
            return None;
        };
        Some(kept.handle.clock().vars.mode == theseus_dream::spec::Mode::Dreaming)
    }

    fn at_sea(&self) -> usize {
        self.ctx.at_sea()
    }

    fn fonts(&mut self) -> Option<theseus_tui::Fonts> {
        self.fonts.as_ref()?.line()
    }

    fn pick_fonts(&mut self, yes: bool) -> Reply {
        self.fonts_picked(yes)
    }

    fn roster(&mut self) -> Option<Arc<Roster>> {
        self.desk.roster()
    }

    fn heard(&mut self) -> Vec<(Job, Heard)> {
        let heard = self.desk.heard();
        let done = |(_, h): &(Job, Heard)| {
            matches!(h, Heard::SignInEnded(Ok(())) | Heard::KeyStored(Ok(())))
        };
        if heard.iter().any(done) {
            self.connected();
        }
        heard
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
        let said = self.desk.set_alias(alias, model)?;
        self.connected();
        if alias == "deep" && matches!(self.keeper, Some((_, Keeping::Here(_)))) {
            // The keeper chose what it thinks with when it started.
            return Ok(Phrase::with(|lang| {
                lang.helm.deep_from_next(&said.is(lang))
            }));
        }
        Ok(said)
    }
}

#[cfg(test)]
mod tests {
    mod anew;
    mod crews;
    mod fonts;
    mod ground;
    mod language;
    mod limits;
    mod parts;
    mod pictures;
    mod port;
    mod rules;
    mod shield;
    mod walk;
    mod words;

    use std::process::Command;
    use std::time::{Duration, Instant};

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::KeyCode;
    use serde_json::json;
    use theseus_ai::Keyring;
    use theseus_host::ledger::{CAPTAIN, DispatchDecision, Ref, Status, TaskStatus, VERDICTS};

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
            panel: Panel::new(true),
        };
        let home = dir.display().to_string();
        let keyring = Keyring::with_env(move |name| (name == "HOME").then(|| home.clone()));
        let connector = Connector::with(Some(catalog), keyring);
        Helm::new(setup, &dir.join("world"), sink, orders, connector)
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
            said.en()
                .contains(".theseus/config.toml asks me to start in yolo mode. I did not"),
            "{said:?}"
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
            heard.retain(|n| n.as_ref() != Ok(&Phrase::default()));
            if !heard.is_empty() {
                assert_eq!(heard.len(), 1, "{heard:?}");
                return heard.remove(0);
            }
            assert!(Instant::now() < deadline, "no news in 60s");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// The work the conversation says was started, and how it says it ended.
    fn work(db: &Path) -> Vec<(String, TaskStatus)> {
        let l = Ledger::open(db).unwrap();
        let talk = l.talk(l.conversation().unwrap().unwrap()).unwrap();
        let ended = |task| {
            let end = talk
                .iter()
                .find(|t| t.kind == TalkKind::Ended && t.offer == Some(task));
            end.and_then(|t| t.text.as_deref()?.parse().ok())
        };
        talk.iter()
            .filter(|t| t.kind == TalkKind::Started)
            .map(|t| {
                let task = l.task(t.offer.unwrap()).unwrap();
                (task.title, ended(task.id).expect("its end is told"))
            })
            .collect()
    }

    fn ledger(dir: &Path) -> Ledger {
        Ledger::open(&dir.join("ledger.db")).unwrap()
    }

    /// The views know by their beginning the scripts that wrote down what was decided.
    fn all_are_records(l: &Ledger) {
        let all = (1..).map_while(|n| l.execution(ExecutionId(n)).ok());
        let own: Vec<_> = all.filter(|e| e.role == OPERATOR).collect();
        assert!(!own.is_empty());
        for e in own {
            let known = theseus_tui::RECORDS.iter().any(|r| e.code.starts_with(r));
            assert!(known, "{}", e.code);
        }
    }

    #[test]
    fn another_talks_result_is_not_a_reply_here() {
        let dir = world(&[]);
        let d = dir.path();
        let model = turns(
            d,
            "crew.json",
            json!([{ "run": ["await petition.ask({ question: 'Check homepage?' }); report({ status: 'done', summary: 'The ship is visible.' });"] }]),
        );
        let mut helm = helm(d, Some(model), Mode::Pilot);
        helm.submit("/task Check homepage").unwrap();
        quiet(&helm);
        let l = ledger(d);
        let source = l.conversation().unwrap().unwrap();
        helm.submit("/new").unwrap();
        let here = l.conversation().unwrap().unwrap();
        l.say(here, "What is the project philosophy?", None)
            .unwrap();
        assert_eq!(l.open_petitions().unwrap().len(), 1);
        helm.submit("/answer petition/1 yes").unwrap();
        quiet(&helm);
        let news = helm.news();
        assert!(
            news.iter().all(|n| n.as_ref().is_ok_and(Phrase::is_empty)),
            "{news:?}"
        );
        assert_eq!(l.talk(here).unwrap().len(), 1);
        helm.submit(&format!("/back {source}")).unwrap();
        assert_eq!(l.conversation().unwrap(), Some(source));
        assert_eq!(
            l.talk(source).unwrap().last().unwrap().kind,
            TalkKind::Ended
        );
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

        assert_eq!(helm.submit("/task Sort the notes").unwrap().en(), "");
        // its question is on the screen: nothing more is said
        quiet(&helm);
        assert!(
            helm.news()
                .iter()
                .all(|n| n.as_ref() == Ok(&Phrase::default()))
        );
        assert_eq!(ledger(d).open_petitions().unwrap().len(), 1);

        // the command is the same answer as the one picked on the card
        let said = helm.submit("/answer petition/1 yes").unwrap();
        assert_eq!(said.en(), "“Sort the notes” goes on.");
        quiet(&helm);
        let l = ledger(d);
        assert_eq!(l.task(TaskId(2)).unwrap().status, TaskStatus::Done);
        // its start and its end are in the conversation, for whoever opens it later
        let talk = l.talk(l.conversation().unwrap().unwrap()).unwrap();
        let told: Vec<_> = talk.iter().map(|t| (t.kind, t.offer)).collect();
        assert_eq!(
            told,
            [
                (TalkKind::Started, Some(TaskId(2))),
                (TalkKind::Ended, Some(TaskId(2)))
            ]
        );
        let more = helm.news();
        assert!(
            more.iter().all(|n| n.as_ref() == Ok(&Phrase::default())),
            "told once: {more:?}"
        );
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
        for command in [
            "/dispatch",
            "/genesis",
            "/dream",
            "/dream now",
            "/log seal 2026-01-01",
        ] {
            assert!(helm.submit(command).is_err(), "{command}");
        }
        assert!(helm.submit("/launch the boats").is_err());
        assert!(helm.submit("/new").unwrap().en().contains("first goal"));
        // the mode can be looked at and set, and is written down with the first goal
        helm.set_mode(Mode::Yolo, "Shift+Tab").unwrap();
        assert!(
            helm.submit("/autonomy")
                .unwrap()
                .en()
                .contains("in yolo mode")
        );
        assert_eq!(status(d), untouched);
        assert!(!d.join(".theseus").exists() && !d.join("world").exists());

        talk_over(&mut helm);
        let l = Ledger::open(&helm.ctx.setup.db).unwrap();
        assert_eq!(l.mode_changes().unwrap().len(), 1);
        // yolo does not agree to the card, and /new drops it: nothing but the record is left
        assert_eq!(helm.genesis().unwrap().stage, Stage::Card);
        assert_eq!(helm.submit("/new").unwrap().en(), "");
        assert!(helm.genesis().is_none() && !d.join("world").exists());
        talk_over(&mut helm);
        assert!(
            helm.first_goal(Event::Agreed { card: 1 }).is_err(),
            "the card before"
        );
        assert!(!d.join("world").exists(), "not before the agreement");
        assert_eq!(
            status(d),
            format!("{untouched}!! .theseus/\n")
                .replace("!! mocks/\n!! .theseus/\n", "!! .theseus/\n!! mocks/\n")
        );
        assert!(helm.news().is_empty() && helm.keeper.is_none());
        helm.first_goal(Event::Agreed { card: 2 }).unwrap();
        // with a World there is something to keep
        let deadline = Instant::now() + Duration::from_secs(30);
        while helm.keeper.is_none() {
            assert!(Instant::now() < deadline, "nobody keeps the ship");
            assert!(helm.news().iter().all(Result::is_ok));
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            helm.submit("/dream")
                .unwrap()
                .en()
                .starts_with("Dreaming is on")
        );
        assert_eq!(
            work(&helm.ctx.setup.db),
            [("Build a booking app".into(), TaskStatus::Done)]
        );
        assert!(d.join("world/world.md").exists());
    }

    /// GenesisTalk.tla on the bridge: a real answer before there is a World, a goal that comes
    /// from the talk by a pick, and one conversation before and after.
    #[test]
    fn a_project_without_a_world_is_talked_about_and_the_talk_goes_on() {
        // the crew of the agreed goal is served the same turns from the top, and may write: what is
        // tried here has to do nothing there
        let (dir, mut helm) = project(json!([
            { "run": ["const no = [];\nfor (const f of [() => thread.propose({}), () => fs.write('/dev/null/x', 'y'), () => sh('true')]) { try { await f(); } catch (e) { no.push(e.name); } }\nreturn no.join();"] },
            { "text": "By the ending." },
            { "text": "I can.", "run": ["return await bridge.offer({ do: 'goal.first', with: 'It has a dry run' });"] },
            { "text": "Pick it below." },
            { "text": "Whoever it has to please first." },
            { "text": "We added a dry run." },
        ]));
        let d = dir.path();
        let untouched = status(d);
        // without a model it is as it was, and nothing is written
        let model = helm.ctx.orders.model.take();
        assert!(
            helm.submit("Where is it?")
                .unwrap()
                .en()
                .contains("Tell me")
        );
        assert!(!d.join(".theseus").exists());
        helm.ctx.orders.model = model;

        assert_eq!(helm.submit("Where is it decided?").unwrap().en(), "");
        quiet(&helm);
        assert_eq!(helm.news(), []);
        let l = Ledger::open(&helm.ctx.setup.db).unwrap();
        let talk = l.conversation().unwrap().unwrap();
        let answers = || -> Vec<String> {
            let said = l.talk(talk).unwrap().into_iter();
            let said = said.filter(|m| m.kind == TalkKind::Said);
            said.map(|m| talk::answer(&l, &m).unwrap()).collect()
        };
        assert_eq!(answers(), ["By the ending."]);
        // the script had what reads, and nothing that proposes work
        let first = l.runs_of(talk).unwrap()[0].clone();
        let seen = serde_json::to_string(
            &l.session(first.id)
                .unwrap()
                .iter()
                .map(|e| &e.body)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(seen.contains("NotGranted,NotGranted,NotGranted"), "{seen}");
        assert!(seen.contains("there is no goal yet"), "{seen}");
        // git sees nothing of it, and there is still no World and no goal
        let seen = status(d).replace("!! .theseus/\n", "");
        assert_eq!(seen, untouched);
        assert!(!d.join("world").exists() && helm.genesis().is_none());

        // "do that" is talk, and the answer puts the goal on a card
        assert_eq!(helm.submit("Do that").unwrap().en(), "");
        quiet(&helm);
        assert!(helm.genesis().is_none(), "words begin nothing");
        let card = l.act_offers(talk).unwrap().pop().unwrap();
        assert_eq!(card.options[0].line, "/genesis It has a dry run");
        assert_eq!(helm.moot(&card.options[0].line), None);
        helm.choose(card.id, Some(0)).unwrap();
        let g = helm.genesis().unwrap();
        assert_eq!((&*g.goal, g.offer), ("It has a dry run", Some(card.id.0)));
        assert!(helm.moot(&card.options[0].line).is_some());

        // a question back is answered, and knows what is open
        let asks = |words: &str| WithPictures {
            words: words.into(),
            ..WithPictures::default()
        };
        helm.say_with(asks("What do you mean, who?")).unwrap();
        quiet(&helm);
        assert_eq!(
            helm.genesis().unwrap().asking(),
            Some(theseus_genesis::Line::Who)
        );
        let run = l.runs_of(talk).unwrap().pop().unwrap();
        let seen = l.session(run.id).unwrap()[0].body.to_string();
        assert!(
            seen.contains("is being settled") && seen.contains("Who is it for?"),
            "{seen}"
        );

        for question in theseus_genesis::Line::QUESTIONS {
            helm.first_goal(Event::Answered {
                question,
                text: None,
            })
            .unwrap();
        }
        assert!(!d.join("world").exists());
        helm.first_goal(Event::Agreed { card: 1 }).unwrap();
        quiet(&helm);
        // the work belongs to the talk it came from, which goes on with all that was said
        let task = helm.genesis().unwrap().task.unwrap();
        assert_eq!(l.task(TaskId(task)).unwrap().parent, Some(talk));
        assert_eq!(helm.submit("What did we do").unwrap().en(), "");
        quiet(&helm);
        assert_eq!(l.conversation().unwrap(), Some(talk));
        assert_eq!(answers().last().unwrap(), "We added a dry run.");
        assert!(!helm.is_blank());
    }

    /// Somebody else's `world/`: a goal is refused before its questions, or its pages go beside.
    #[test]
    fn a_goal_never_goes_among_somebody_else_s_files() {
        let (dir, mut helm) =
            project(json!([{ "run": ["report({ status: 'done', summary: 'built' });"] }]));
        let d = dir.path();
        write(d, "world/map.txt", "x");
        git(d, &["add", "world/map.txt"]);
        let filled = helm.submit("/genesis Tidy up").unwrap_err();
        assert!(
            filled.en().contains("goes into theseus-world/"),
            "{filled:?}"
        );
        assert!(helm.genesis().is_none());

        write(d, "world/world.md", "# The realm of Zed\n");
        // both names are taken: no question is asked, and an offered goal has no button
        write(d, "theseus-world/a.txt", "x");
        helm.ctx.world = d.join("theseus-world");
        let taken = helm.submit("/genesis Tidy up").unwrap_err();
        assert!(taken.en().contains("each holds other files"), "{taken:?}");
        assert!(helm.genesis().is_none());
        assert_eq!(helm.moot("/genesis Tidy up"), Some(taken));

        // the second name is free: the pages go there, and nobody's files into their commits
        std::fs::remove_dir_all(d.join("theseus-world")).unwrap();
        helm.submit("/genesis Tidy up").unwrap();
        for question in theseus_genesis::Line::QUESTIONS {
            helm.first_goal(Event::Answered {
                question,
                text: None,
            })
            .unwrap();
        }
        // taken after all, while the questions were open: nothing is written, the card stays
        write(d, "theseus-world/a.txt", "x");
        assert!(helm.first_goal(Event::Agreed { card: 1 }).is_err());
        assert_eq!(helm.genesis().unwrap().stage, Stage::Card);
        std::fs::remove_dir_all(d.join("theseus-world")).unwrap();
        helm.first_goal(Event::Agreed { card: 1 }).unwrap();
        quiet(&helm);
        assert_eq!(helm.genesis().unwrap().stage, Stage::Launched);
        assert!(d.join("theseus-world/world.md").is_file());
        assert_eq!(
            std::fs::read_to_string(d.join("world/world.md")).unwrap(),
            "# The realm of Zed\n"
        );
        let left = status(d);
        assert!(
            left.contains("A  world/map.txt") && left.contains("?? world/world.md"),
            "{left}"
        );
        // the ledger knows where it is from now on, whatever happens to the page
        let kept = |at: &str| place::kept(&helm.ctx.setup.db, &d.join(at));
        assert_eq!(kept("").as_deref(), Some("theseus-world"));
    }

    /// What a process that died left unanswered is answered once, also before there is a World.
    #[test]
    fn talk_that_was_cut_off_before_there_is_a_world_goes_on_once() {
        let (_dir, helm) = project(json!([{ "text": "By the ending." }, { "text": "Twice." }]));
        helm.moor().unwrap();
        let l = Ledger::open(&helm.ctx.setup.db).unwrap();
        let talk = talk::conversation(&helm.ctx.setup, &helm.ctx.world).unwrap();
        l.say(talk, "Where is it decided?", None).unwrap();
        // the bridge opens again, and once more
        let helm = helm.take_up();
        quiet(&helm);
        let helm = helm.take_up();
        quiet(&helm);
        assert_eq!(l.runs_of(talk).unwrap().len(), 1);
        let said = l.talk(talk).unwrap()[0].clone();
        assert_eq!(talk::answer(&l, &said).unwrap(), "By the ending.");
        assert!(helm.is_blank());
    }

    /// Talk that is closed before there is a goal gives way to a new one, and stays on record.
    #[test]
    fn a_new_talk_is_opened_before_there_is_a_goal() {
        let (_dir, mut helm) = project(json!([{ "text": "Hello." }, { "text": "Again." }]));
        helm.submit("Anyone there?").unwrap();
        quiet(&helm);
        let l = Ledger::open(&helm.ctx.setup.db).unwrap();
        let first = l.conversation().unwrap().unwrap();
        assert_eq!(helm.submit("/new").unwrap().en(), "");
        let second = l.conversation().unwrap().unwrap();
        assert_ne!(first, second);
        // a goal that is not agreed on goes with its talk
        helm.submit("And now?").unwrap();
        quiet(&helm);
        helm.submit("/genesis Tidy up").unwrap();
        helm.submit("/new").unwrap();
        assert!(helm.genesis().is_none());
        assert_ne!(l.conversation().unwrap(), Some(second));
        assert_eq!(helm.submit("/back").unwrap().en(), "");
        assert_eq!(l.conversation().unwrap(), Some(second));
    }

    #[test]
    fn a_branch_without_the_world_is_told_where_it_is_and_asked_nothing() {
        let (dir, mut helm) =
            project(json!([{ "run": ["report({ status: 'done', summary: 'built' });"] }]));
        let d = dir.path();
        git(d, &["checkout", "--quiet", "-b", "feat"]);
        talk_over(&mut helm);
        helm.first_goal(Event::Agreed { card: 1 }).unwrap();
        quiet(&helm);
        assert!(helm.adrift().is_none());

        std::fs::rename(d.join("world"), d.join("mocks/world")).unwrap();
        assert!(
            helm.submit("Go on")
                .unwrap_err()
                .en()
                .contains("Restore it from git")
        );
        std::fs::rename(d.join("mocks/world"), d.join("world")).unwrap();

        git(d, &["checkout", "--quiet", "main"]);
        assert!(helm.adrift().unwrap().en().contains("on branch feat."));
        for line in ["Build something else", "/task Build something else"] {
            assert!(
                helm.submit(line).unwrap_err().en().contains("feat"),
                "{line}"
            );
        }
        assert_eq!(helm.genesis().unwrap().stage, Stage::Launched);
        // someone new to the project, with no ledger of their own
        std::fs::remove_dir_all(d.join(".theseus")).unwrap();
        helm.genesis = None;
        assert!(
            helm.submit("Build something")
                .unwrap_err()
                .en()
                .contains("feat")
        );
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
        assert_eq!(helm.submit("Build a booking app").unwrap().en(), "");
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
        assert!(helm.genesis().is_none() && helm.adrift().is_none());
        talk_over(&mut helm);
        // nothing is written and nothing sails before the agreement, whatever else is said
        assert!(helm.submit("Do it now").is_err());
        assert!(helm.submit("/genesis").is_ok());
        assert!(
            news(&mut helm)
                .unwrap_err()
                .en()
                .contains("waits for you to agree")
        );
        assert!(helm.first_goal(Event::Launched { task: 1 }).is_err());
        assert!(helm.first_goal(Event::Agreed { card: 2 }).is_err());
        let page = || std::fs::read_to_string(d.join("world/world.md")).unwrap();
        assert_eq!(page(), theseus_genesis::STARTER);
        assert!(ledger(d).tasks(TaskStatus::Active).unwrap().is_empty());

        helm.first_goal(Event::Agreed { card: 1 }).unwrap();
        quiet(&helm);
        assert_eq!(helm.genesis().unwrap().stage, Stage::Launched);
        assert!(page().contains("vision: \"No phone calls during a haircut\""));
        let task = ledger(d).task(TaskId(2)).unwrap();
        assert_eq!(task.serves, theseus_genesis::FIRST_GOAL);
        assert_eq!(task.status, TaskStatus::Done);
        // it is over: it does not sail again, and `/task` is a goal like any other
        assert!(!helm.ctx.first_goal_waits().unwrap());
        helm.submit("/genesis").unwrap();
        assert!(news(&mut helm).is_err());
        assert_eq!(helm.submit("/task Add a calendar").unwrap().en(), "");
        quiet(&helm);
        // both are told in the conversation
        let all = work(&d.join("ledger.db"));
        assert_eq!(all.len(), 2);
        assert_eq!(all[1], ("Add a calendar".into(), TaskStatus::Done));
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
        assert!(stopped.en().contains("/genesis tries again"), "{stopped:?}");
        assert_eq!(first.genesis().unwrap().stage, Stage::Launched);

        let model = turns(
            d,
            "crew.json",
            json!([{ "run": ["report({ status: 'done', summary: 'built' });"] }]),
        );
        let mut second = helm(d, Some(model), Mode::Pilot).take_up();
        quiet(&second);
        assert_eq!(
            second.news(),
            [Ok(Phrase::default())],
            "one voyage, told once"
        );
        let all = work(&d.join("ledger.db"));
        assert_eq!(all, [("Build a booking app".into(), TaskStatus::Done)]);
        assert_eq!(ledger(d).runs_of(TaskId(2)).unwrap().len(), 1);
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
        assert_eq!(helm.submit("hello").unwrap().en(), "");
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
        helm.decide(offer.id, false, false).unwrap();
        assert_eq!(l.task(offer.id).unwrap().status, TaskStatus::Proposed);
        assert!(l.runs_of(offer.id).unwrap().is_empty());

        helm.submit(&format!("/start {}", offer.id)).unwrap();
        quiet(&helm);
        assert_eq!(l.task(offer.id).unwrap().status, TaskStatus::Done);
        assert!(helm.decide(offer.id, true, false).is_err(), "started once");
        // the conversation shows it, so the engine does not say it a second time
        assert!(helm.news().iter().all(|n| n == &Ok(Phrase::default())));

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

    /// Theseus is shown the change it is asked about, line by line, and cannot decide it.
    #[test]
    fn a_change_is_talked_over_and_stays_open() {
        let dir = world(&[("theseus", &plays("voice.json"))]);
        let d = dir.path();
        turns(
            d,
            "voice.json",
            json!([{ "text": "It adds a goal about pears." }, { "text": "One change waits." }]),
        );
        let mut helm = helm(d, None, Mode::Pilot);
        let mut engine = helm.ctx.engine().unwrap();
        engine.grant = Grant::only(["canon.propose"]);
        let code = "return await canon.propose({op: 'create', id: 'goals/pears.md', text: '---\\ntype: Goal\\ntitle: Pears\\nstatus: draft\\ntheseus:\\n  horizon: epoch\\n  relations:\\n    - {rel: serves, to: ../world.md}\\n---\\n\\nKeep pears.\\n'}, 'pears spoil');";
        let launch = Launch {
            code: code.into(),
            origin: Origin::Waking,
            role: "scout".into(),
            model: None,
            run_id: None,
        };
        let id = engine.start(launch).unwrap();
        engine.run(id).unwrap();

        let pears = ProposalId(1);
        helm.discuss_proposal(pears, "Do we need it?").unwrap();
        quiet(&helm);
        helm.submit("What else waits?").unwrap();
        quiet(&helm);
        let l = ledger(d);
        assert!(l.proposal(pears).unwrap().waits());
        let talk = l.conversation().unwrap().unwrap();
        assert_eq!(l.talk(talk).unwrap()[0].about, Some(Ref::Proposal(pears)));
        let runs = l.runs_of(talk).unwrap();
        let shown = |n: usize| l.session(runs[n].id).unwrap()[0].body.to_string();
        for part in [
            "talking over proposal/1, to create goals/pears.md",
            "because: \\\"pears spoil\\\"",
            "+ Keep pears.",
            "stays open until they approve or reject it",
            "Do we need it?",
        ] {
            assert!(shown(0).contains(part), "{part}: {}", shown(0));
        }
        assert!(shown(1).contains("proposal/1 waits for the sovereign"));
        assert!(!shown(1).contains("+ Keep pears."), "shown once");
    }

    /// Theseus knows which piece of work is talked about, what was agreed about it and what its crew
    /// did, and that the crew is not told.
    #[test]
    fn work_is_talked_about_with_the_work_in_view() {
        let dir = world(&[
            ("theseus", &plays("voice.json")),
            ("crew", &plays("crew.json")),
        ]);
        let d = dir.path();
        turns(
            d,
            "voice.json",
            json!([{ "text": "It is done: say so and I offer it anew." }]),
        );
        turns(
            d,
            "crew.json",
            json!([{ "text": "I sort them.", "run": ["report({ status: 'done', summary: 'All notes are sorted.', evidence: ['exec/1'] });"] }]),
        );
        let mut helm = helm(d, None, Mode::Pilot);
        helm.submit("/task Sort the notes").unwrap();
        quiet(&helm);
        let l = ledger(d);
        let work = l
            .tasks(TaskStatus::Done)
            .unwrap()
            .into_iter()
            .find(|t| t.title == "Sort the notes");
        let work = work.expect("it was done").id;
        helm.discuss_work(work, "Leave out the old ones").unwrap();
        quiet(&helm);
        let talk = l.conversation().unwrap().unwrap();
        let said = l.talk(talk).unwrap();
        let said = said
            .iter()
            .rfind(|t| t.text.as_deref() == Some("Leave out the old ones"));
        assert_eq!(said.unwrap().about, Some(Ref::Task(work)));
        let run = l.runs_of(talk).unwrap().pop().unwrap();
        let shown = l.session(run.id).unwrap()[0].body.to_string();
        for part in [
            &format!("They have {work} \\\"Sort the notes\\\" open and talk about it"),
            "All notes are sorted.",
            "Leave out the old ones",
        ] {
            assert!(shown.contains(part), "{part}: {shown}");
        }
        assert!(
            !shown.contains("Its crew hears nothing"),
            "it is over: {shown}"
        );
    }

    /// A goal cut off before it was proposed is still the sovereign's word: only the scribe goes on
    /// with it, in their name, and not while somebody else is at it.
    #[test]
    fn a_goal_cut_off_is_finished_in_the_sovereigns_name_and_only_once() {
        let dir = world(&[]);
        let d = dir.path();
        let mut first = helm(d, None, Mode::Pilot);
        first.submit("/goal Keep pears").unwrap();
        news(&mut first).unwrap();
        let l = ledger(d);
        let done = l.execution(l.proposal(ProposalId(1)).unwrap().execution);
        let engine = first.ctx.engine().unwrap();
        let cut = Launch {
            code: done
                .unwrap()
                .code
                .replace("Keep pears", "Keep plums")
                .replace("keep-pears", "keep-plums"),
            origin: Origin::Waking,
            role: OPERATOR.into(),
            model: None,
            run_id: None,
        };
        let id = engine.start(cut).unwrap();
        drop(engine);
        let db = d.join("ledger.db");
        let left = crate::resume::Left::read(&first.ctx.setup, &l).unwrap();
        assert!(!left.scripts.contains(&id), "nobody else takes it up");

        let page = d.join("world/goals/keep-plums.md");
        let hold = theseus_host::ledger::Hold::execution(&db, id).unwrap();
        quiet(&helm(d, None, Mode::Pilot).take_up());
        assert!(!page.exists(), "somebody is at it");
        drop(hold);
        for _ in 0..2 {
            quiet(&helm(d, None, Mode::Pilot).take_up());
            assert!(page.exists());
        }
        let all = l.proposals().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].author, theseus_host::ledger::ProposalAuthor::Human);
        assert!(!all[1].waits() && !all[1].unfinished());
    }

    /// "What changes are waiting?": Theseus opens them and offers no decision, and yolo makes none.
    /// The sovereign's own is a commit.
    #[test]
    fn theseus_opens_a_change_and_no_mode_decides_it() {
        let dir = world(&[("theseus", &plays("voice.json"))]);
        let d = dir.path();
        turns(
            d,
            "voice.json",
            json!([
                { "run": ["return await bridge.offer({ do: 'open.proposals' });"] }, { "text": "One waits." },
                { "run": ["const no: string[] = [];\nfor (const a of [{ do: 'approve', with: 'proposal/1' }, { do: 'open.proposal', with: 'proposal/9' }, { do: 'open.proposal', with: 'proposal/2' }]) { try { await bridge.offer(a as Action); } catch (e: any) { no.push(e.message); } }\nawait bridge.offer({ do: 'open.proposal', with: 'proposal/1' });\nreturn no;"] }, { "text": "Here it is." },
                { "run": ["return await bridge.offer({ do: 'goal', with: 'Count every pear' });"] }, { "text": "Pick it." },
            ]),
        );
        let mut helm = helm(d, None, Mode::Yolo);
        let mut engine = helm.ctx.engine().unwrap();
        engine.grant = Grant::only(["canon.propose"]);
        let new = |name: &str| {
            format!(
                "return await canon.propose({{op: 'create', id: 'notes/{name}.md', text: '---\\ntype: Note\\ntitle: {name}\\nstatus: draft\\n---\\n\\nx\\n'}}, 'because');"
            )
        };
        for name in ["pears", "plums"] {
            let launch = Launch {
                code: new(name),
                origin: Origin::Waking,
                role: "scout".into(),
                model: None,
                run_id: None,
            };
            let id = engine.start(launch).unwrap();
            engine.run(id).unwrap();
        }
        helm.submit("/reject proposal/2").unwrap();
        helm.submit("what changes are waiting?").unwrap();
        quiet(&helm);
        let l = ledger(d);
        let shown = card(&l);
        assert!(shown.look && shown.options[0].line == "/proposals");
        helm.submit("approve it").unwrap();
        quiet(&helm);
        let one = card(&l).options[0].clone();
        assert_eq!(one.line, "/proposals proposal/1");
        assert_eq!(
            one.says.en(),
            "The change to “pears”, to read and decide on"
        );
        let talk = l.conversation().unwrap().unwrap();
        let run = l.runs_of(talk).unwrap()[1].id;
        let transcript = l.session(run).unwrap();
        let told: String = transcript.iter().map(|e| e.body.to_string()).collect();
        for part in [
            "is not something the bridge can do",
            "no proposal/9",
            "proposal/2 is decided already",
        ] {
            assert!(told.contains(part), "{part}: {told}");
        }

        // longer than yolo waits before it sends work out
        thread::sleep(Duration::from_millis(2500));
        quiet(&helm);
        assert!(
            l.proposal(ProposalId(1)).unwrap().waits(),
            "yolo approves nothing"
        );
        assert!(!d.join("world/notes/pears.md").exists());
        helm.decide_proposal(ProposalId(1), "approve").unwrap();
        let said = news(&mut helm).unwrap();
        assert!(said.en().ends_with("is in the World"), "{said:?}");
        assert!(d.join("world/notes/pears.md").exists());

        // a goal is set by the pick on its card, and not before, in yolo too
        helm.submit("make counting a goal").unwrap();
        quiet(&helm);
        let goal = card(&l);
        assert_eq!(
            goal.options[0].says.en(),
            "Make “Count every pear” a goal of the project"
        );
        let page = d.join("world/goals/count-every-pear.md");
        assert!(!page.exists());
        helm.choose(goal.id, Some(0)).unwrap();
        quiet(&helm);
        assert!(page.exists());
        assert!(card(&l).choice.unwrap().came.unwrap().is_ok());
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
        assert!(said.en().starts_with("yolo · "), "{said:?}");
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
        quiet(&helm);
        let l = ledger(d);
        let survey = TaskId(3);
        helm.set_mode(Mode::Yolo, "Shift+Tab").unwrap();
        helm.set_mode(Mode::Ask, "Shift+Tab").unwrap();
        thread::sleep(Duration::from_millis(2500));
        quiet(&helm);
        assert_eq!(l.dispatches(survey).unwrap(), []);

        helm.set_mode(Mode::Yolo, "Shift+Tab").unwrap();
        let sent = news(&mut helm).unwrap();
        assert!(sent.en().starts_with("yolo: Sending crews"), "{sent:?}");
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
            shown.en().contains("wait for your approval once they pass"),
            "{shown:?}"
        );
        assert!(
            helm.submit("/autonomy")
                .unwrap()
                .en()
                .contains("in yolo mode")
        );
        assert!(!db.exists(), "looking creates no ledger");
        assert!(
            helm.submit("/improve hull auto").is_err(),
            "nothing to set it in"
        );
        drop(ledger(d));
        helm.submit("/improve hull auto").unwrap();
        let shown = helm.submit("/improve").unwrap();
        assert!(
            shown
                .en()
                .contains("apply by themselves once they pass. /improve hull"),
            "{shown:?}"
        );
        helm.submit("/improve hull sovereign").unwrap();
        let store = theseus_improve::Store::open(&db).unwrap();
        assert_eq!(store.hull_mode().unwrap(), HullMode::Sovereign);
        assert!(helm.submit("/improve hull always").is_err());
        assert!(helm.submit("/autonomy wild").is_err());
    }

    /// The card offered in answer to the last message.
    fn card(l: &Ledger) -> theseus_host::ledger::ActOffer {
        let talk = l.conversation().unwrap().unwrap();
        l.act_offers(talk).unwrap().pop().unwrap()
    }

    #[test]
    fn what_theseus_offers_to_do_waits_for_a_pick_and_its_end_is_on_record() {
        let offer = |what: &str| json!({ "text": "Pick it if you want it.", "run": [format!("return await bridge.offer({what});")] });
        let dir = world(&[("theseus", &plays("voice.json"))]);
        let d = dir.path();
        turns(
            d,
            "voice.json",
            json!([
                offer("{ do: 'dream.off' }"), { "text": "It is on the card." },
                { "run": ["const no: string[] = [];\nfor (const a of [{ do: 'rm -rf' }, { do: 'dream.off', with: 'x' }, { do: 'why', with: 'exec/99' }, { do: 'start', with: 'task/1' }, []]) { try { await bridge.offer(a as Action); } catch (e: any) { no.push(e.message); } }\nreturn no;"] }, { "text": "I cannot." },
                offer("[{ do: 'dream.on' }, { do: 'dispatch' }]"), { "text": "Which?" },
                { "text": "Now you know." },
            ]),
        );
        // the most a ship may do by itself changes nothing here
        let mut helm = helm(d, None, Mode::Auto);
        helm.submit("please stop dreaming").unwrap();
        quiet(&helm);
        let l = ledger(d);
        let first = card(&l);
        assert_eq!(first.options[0].line, "/dream off");
        assert_eq!((first.look, &first.choice), (false, &None), "only offered");
        helm.submit("/dispatch").unwrap();
        news(&mut helm).unwrap();
        quiet(&helm);
        assert_eq!(card(&l).choice, None, "a dispatch does not reach it");

        // The words run on this ship: no keeper, so the command is refused, and that is on record.
        helm.choose(first.id, Some(0)).unwrap();
        let came = card(&l).choice.unwrap().came;
        assert_eq!(
            came.map(|c| c.map_err(|why| why.en().to_owned())),
            Some(Err("dreaming cannot be changed from here".to_owned()))
        );
        let again = helm.choose(first.id, Some(0)).unwrap_err();
        assert!(again.en().contains("already decided"), "{again:?}");

        // Nothing outside the table can be offered.
        helm.submit("do something else").unwrap();
        quiet(&helm);
        let talk = l.conversation().unwrap().unwrap();
        assert_eq!(l.act_offers(talk).unwrap().len(), 1);
        let run = l.runs_of(talk).unwrap()[1].id;
        let transcript = l.session(run).unwrap();
        let told: String = transcript.iter().map(|e| e.body.to_string()).collect();
        for part in [
            "is not something the bridge can do",
            "dream.off takes no `with`",
            "exec/99 does not exist",
            "only work offered in a conversation",
            "a card offers 1 to 4 actions",
        ] {
            assert!(told.contains(part), "{part}: {told}");
        }
        assert!(told.contains("chose") && told.contains("Stop looking back"));

        // Several on one card; one that makes no sense is refused, and nothing is recorded.
        helm.submit("what else?").unwrap();
        quiet(&helm);
        let both = card(&l);
        assert_eq!(
            helm.moot("/dispatch").unwrap().en(),
            "no task is ready for a crew"
        );
        assert!(helm.choose(both.id, Some(1)).is_err());
        assert_eq!(card(&l).choice, None);
        helm.choose(both.id, None).unwrap();
        helm.submit("thanks").unwrap();
        quiet(&helm);
        let last = l.runs_of(talk).unwrap().pop().unwrap().id;
        let shown = l.session(last).unwrap()[0].body.to_string();
        assert!(
            shown.contains("the sovereign said not now to the card"),
            "{shown}"
        );
        assert!(shown.contains("no crew is at work"), "{shown}");
        assert!(shown.contains("(dreaming) is on"), "{shown}");
        // the record leads from the card to the answer and the message behind it
        let why = crate::why::why(
            &l,
            &d.join("ledger.db"),
            &d.join("world"),
            Ref::Call(first.execution, first.seq),
        )
        .unwrap();
        for part in [
            "offer/1",
            "you chose “Stop dreaming” (/dream off)",
            "dreaming cannot be changed from here",
            "please stop dreaming",
        ] {
            assert!(why.contains(part), "{part}: {why}");
        }
    }

    /// "stop asking me": Theseus can only offer it. In yolo too, a card waits for its pick, so the
    /// model never sets its own mode.
    #[test]
    fn a_card_changes_the_mode_only_when_it_is_picked_and_yolo_picks_none() {
        let offer = |name: &str| json!({ "text": "Here.", "run": [format!("return await bridge.offer({{ do: '{name}' }});")] });
        let said = json!({ "text": "Pick it if you want it." });
        let dir = world(&[("theseus", &plays("voice.json"))]);
        let d = dir.path();
        turns(
            d,
            "voice.json",
            json!([offer("autonomy.yolo"), said, offer("improve.auto"), said]),
        );
        let mut helm = helm(d, None, Mode::Pilot);
        helm.submit("stop asking me").unwrap();
        quiet(&helm);
        let l = ledger(d);
        let yolo = card(&l);
        let note = &yolo.options[0].note;
        for part in [
            "I still ask when work has a question",
            "To leave: Shift+Tab",
        ] {
            assert!(note.en().contains(part), "{note:?}");
        }
        // Shift+Tab asks in the same words
        assert_eq!(helm.yolo().as_ref(), Some(&yolo.options[0]));
        assert_eq!(helm.mode(), Some(Mode::Pilot), "only offered");
        assert_eq!(l.mode_changes().unwrap(), []);

        helm.choose(yolo.id, Some(0)).unwrap();
        assert_eq!(helm.mode(), Some(Mode::Yolo));
        let set = l.mode_changes().unwrap().pop().unwrap();
        assert_eq!(
            (set.was, set.mode, set.how.as_str()),
            (Some(Mode::Pilot), Mode::Yolo, "/autonomy yolo")
        );
        assert!(card(&l).choice.unwrap().came.unwrap().is_ok());
        assert_eq!(
            helm.moot("/autonomy yolo").unwrap().en(),
            "it is so already"
        );

        helm.submit("improve yourself as you like").unwrap();
        quiet(&helm);
        thread::sleep(Duration::from_millis(2500));
        quiet(&helm);
        let hull = card(&l);
        assert_eq!(hull.options[0].line, "/improve hull auto");
        assert_eq!(hull.choice, None, "yolo picks nothing");
        let store = theseus_improve::Store::open(&d.join("ledger.db")).unwrap();
        assert_eq!(store.hull_mode().unwrap(), HullMode::Sovereign);
        helm.choose(hull.id, Some(0)).unwrap();
        assert_eq!(store.hull_mode().unwrap(), HullMode::Auto);
    }

    #[test]
    fn the_panel_is_hidden_and_shown_by_asking_and_by_a_command() {
        let offer =
            json!({ "text": "Here.", "run": ["return await bridge.offer({ do: 'panel.hide' });"] });
        let dir = world(&[("theseus", &plays("voice.json"))]);
        let d = dir.path();
        turns(
            d,
            "voice.json",
            json!([offer, { "text": "Pick it if you want it." }]),
        );
        let mut helm = helm(d, None, Mode::Pilot);
        // before anything was started here too
        assert!(helm.submit("/panel").unwrap().en().contains("is shown"));
        assert!(
            helm.submit("/panel off")
                .unwrap()
                .en()
                .contains("The panel is hidden")
        );
        assert!(!helm.panel());
        helm.submit("/panel on").unwrap();
        assert!(helm.panel());
        assert!(helm.submit("/panel left").is_err());

        helm.submit("take that list on the right away").unwrap();
        quiet(&helm);
        let card = card(&ledger(d));
        assert_eq!(card.options[0].line, "/panel off");
        assert!(helm.panel(), "only offered");
        assert_eq!(helm.moot("/panel on").unwrap().en(), "it is so already");
        helm.choose(card.id, Some(0)).unwrap();
        assert!(!helm.panel());
        assert_eq!(helm.moot("/panel off").unwrap().en(), "it is so already");
        assert!(helm.submit("/panel").unwrap().en().contains("is hidden"));
    }

    #[test]
    fn work_put_off_can_be_started_from_a_later_conversation_and_left_ones_come_back() {
        let dir = world(&[
            ("theseus", &plays("voice.json")),
            ("scout", &plays("scout.json")),
        ]);
        let d = dir.path();
        let propose = "return await thread.propose({ title: 'Survey the notes', role: 'scout' });";
        turns(
            d,
            "voice.json",
            json!([
                { "run": [propose] }, { "text": "A scout could." },
                { "run": ["try { return await bridge.offer({ do: 'start', with: 'task/2' }); } catch (e: any) { return e.message; }"] }, { "text": "Pick Start it." },
            ]),
        );
        turns(
            d,
            "scout.json",
            json!([{ "run": ["report({ status: 'done', summary: 'three notes' });"] }]),
        );
        let mut helm = helm(d, None, Mode::Pilot);
        assert!(helm.submit("/back").is_err(), "nowhere to go back to");
        helm.submit("survey them").unwrap();
        quiet(&helm);
        let l = ledger(d);
        let first = l.conversation().unwrap().unwrap();
        // its card is in front of them already, so it is not offered a second time
        helm.submit("yes please").unwrap();
        quiet(&helm);
        assert!(l.act_offers(first).unwrap().is_empty());
        helm.decide(TaskId(2), false, false).unwrap();

        // The voice plays on by conversation: a new one begins at its first turn.
        turns(
            d,
            "voice.json",
            json!([{ "run": ["return await bridge.offer({ do: 'start', with: 'task/2' });"] }, { "text": "Here it is." }]),
        );
        helm.submit("/new").unwrap();
        helm.submit("what about that survey?").unwrap();
        quiet(&helm);
        let brief = l.runs_of(l.conversation().unwrap().unwrap()).unwrap()[0].id;
        let shown = l.session(brief).unwrap()[0].body.to_string();
        assert!(
            shown.contains("was offered in a conversation and waits"),
            "{shown}"
        );
        assert!(
            shown.contains("an earlier conversation, task/1, began"),
            "{shown}"
        );
        let offered = card(&l);
        assert_eq!(offered.options[0].says.en(), "Start “Survey the notes”");
        helm.choose(offered.id, Some(0)).unwrap();
        quiet(&helm);
        assert_eq!(l.task(TaskId(2)).unwrap().status, TaskStatus::Done);
        assert_eq!(
            helm.moot("/start task/2").unwrap().en(),
            "it is over already"
        );

        helm.submit("/back").unwrap();
        assert_eq!(l.conversation().unwrap(), Some(first));
    }

    #[test]
    fn an_answer_said_in_the_talk_is_sent_from_a_card_in_ones_own_words() {
        let dir = world(&[
            ("theseus", &plays("voice.json")),
            ("navigator", &plays("nav.json")),
        ]);
        let d = dir.path();
        let answer = |words: &str| {
            format!("await bridge.offer({{ do: 'answer', with: 'petition/1 {words}' }})")
        };
        turns(
            d,
            "voice.json",
            json!([
                { "run": ["return await thread.propose({ title: 'Make the table', role: 'navigator' });"] }, { "text": "Here." },
                { "run": [format!("try {{ {} }} catch (e: any) {{ return e.message; }}", answer("9"))] }, { "text": "Pick one." },
                { "run": [format!("return {};", answer("8"))] }, { "text": "Send it." },
            ]),
        );
        turns(
            d,
            "nav.json",
            json!([{ "run": ["const a = await petition.ask({ question: '8 or 9?', options: ['8', '9'] }); report({ status: 'done', summary: `made ${a}` });"] }]),
        );
        let mut helm = helm(d, None, Mode::Auto);
        helm.submit("make a table").unwrap();
        quiet(&helm);
        helm.decide(TaskId(2), true, false).unwrap();
        quiet(&helm);
        let l = ledger(d);
        let talk = l.conversation().unwrap().unwrap();
        // an answer they did not give cannot be put on a card
        helm.submit("you choose").unwrap();
        quiet(&helm);
        assert_eq!(l.act_offers(talk).unwrap().len(), 0);

        helm.submit("tell them 8").unwrap();
        quiet(&helm);
        let offered = card(&l);
        assert_eq!(offered.options[0].line, "/answer petition/1 8");
        assert_eq!(offered.options[0].says.en(), "Answer “8” to “8 or 9?”");
        assert_eq!(l.petition(PetitionId(1)).unwrap().answer, None);
        helm.choose(offered.id, Some(0)).unwrap();
        quiet(&helm);
        let given = l.petition(PetitionId(1)).unwrap().answer;
        assert_eq!(given.as_deref(), Some("8"));
        assert_eq!(
            helm.moot("/answer petition/1 9").unwrap().en(),
            "it is answered already"
        );
        assert_eq!(l.task(TaskId(2)).unwrap().status, TaskStatus::Done);
    }

    #[test]
    fn every_action_theseus_may_offer_is_a_command_the_bridge_takes() {
        for a in theseus_host::bridge::ACTIONS {
            // what only shows something is the TUI's own to open, and a rule is made by its card alone
            if !a.look && a.name != "keep" {
                let with = match a.name {
                    "answer" => "petition/4 yes",
                    "budget.day" => "2.00",
                    "goal.drop" => "goals/faster.md",
                    "forget" => "always/rule-1.md",
                    "tell" => "task/4 make it calmer",
                    _ => "task/4",
                };
                assert!(!a.line.starts_with("/approve") && !a.line.starts_with("/reject"));
                let line = a.line.replace("{}", with);
                assert!(
                    !matches!(Said::parse(&line), Said::Unknown(_) | Said::Words(_)),
                    "{}",
                    a.name
                );
            }
        }
    }

    /// Before a goal had a state, dropping one retired its page. Such a goal counts as dropped, and
    /// its records read on.
    #[test]
    fn a_goal_an_older_build_dropped_is_dropped() {
        let dir = world(&[]);
        let d = dir.path();
        let mut helm = helm(d, None, Mode::Pilot);
        // words that begin like a step are a goal like any other
        assert_eq!(
            Said::parse("/goal drop smoking"),
            Said::SetGoal("drop smoking")
        );
        let id = "goals/epoch.md";
        let retire = json!({ "op": "deprecate", "id": id, "supersededBy": "world.md" });
        let ctx = helm.ctx.clone();
        let said = ctx
            .scribe()
            .own("The sovereign dropped this goal.", |_| Ok(retire))
            .unwrap();
        assert!(said.en().starts_with("The goal is dropped"), "{said:?}");
        let canon = Canon::open(d.join("world")).unwrap();
        let page = canon.bundle().read(id).unwrap();
        assert!(page.is_over() && page.state.is_none(), "{}", page.text());
        let log = ledger(d).logbook(None).unwrap();
        let line = format!("The goal the sovereign dropped, {id}, is in the World");
        assert!(log[0].text.starts_with(&line), "{}", log[0].text);

        for (verb, why) in [
            ("drop", "it is dropped already"),
            ("done", "it is dropped already"),
            (
                "reopen",
                "it was dropped for good; set it again as a new goal",
            ),
        ] {
            let refused = helm.submit(&format!("/goal {verb} {id}")).unwrap_err();
            assert_eq!(refused.en(), why);
        }
        let refused = helm.submit("/goal drop world.md").unwrap_err();
        assert!(refused.en().contains("is not a goal"), "{refused:?}");
    }

    #[test]
    fn without_a_model_nothing_is_recorded_and_the_reason_is_said() {
        let doc = "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:world.md\n    fallback: []\n---\n";
        let dir = world(&[("theseus", doc)]);
        let mut helm = helm(dir.path(), None, Mode::Pilot);
        let refused = helm.submit("hello").unwrap_err();
        assert!(
            refused
                .en()
                .starts_with("I cannot answer yet: no model is connected."),
            "{refused:?}"
        );
        assert_eq!(ledger(dir.path()).conversation().unwrap(), None);
        assert!(helm.submit("/stop").is_err());
    }

    #[test]
    fn a_path_is_talk_and_a_command_cut_short_says_what_it_wants() {
        let path = "/etc/hosts has a stale line";
        assert_eq!(Said::parse(path), Said::Words(path));
        assert_eq!(Said::parse("/task Sort them"), Said::Goal("Sort them"));
        let odd = "/launch the boats";
        assert_eq!(Said::parse(odd), Said::Unknown(odd));
        for line in ["/task", "/task  ", "/start", "/later"] {
            let Said::Short(what) = Said::parse(line) else {
                panic!("{line}: {:?}", Said::parse(line));
            };
            let what = what.said(Lang::En);
            assert!(what.contains("such as: /"), "{what}");
        }
    }

    #[test]
    fn an_answer_given_elsewhere_is_not_this_bridges_to_stop() {
        let dir = world(&[("theseus", &plays("voice.json"))]);
        let d = dir.path();
        turns(d, "voice.json", json!([{ "text": "one" }]));
        let mut helm = helm(d, None, Mode::Pilot);
        ledger(d);
        // as another process holds it
        let elsewhere = std::fs::File::create(d.join("ledger.db.talk")).unwrap();
        elsewhere.lock().unwrap();
        helm.submit("hello").unwrap();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(helm.speaking(), None, "it only waits for its turn");
        assert!(!helm.hush());
        let refused = helm.submit("/stop").unwrap_err();
        assert!(
            refused.en().contains("another Theseus window"),
            "{refused:?}"
        );
        drop(elsewhere);
        quiet(&helm);
        let l = ledger(d);
        let talk = l.talk(l.conversation().unwrap().unwrap()).unwrap();
        assert_eq!(talk::answer(&l, &talk[0]).unwrap(), "one");
    }

    #[test]
    fn a_role_doc_that_is_wrong_is_named_and_the_rest_goes_on() {
        let half = "---\ntype: Crew Role\ntitle: Half\n---\n";
        let dir = world(&[("half", half), ("theseus", &plays("voice.json"))]);
        let d = dir.path();
        turns(d, "voice.json", json!([{ "text": "one" }]));
        let mut helm = helm(d, None, Mode::Pilot);
        assert_eq!(
            (helm
                .trouble()
                .iter()
                .map(|(doc, why)| (doc.as_str(), why.en())))
            .collect::<Vec<_>>(),
            [("crew/half.md", "a new role needs a prompt (the doc's body)")]
        );
        helm.submit("hello").unwrap();
        quiet(&helm);
        assert_eq!(helm.news(), []);
        // the World's page itself cannot be read: talk still works
        std::fs::write(d.join("world/world.md"), b"---\ntype: World\n\xff").unwrap();
        helm.submit("/new").unwrap();
        helm.submit("and now?").unwrap();
        let l = ledger(d);
        let talk = l.conversation().unwrap().unwrap();
        assert_eq!(l.task(talk).unwrap().serves, "world.md");
        quiet(&helm);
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
        quiet(&helm);
        helm.answer_petition(PetitionId(1), "yes").unwrap();
        quiet(&helm);

        let said = helm
            .request_correction(EntryId(1), "Read four notes, not three.")
            .unwrap();
        assert!(said.en().starts_with("Corrected."), "{said:?}");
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
        all_are_records(&l);

        let refused = helm.request_correction(EntryId(99), "nothing").unwrap_err();
        assert!(refused.en().contains("log/99"), "{refused:?}");
        assert_eq!(l.logbook(None).unwrap().len(), 4);
    }

    /// Before there is a World, `/goal` is the first goal, talked over like any other way in;
    /// until then nothing is laid beside the World, whatever is decided about.
    #[test]
    fn a_goal_set_before_there_is_a_world_is_the_first_goal() {
        let dir = blank();
        let d = dir.path();
        let mut helm = helm(d, None, Mode::Pilot);
        for early in ["/approve proposal/1", "/reject proposal/1 no"] {
            let refused = helm.submit(early).unwrap_err();
            assert!(
                refused.en().contains("nothing has been started"),
                "{refused:?}"
            );
        }
        helm.decide_proposal(ProposalId(1), "approve").unwrap_err();
        assert!(!d.join("ledger.db").exists());

        assert_eq!(helm.submit("/goal Build a booking app").unwrap().en(), "");
        let g = helm.genesis().unwrap();
        assert_eq!(g.stage, Stage::Asking);
        assert!(!d.join("world/goals").exists(), "nothing is written yet");
        let again = helm.submit("/goal Another").unwrap_err();
        assert_eq!(again.en(), "let us settle the first goal first");
    }

    /// The life of a goal from the bridge: set for the next days with a day and a sign that it is
    /// reached, ended, and taken up again. Each is one commit in the sovereign's name.
    #[test]
    fn a_goal_is_set_ended_and_taken_up_again() {
        let dir = world(&[]);
        let d = dir.path();
        let mut helm = helm(d, None, Mode::Pilot);
        let refused = helm.submit("/goal Tidy | by Friday").unwrap_err();
        assert!(refused.en().contains("not a day"), "{refused:?}");
        helm.submit("/goal Tables fit | soon | by 2027-01-08 | done when: none")
            .unwrap();
        news(&mut helm).unwrap();
        let odd = d.join("world/goals/tables-fit-soon-by-2027-01-08-done-when-none.md");
        assert!(odd.exists(), "what is not an addition is part of the words");

        helm.submit("/goal Tables fit | soon | by 2027-01-08 | done when [80] columns: \"ok\"")
            .unwrap();
        news(&mut helm).unwrap();
        let id = "goals/tables-fit.md";
        let read = || std::fs::read_to_string(d.join("world").join(id)).unwrap();
        let set = read();
        for has in [
            "horizon: voyage",
            "state: active",
            "due: 2027-01-08",
            "Done when: ",
        ] {
            assert!(set.contains(has), "{has} not in {set}");
        }
        let goal = || {
            Canon::open(d.join("world"))
                .unwrap()
                .bundle()
                .read(id)
                .cloned()
        };
        let measures = goal().unwrap().measures;
        assert!(
            format!("{measures:?}").contains("[80] columns"),
            "{measures:?}"
        );

        let line = |verb: &str| format!("/goal {verb} {id}");
        assert_eq!(
            helm.moot(&line("reopen")).unwrap().en(),
            "it is under way already"
        );
        assert_eq!(helm.moot(&line("done")), None);
        helm.submit(&line("done")).unwrap();
        let said = news(&mut helm).unwrap();
        assert!(
            said.en().starts_with("The goal is reached. It is in "),
            "{said:?}"
        );
        assert_eq!(read(), set.replace("state: active", "state: done"));
        for verb in ["done", "drop"] {
            let refused = helm.submit(&line(verb)).unwrap_err();
            assert_eq!(refused.en(), "it is reached already");
        }
        helm.submit(&line("reopen")).unwrap();
        assert!(news(&mut helm).unwrap().en().contains("under way again"));
        assert_eq!(read(), set);
        helm.submit(&line("drop")).unwrap();
        assert!(news(&mut helm).unwrap().en().contains("dropped"));
        assert!(goal().unwrap().is_over());

        let missing = helm.submit("/goal done goals/nowhere.md").unwrap_err();
        assert_eq!(missing.en(), "there is no goals/nowhere.md");
        let l = ledger(d);
        let log = l.logbook(None).unwrap();
        assert!(
            log[2]
                .text
                .starts_with("The goal the sovereign said is reached, "),
            "{}",
            log[2].text
        );
        assert_eq!(log[2].cites, [Ref::Proposal(ProposalId(3))]);
        let own = l.proposal(ProposalId(3)).unwrap();
        assert_eq!(own.author, theseus_host::ledger::ProposalAuthor::Human);
    }

    /// `/goal` is the sovereign's own word: a Goal in the World at once, in their name. A crew's
    /// change waits for them, and the bridge takes their decision on it.
    #[test]
    fn a_goal_is_set_and_a_proposed_change_is_decided_from_the_bridge() {
        let dir = world(&[]);
        let d = dir.path();
        let mut helm = helm(d, None, Mode::Auto);
        helm.submit("/goal Never lose a note: <again>").unwrap();
        let said = news(&mut helm).unwrap();
        assert!(
            said.en()
                .contains("It is in goals/never-lose-a-note-again.md"),
            "{said:?}"
        );
        let page = std::fs::read_to_string(d.join("world/goals/never-lose-a-note-again.md"));
        let page = page.unwrap();
        for has in [
            "title: \"Never lose a note: <again>\"",
            "by: \"human:owner\"",
            "horizon: epoch",
            "state: active",
            "{rel: serves, to: \"../world.md\"}",
            "Never lose a note: \\<again\\>",
        ] {
            assert!(page.contains(has), "{has} not in {page}");
        }
        // the same goal twice is two files, never one overwritten
        helm.submit("/goal Never lose a note: <again>").unwrap();
        let twice = news(&mut helm).unwrap();
        assert!(
            twice.en().contains("goals/never-lose-a-note-again-2.md"),
            "{twice:?}"
        );
        let l = ledger(d);
        let own = l.proposal(ProposalId(1)).unwrap();
        assert_eq!(own.author, theseus_host::ledger::ProposalAuthor::Human);
        assert!(
            !own.waits(),
            "the sovereign is not asked about their own goal"
        );
        let log = l.logbook(None).unwrap();
        assert_eq!(log[0].cites, [Ref::Proposal(ProposalId(1))]);
        assert!(log[0].signer != CAPTAIN, "{}", log[0].signer);

        let mut engine = helm.ctx.engine().unwrap();
        engine.grant = Grant::only(["canon.propose"]);
        let new = |name: &str| {
            format!(
                "return await canon.propose({{op: 'create', id: 'goals/{name}.md', text: '---\\ntype: Goal\\ntitle: {name}\\nstatus: draft\\ntheseus:\\n  horizon: epoch\\n  relations:\\n    - {{rel: serves, to: ../world.md}}\\n---\\n\\nx\\n'}}, 'because');"
            )
        };
        for name in ["pears", "plums"] {
            let launch = Launch {
                code: new(name),
                origin: Origin::Waking,
                role: "scout".into(),
                model: None,
                run_id: None,
            };
            let id = engine.start(launch).unwrap();
            engine.run(id).unwrap();
        }
        let told = helm.submit("/reject proposal/3 we have no pears");
        assert_eq!(
            told.unwrap().en(),
            "The change to goals/pears.md is rejected. Nothing changed"
        );
        assert!(!d.join("world/goals/pears.md").exists());
        let kept = l.proposal(ProposalId(3)).unwrap().decision.unwrap();
        assert_eq!(kept.reason.as_deref(), Some("we have no pears"));
        quiet(&helm);
        assert!(helm.news().is_empty(), "a rejection is said once");
        let twice = helm.submit("/approve proposal/3").unwrap_err();
        assert_eq!(twice.en(), "proposal/3 is already rejected");
        all_are_records(&l);

        let but = helm.decide_proposal(ProposalId(4), "approve but shorter");
        assert!(but.unwrap_err().en().contains("reject it and say why"));
        assert!(l.proposal(ProposalId(4)).unwrap().decision.is_none());
        helm.decide_proposal(ProposalId(4), "approve").unwrap();
        let told = news(&mut helm).unwrap();
        assert!(
            told.en().contains("goals/plums.md is in the World"),
            "{told:?}"
        );
        assert!(d.join("world/goals/plums.md").exists());
    }

    /// A commit runs the hooks of the user's repository, however long they take: the bridge goes on
    /// meanwhile, one hand is at the change, and one that is stopped can be tried again.
    #[test]
    fn a_change_is_written_beside_the_bridge_and_can_be_tried_again() {
        use std::os::unix::fs::PermissionsExt;
        let dir = world(&[]);
        let d = dir.path();
        let mut helm = helm(d, None, Mode::Pilot);
        let mut engine = helm.ctx.engine().unwrap();
        engine.grant = Grant::only(["canon.propose"]);
        let launch = Launch {
            code: "return await canon.propose({op: 'create', id: 'notes/pears.md', text: '---\\ntype: Note\\ntitle: Pears\\nstatus: draft\\n---\\n\\nx\\n'}, 'because');".into(),
            origin: Origin::Waking,
            role: "scout".into(),
            model: None,
            run_id: None,
        };
        let id = engine.start(launch).unwrap();
        engine.run(id).unwrap();
        drop(engine);
        let hook = d.join(".git/hooks/pre-commit");
        let go = d.join("go");
        let script = format!(
            "#!/bin/sh\nwhile [ ! -e {} ]; do sleep 0.05; done\necho no good >&2; exit 1\n",
            go.display()
        );
        write(d, ".git/hooks/pre-commit", &script);
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();

        let one = ProposalId(1);
        let told = helm.decide_proposal(one, "approve").unwrap();
        assert!(
            told.en().contains("I am writing it into the World"),
            "{told:?}"
        );
        assert_eq!(helm.at_sea(), 1, "quitting would leave it");
        let l = ledger(d);
        assert!(l.proposal(one).unwrap().unfinished(), "on record at once");
        let twice = helm.decide_proposal(one, "try again").unwrap_err();
        assert!(twice.en().contains("is being written"), "{twice:?}");
        std::fs::write(&go, "").unwrap();
        let why = news(&mut helm).unwrap_err();
        assert!(
            why.en().contains("not in the World yet") && why.en().contains("no good"),
            "{why:?}"
        );
        assert!(l.proposal(one).unwrap().unfinished(), "still approved");

        std::fs::remove_file(&hook).unwrap();
        helm.decide_proposal(one, "try again").unwrap();
        news(&mut helm).unwrap();
        assert!(d.join("world/notes/pears.md").exists());
        assert!(!l.proposal(one).unwrap().unfinished());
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
        quiet(&helm);

        let day = ledger(d).logbook(None).unwrap()[0].at[..10].to_owned();
        assert_eq!(
            helm.submit("/approve proposal/9").unwrap_err().en(),
            "there is no proposal/9; /proposals shows the changes that wait for you"
        );
        std::fs::rename(d.join(".git"), d.join("git")).unwrap();
        let refused = helm.submit("/log seal").unwrap_err();
        assert!(refused.en().contains("not in git yet"), "{refused:?}");
        std::fs::rename(d.join("git"), d.join(".git")).unwrap();
        helm.submit("/log seal").unwrap();
        let sealed = news(&mut helm).unwrap();
        assert!(
            sealed.en().starts_with("sealed 1 entries at "),
            "{sealed:?}"
        );
        let page = std::fs::read_to_string(d.join(format!("world/logbook/{day}.md"))).unwrap();
        assert!(page.contains("Tidied."), "{page}");
        helm.submit(&format!("/log seal {day}")).unwrap();
        assert!(news(&mut helm).is_err(), "sealed once");

        // every command the TUI lists is one the bridge takes; `/always` is said in the talk
        for (command, _) in helm.commands() {
            if *command == "/always " {
                continue;
            }
            let line = match command.strip_suffix(' ') {
                Some("/answer") => "/answer petition/4 yes".to_owned(),
                Some("/forget") => "/forget always/rule-4.md".to_owned(),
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
            refused
                .en()
                .contains("no plank procedure/guard@v1: no improvement is on record here yet"),
            "{refused:?}"
        );
        assert!(!d.join("ledger.db").exists(), "asking made no ledger");

        // A seed plank says so; one that never was is refused.
        theseus_improve::Store::open(&d.join("ledger.db"))
            .unwrap()
            .seed(&"procedure/guard".parse().unwrap(), "{}")
            .unwrap();
        let said = helm.trace("procedure/guard@v1").unwrap().unwrap();
        assert!(
            said.en().contains("seed plank, as the ship was built"),
            "{said:?}"
        );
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
            catalog: Some(d.join("models.toml")),
        };
        let held = keep::take(&ship.db, "tui").unwrap().unwrap();
        let kept = keep::start(&ship, held).unwrap();
        let mut helm = helm(d, None, Mode::Pilot).keep(ship.clone(), Some(Keeping::Here(kept)));
        // What the keeper goes without, `/dream` says, not the first screen: this World's
        // repository has no exam set.
        assert!(helm.news().is_empty());
        assert_eq!(helm.dreaming(), Some(false));
        let status = helm.submit("/dream").unwrap();
        assert!(
            status
                .en()
                .contains("\nNote: no change to my own program is tried: no exam set"),
            "{status:?}"
        );

        let refused = helm.submit("/dream now").unwrap_err();
        assert!(
            refused
                .en()
                .contains("no finished work to look back over yet"),
            "{refused:?}"
        );
        assert!(
            helm.submit("/dream off")
                .unwrap()
                .en()
                .starts_with("Dreaming is off.")
        );
        let status = helm.submit("/dream").unwrap();
        assert!(status.en().starts_with("Dreaming is off."), "{status:?}");
        for word in ["keeper", "pressure", "schedule", "waking executions"] {
            assert!(!status.en().contains(word), "{word}: {status:?}");
        }
        let refused = helm.submit("/dream now").unwrap_err();
        assert_eq!(refused.en(), "dreaming is off; /dream on turns it on");
        assert!(
            helm.submit("/dream on")
                .unwrap()
                .en()
                .starts_with("Dreaming is on.")
        );
        assert!(helm.submit("/dream sideways").is_err());

        // A second bridge on the same ledger: the first keeps the ship, and orders go to it.
        let mut visitor = self::helm(d, None, Mode::Pilot)
            .keep(ship.clone(), Some(Keeping::Elsewhere("theseus tui".into())));
        assert!(visitor.news().is_empty());
        assert_eq!(visitor.dreaming(), None);
        assert_eq!(
            visitor.submit("/dream off").unwrap().en(),
            "I passed it on to theseus tui, which looks after this."
        );
        let answered = news(&mut visitor).unwrap();
        assert!(
            answered
                .en()
                .contains("looks after this and took it on: Dreaming is off"),
            "{answered:?}"
        );
        let l = ledger(d);
        assert!(
            keep::status(l, &ship.db, &ship.config)
                .unwrap()
                .contains("dreaming  off")
        );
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
        quiet(&helm);

        // L0 asks before it dispatches: the gate's petition, answered, goes back to the dispatcher.
        assert!(
            helm.submit("/dispatch")
                .unwrap()
                .en()
                .starts_with("Sending crews")
        );
        assert_eq!(
            news(&mut helm).unwrap().en(),
            "“Survey the notes” needs your go-ahead first."
        );
        let asked = ledger(d).petition(PetitionId(1)).unwrap();
        assert!(
            asked.question.en().contains("“Survey the notes”"),
            "{asked:?}"
        );
        assert_eq!(asked.options, VERDICTS);
        quiet(&helm);
        // words are not a verdict in any language, and nothing is decided by them
        let unclear = helm
            .answer_petition(PetitionId(1), "네 좋아요")
            .unwrap_err();
        assert!(
            unclear.en().contains("`approve` or `reject`"),
            "{unclear:?}"
        );
        assert_eq!(ledger(d).petition(PetitionId(1)).unwrap().answer, None);
        let said = helm
            .answer_petition(PetitionId(1), "approve: 네 좋아요")
            .unwrap();
        assert_eq!(said.en(), "You approved it. “Survey the notes” starts now.");
        quiet(&helm); // its crew asks in turn
        let told = ledger(d)
            .dispatches(TaskId(3))
            .unwrap()
            .pop()
            .unwrap()
            .reason;
        assert!(told.en().contains("said \"네 좋아요\""), "{told:?}");

        // The crew's own petition: its Task is the dispatcher's, so the dispatcher sails it on.
        let said = helm.answer_petition(PetitionId(2), "yes").unwrap();
        assert!(said.en().contains("“Survey the notes” goes on"), "{said:?}");
        assert_eq!(
            news(&mut helm).unwrap().en(),
            "“Survey the notes” is done: surveyed; yes"
        );
        let l = ledger(d);
        assert_eq!(l.task(TaskId(3)).unwrap().status, TaskStatus::Done);
        let decision = l.dispatches(TaskId(3)).unwrap().pop().unwrap().decision;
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
        assert!(said.en().contains("What asked goes on"), "{said:?}");
        assert_eq!(news(&mut helm).unwrap().en(), "What asked has finished.");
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
                if text.is_empty() {
                    continue; // the desk only knocked, to see whether it is there
                }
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
        fn new(d: &Path, mut helm: Helm) -> Bridged {
            // whatever language is written in the talk
            helm.speech.set(Setting::Always(Lang::En));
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

        /// Waits until it does not say it any more.
        fn gone(&mut self, what: &str) {
            let deadline = Instant::now() + Duration::from_secs(60);
            while self.screen().contains(what) {
                assert!(Instant::now() < deadline, "{what:?} is still there");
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
            autonomy: Standing::new(Mode::Pilot, None),
            panel: Panel::new(true),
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

        // The opening screen says what to do, and a message that needs a model leads there and
        // is kept.
        let screen = bridge.until("I need a model to think with. Press Enter to connect one.");
        assert!(screen.contains("What shall we work on?"), "{screen}");
        bridge.say("How do I sort the notes?");
        let screen = bridge.until("Whose model shall I think with?");
        assert!(
            screen.contains("Your message waits until you quit"),
            "{screen}"
        );
        assert_eq!(ledger(d).conversation().unwrap(), None);
        bridge.say("harb");
        bridge.until("━ HARBOR_ACCOUNT ━");
        bridge.say("a1");
        bridge.until("━ API key ━");
        bridge.tui.paste(&format!("{KEY}\n"));
        bridge.until(&"•".repeat(KEY.len()));
        bridge.press(KeyCode::Enter);
        bridge.until("It takes both jobs");
        bridge.press(KeyCode::Enter);

        // The message goes out by itself, and its answer shows under it.
        let screen = bridge.until("│  By date, I would say.");
        assert!(screen.contains("●  How do I sort the notes?"), "{screen}");
        assert!(screen.contains("thinks with mini"), "{screen}");
        let written = std::fs::read_to_string(config().join("models.toml")).unwrap();
        assert_eq!(
            written,
            format!("{models}\n[aliases]\ndeep = \"harbor/mini\"\nfast = \"harbor/mini\"\n")
        );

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
        bridge.until("· done");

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
        let mut helm = helm(d, None, Mode::Pilot);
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
            helm.submit("And now?").unwrap_err().en(),
            format!("I cannot answer yet: no model is connected. {why}")
        );
        // a scout asks for `fast` first
        let fast =
            "`fast` is anthropic/claude-haiku-4-5, and Anthropic has no key; /models connects one";
        assert_eq!(
            helm.submit(&format!("/start {offer}")).unwrap_err().en(),
            fast
        );
        assert_eq!(helm.decide(offer, true, false).unwrap_err().en(), fast);
        assert_eq!(helm.submit("/task Sort the notes").unwrap_err().en(), why);
        assert_eq!(helm.at_sea(), 0);
        assert_eq!(l.talk(talk).unwrap().len(), before);
        assert_eq!(l.task(offer).unwrap().status, TaskStatus::Proposed);
        assert_eq!(l.children(talk).unwrap().len(), 1);
        assert!(l.tasks(TaskStatus::Failed).unwrap().is_empty());
        assert!(l.task(TaskId(offer.0 + 1)).is_err(), "no Task was made");
        // The bridge refuses to name a model whose provider is not ready, whatever the TUI thinks.
        let refused = helm.set_alias("fast", "anthropic/claude-opus-5-5");
        assert_eq!(refused.unwrap_err().en(), "Anthropic has no key");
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
        quiet(&helm);
        assert_eq!(lock(&hits).len(), 2);
        let l = ledger(d);
        let work = l.tasks(TaskStatus::Done).unwrap().remove(0);
        for task in [l.conversation().unwrap().unwrap(), work.id] {
            let runs = l.runs_of(task).unwrap();
            assert_eq!((runs.len(), runs[0].model.as_str()), (1, "fast"), "{task}");
        }
    }

    #[test]
    fn cut_off_work_without_a_model_waits_and_goes_on_once_one_is_connected() {
        if !at_home(
            "helm::tests::cut_off_work_without_a_model_waits_and_goes_on_once_one_is_connected",
        ) {
            return;
        }
        let dir = world(&[]);
        let d = dir.path();
        let (address, hits) = provider_server();
        let models = format!(
            "[providers.dock]\napi = \"openai-completions\"\nbase_url = \"{address}\"\n[providers.dock.models.mini]\ncontext_window = 32000\nmax_output = 4096\n"
        );
        write(&config(), "models.toml", &models);
        crews::wreck(d, "deep");
        let mut helm = helm_at_home(d).take_up();
        let why = news(&mut helm).unwrap_err();
        assert!(
            why.en()
                .starts_with("“Sort the notes” was cut off and cannot go on yet: "),
            "{why:?}"
        );
        assert_eq!(helm.at_sea(), 0);
        assert!(
            helm.refused()[&TaskId(1)]
                .en()
                .starts_with("it was cut off and cannot go on yet: ")
        );
        let l = ledger(d);
        let run = || l.runs_of(TaskId(1)).unwrap().remove(0);
        assert!(run().stop.is_none(), "it stays as it was left");
        assert!(helm.submit("/resume task/1").is_err());
        assert!(run().stop.is_none() && lock(&hits).is_empty());

        helm.set_alias("deep", "dock/mini").unwrap();
        assert!(news(&mut helm).unwrap().en().contains("It goes on"));
        quiet(&helm);
        assert_eq!(l.runs_of(TaskId(1)).unwrap().len(), 1, "the same run");
        assert!(run().stop.is_some());
        assert_eq!(lock(&hits).len(), 1);
        assert!(helm.refused().is_empty());
    }

    #[test]
    fn a_first_goal_is_shaped_without_a_model_and_starts_once_one_is_connected() {
        if !at_home(
            "helm::tests::a_first_goal_is_shaped_without_a_model_and_starts_once_one_is_connected",
        ) {
            return;
        }
        let dir = world(&[]);
        let d = dir.path();
        git(d, &["rm", "-r", "--quiet", "world"]);
        write(d, "main.rs", "fn main() {}");
        git(d, &["add", "--all"]);
        git(d, &["commit", "--quiet", "-m", "a project"]);
        let (address, hits) = provider_server();
        let models = format!(
            "[providers.dock]\nname = \"Dock\"\napi = \"openai-completions\"\nbase_url = \"{address}\"\napi_key_env = \"DOCK_KEY\"\n[providers.dock.models.mini]\ncontext_window = 32000\nmax_output = 4096\n"
        );
        write(&config(), "models.toml", &models);
        let mut bridge = Bridged::new(d, helm_at_home(d));
        // Nobody has written a World here: the screen says both what is missing and what can be done.
        let screen = bridge.until("I need a model to think with. Press Enter to connect one.");
        assert!(screen.contains("Or tell me your first goal"), "{screen}");
        bridge.say("Build a booking app");
        bridge.until("Is this your first goal?");
        bridge.press(KeyCode::Down);
        bridge.press(KeyCode::Enter);
        for question in ["Who is it for?", "What gets better", "What must it keep to"] {
            bridge.until(question);
            bridge.press(KeyCode::Up); // the last choice: Start over
            bridge.press(KeyCode::Up); // Skip
            bridge.press(KeyCode::Enter);
        }
        bridge.until("Looks right, connect a model and start");
        bridge.press(KeyCode::Down);
        bridge.press(KeyCode::Enter);
        bridge.until("Whose model shall I think with?");
        assert!(!d.join("world").exists(), "nothing was agreed to");
        bridge.say("dock");
        bridge.until("━ API key ━");
        bridge.say("sk-1");
        bridge.until("It takes both jobs");
        bridge.press(KeyCode::Enter);
        // the same agreement goes on, without another key
        bridge.until("· done");
        assert_eq!(lock(&hits).len(), 1);
        assert!(d.join("world/world.md").exists());
    }
}
