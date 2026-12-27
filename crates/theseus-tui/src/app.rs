//! The TUI's state and what each key does to it. Selections are kept by identity (a concept
//! path, a Task id, an entry id), so a ledger refresh never moves the cursor onto something else.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui_image::picker::Picker;
use theseus_canon::Bundle;
use theseus_genesis::{Event, Line};
use theseus_lang::{Lang, Phrase};
use theseus_ledger::{
    EntryId, ExecutionId, Mode, OfferId, PetitionId, ProposalId, Ref, RunId, TaskId, TaskStatus,
    Verdict, disguises,
};

use crate::acts::State;
use crate::aim::Turned;
use crate::art::{ColorMode, Ink, Palette, Renderer};
use crate::attach::{self, Attachments};
use crate::before_yolo::BeforeYolo;
use crate::changed::Changed;
use crate::connect::{Connect, Effect, Event as Did, Step, Typed, Way};
use crate::engine::{ENGINE, Engine, broke};
use crate::fonts::FontLine;
use crate::genesis::FirstGoal;
use crate::git::Git;
use crate::ground::Ground;
use crate::light::{GLINT, Light};
use crate::look::{Aside as LooksAside, Eyes, LEDGER, Look as Seen, Print, fingerprint, load};
use crate::model::{self, Item, WatchGroup, WorldRow};
use crate::opener::Opener;
use crate::pages::{PAGES, Pages};
use crate::pictures::{Look, Pictures};
use crate::proposals::{Pick, ProposalSel};
use crate::questions::Held;
use crate::reader::{Cite, Exec, Health, Reader, Signer, Snapshot, Watch, short};
use crate::roster::{Alias, Filter, Model, Provider, Roster};
use crate::rules::{Kept, OnPage, Shown};
use crate::sea::Sea;
use crate::session::{Doing, Session};
use crate::sheet::{self, Sheets};
use crate::speech::Speech;
use crate::stage::Stage;
use crate::talk::{Offer, What};
use crate::ui::cites;
use crate::ui::status::Place;
use crate::underway::{Underway, known, silent};
use crate::voice::Voice;
use crate::woke::Woke;
use crate::{Reply, Speaking, TuiOptions, entry, is_command};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The conversation: where the TUI opens.
    Chat,
    /// The Canon by type: Knowledge on screen.
    World,
    /// What needs the user, and the work under the goals it serves: Work on screen.
    Deck,
    /// The logbook: History on screen.
    Log,
}

/// The views in the order of their tabs.
pub(crate) const VIEWS: [View; 4] = [View::Chat, View::Deck, View::Log, View::World];
/// What F1 to F5 open. The goals had a view of their own once, on F2; they are in Work now.
const KEYS: [View; 5] = [View::Chat, View::Deck, View::Deck, View::Log, View::World];

impl View {
    /// What the screen calls it. Nothing else names a view in words the user reads.
    pub const fn name(self) -> &'static str {
        match self {
            View::Chat => "Chat",
            View::Deck => "Work",
            View::Log => "History",
            View::World => "Knowledge",
        }
    }

    /// The key that opens it.
    pub const fn key(self) -> &'static str {
        match self {
            View::Chat => "F1",
            View::Deck => "F3",
            View::Log => "F4",
            View::World => "F5",
        }
    }
}

/// What a first message can be, offered on the opening screen. Short enough for 40 columns.
fn examples(lang: Lang) -> [&'static str; 3] {
    let t = &lang.greet;
    [t.ask_what_needs, t.ask_what_for, t.ask_what_can]
}

/// The same where nothing was ever agreed on: the first message that is not a question becomes
/// the first goal.
fn first_examples(lang: Lang) -> [&'static str; 3] {
    let t = &lang.greet;
    [t.ask_what_can, t.ask_easier, t.ask_booking]
}

/// `text` is one of them, in whatever language: nobody wrote it.
pub(crate) fn is_example(text: &str) -> bool {
    let mut all = Lang::ALL
        .map(|l| [examples(l), first_examples(l)])
        .into_iter();
    all.any(|of| of.as_flattened().contains(&text))
}

/// The command that connects a model.
const MODELS: &str = "/models";

/// What Enter in the box sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Prompt {
    Say,
    /// The same on the page of a piece of work: what is said is about that.
    About(TaskId),
    /// Talking a petition over, which leaves it open.
    Discuss(PetitionId),
    Answer(PetitionId),
    /// Why a change to the World is turned down.
    Reject(ProposalId),
    /// Talking one over, which leaves it open.
    DiscussChange(ProposalId),
    Correct(EntryId),
    /// A new wording for a line of the first goal's card.
    Change(Line),
}

impl Prompt {
    /// Enter sends talk, or runs a command. In the other boxes a `/` is a letter like any other.
    pub(crate) fn talks(self) -> bool {
        matches!(
            self,
            Prompt::Say | Prompt::About(_) | Prompt::Discuss(_) | Prompt::DiscussChange(_)
        )
    }

    /// Nothing asked for the words: the box just stands open.
    pub(crate) fn is_open(self) -> bool {
        matches!(self, Prompt::Say | Prompt::About(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Speaker {
    You,
    Theseus,
    Refused,
}

/// Something said on this screen that the ledger does not hold: a command and what came of it,
/// news from the engine, a message that was refused.
pub(crate) struct Aside {
    /// The line of the conversation it came after.
    pub after: i64,
    pub who: Speaker,
    pub text: Phrase,
    /// It is what `/help` says: there is more of it.
    pub help: bool,
}

/// What can be chosen in the conversation while the box is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Start(TaskId),
    Later(TaskId),
    /// Start the parts that work was split into and that its card names.
    Parts(TaskId),
    /// Go on with work that was cut off.
    Continue(TaskId),
    /// Work that is under way.
    Stop(TaskId),
    /// Its page: a card that is one line has nothing else.
    Open(TaskId),
    /// Have work that ended undone tried again.
    Again(TaskId),
    /// Say something about work that ended undone.
    TalkOver(TaskId),
    /// One of a question's own options.
    Reply(PetitionId, usize),
    /// An answer in one's own words.
    Other(PetitionId),
    Discuss(PetitionId),
    /// The newest message, whose answer never finished, sent again as it was.
    Resend,
    /// The same message, back in the box.
    Rewrite,
    /// Why it was asked; on the Deck.
    Why(PetitionId),
    /// The files work changed, line by line.
    Changes(TaskId),
    /// The parts of work, each with what it waits for.
    ShowParts(TaskId),
    /// The talk that work came from.
    Talk(TaskId),
    /// Why work was done, and where a card led.
    WhyWork(TaskId),
    WhyCard(OfferId),
    /// The rest of `/help`.
    AllHelp,
    /// The words that came back are the answer, need changing, or were talk.
    Send,
    /// The verdict on the question they are about, and whether they go along with it.
    Verdict(Verdict, bool),
    Reword,
    JustTalk,
    /// A message whose model takes no pictures: asked of another, sent without, or changed.
    AskOther(usize),
    Unpictured,
    Rework,
    /// An option of a card, by its place there.
    Do(OfferId, usize),
    NotNow(OfferId),
    /// What can be done with a change to the World.
    Change(ProposalId, Pick),
    /// What is to become of the pages that a card about rules shows, as it showed them.
    Rule(Shown, OnPage),
    /// What a card only shows.
    Look(OfferId),
    /// The card about fonts: do it, or not now.
    Font(bool),
}

impl Choice {
    /// The card it is on: the choices of one card stand together.
    pub(crate) fn card(self) -> (u8, i64) {
        match self {
            Choice::Start(t)
            | Choice::Later(t)
            | Choice::Parts(t)
            | Choice::Continue(t)
            | Choice::Stop(t)
            | Choice::Open(t)
            | Choice::Again(t)
            | Choice::TalkOver(t)
            | Choice::Changes(t)
            | Choice::ShowParts(t)
            | Choice::Talk(t)
            | Choice::WhyWork(t) => (0, t.0),
            Choice::Do(o, _) | Choice::NotNow(o) | Choice::Look(o) | Choice::WhyCard(o) => (1, o.0),
            Choice::Resend | Choice::Rewrite => (5, 0),
            Choice::Reply(p, _) | Choice::Other(p) | Choice::Discuss(p) | Choice::Why(p) => {
                (2, p.0)
            }
            Choice::Send | Choice::Verdict(..) | Choice::Reword | Choice::JustTalk => (3, 0),
            Choice::Change(p, _) => (4, p.0),
            Choice::Font(_) => (6, 0),
            Choice::AskOther(_) | Choice::Unpictured | Choice::Rework => (7, 0),
            Choice::AllHelp => (8, 0),
            Choice::Rule(shown, _) => (9, shown.of.map_or(0, |p| p.0)),
        }
    }

    /// It does what a card proposes, so that a "yes" may be meant for it. Stopping work, reading
    /// about it and putting it off are always there and nobody proposed them.
    pub(crate) fn proposes(self) -> bool {
        matches!(
            self,
            Choice::Start(_)
                | Choice::Parts(_)
                | Choice::Continue(_)
                | Choice::Again(_)
                | Choice::Resend
                | Choice::Do(..)
                | Choice::Change(..)
                | Choice::Font(_)
                | Choice::AskOther(_)
        )
    }

    /// It takes the words of its card, so it counts only once they were on the screen.
    pub(crate) fn takes_words(self) -> bool {
        match self {
            Choice::Rule(_, pick) => pick != OnPage::Leave,
            Choice::Start(_)
            | Choice::Parts(_)
            | Choice::Reply(..)
            | Choice::Send
            | Choice::Verdict(..)
            | Choice::Do(..) => true,
            _ => false,
        }
    }

    /// It only shows something: nothing waits for it.
    pub(crate) fn reads(self) -> bool {
        matches!(
            self,
            Choice::Open(_)
                | Choice::Changes(_)
                | Choice::ShowParts(_)
                | Choice::Talk(_)
                | Choice::WhyWork(_)
                | Choice::WhyCard(_)
        )
    }
}

/// The arrows that put the cursor on a card's choices.
fn across(code: KeyCode) -> bool {
    matches!(code, KeyCode::Left | KeyCode::Right)
}

/// Where an arrow takes the cursor from choice `at`.
fn step(at: usize, code: KeyCode) -> usize {
    match code {
        KeyCode::Left | KeyCode::Up => at.saturating_sub(1),
        _ => at + 1,
    }
}

/// Offers with a choice in the conversation: the newest. `/start` takes any.
const OFFERS: usize = 6;

/// The commands a lone `/` lists. The others are found by their letters, and work the same.
const FIRST: [&str; 8] = [
    "/help",
    "/why ",
    MODELS,
    "/new",
    "/goal ",
    "/autonomy",
    "/budget",
    "/open ",
];

pub(crate) struct Console {
    /// A line that was refused and is still in the box: the reason shows, not the list.
    pub refused: Option<String>,
    pub line: Typed,
    /// What Esc just took out of the box: ↑ as the next key brings it back.
    pub wiped: Option<String>,
    pub prompt: Prompt,
    pub asides: Vec<Aside>,
    /// What Theseus says next is what `/help` says.
    helps: bool,
}

/// A row `/models` lists.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Listed<'a> {
    Alias(&'a Alias),
    Provider(&'a Provider),
    Way(Way),
    Model(&'a Model),
    /// An answer to a sign-in's question, and its label.
    Answer(&'a str, &'a Phrase),
}

impl Listed<'_> {
    /// What tells it from the other rows of its list.
    pub(crate) fn name(&self) -> String {
        match self {
            Listed::Alias(a) => a.name.clone(),
            Listed::Provider(p) => p.id.clone(),
            Listed::Way(way) => format!("{way:?}"),
            Listed::Model(m) => format!("{}/{}", m.provider, m.id),
            Listed::Answer(answer, _) => (*answer).to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WorldKey {
    Group(String),
    Concept(String),
}

#[derive(Default)]
pub(crate) struct WorldSel {
    pub at: Option<WorldKey>,
    pub closed: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum DeckKey {
    Petition(PetitionId),
    Proposal(ProposalId),
    /// A piece of work, with every run and step of it.
    Work(TaskId),
    /// What Theseus ran to answer in the conversation.
    Talk,
    /// What ran while it dreamt.
    Dreams,
    /// A goal that work serves, by a hash of its path.
    Goal(u64),
    /// A script that belongs to no work.
    Exec(ExecutionId),
}

/// Something the engine changed since the last look: it carries an arrival mark until it settles
/// (or, without motion, until a key is pressed while it is on screen).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Fresh {
    Entry(EntryId),
    Exec(ExecutionId),
    Run(RunId),
    Petition(PetitionId),
    Proposal(ProposalId),
}

/// How long an arrival mark takes to settle, in four steps.
const SETTLE: Duration = Duration::from_millis(1200);
const MARK: Duration = Duration::from_millis(300);
/// How long the frame lasts that clears the last step of something that moved.
const FRAME: Duration = Duration::from_millis(100);
/// The oars when nobody rows.
pub(crate) const OARS_REST: &str = "│││";
/// How long the oars stay in one place.
const BEAT: Duration = Duration::from_millis(250);
/// How often to ask after what does not say that it is done.
const BUSY: Duration = Duration::from_millis(20);
/// A running execution with no journal write for this long has gone quiet.
pub(crate) const QUIET_SECS: i64 = 600;

/// How long the ship takes to sail off once the first message is sent.
pub(crate) const CAST_OFF: Duration = Duration::from_millis(700);

/// Unix seconds now.
pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Where the conversation is scrolled to, and how the last frame laid it out.
#[derive(Default)]
pub(crate) struct ChatScroll {
    /// The first row on screen; `None` follows the newest.
    pub top: Option<usize>,
    /// The work that was picked, which the panel shows in place of its list.
    pub shows: Option<TaskId>,
    /// The first row the last frame drew, how many it had room for, and how many there are.
    pub at: usize,
    pub height: usize,
    pub rows: usize,
    /// Where each part of the talk began in it.
    pub spots: Vec<(crate::ui::chat::Spot, usize)>,
    /// The first row it showed, which is another than `at` on the way there, and where it was
    /// between two rows when.
    pub seen: usize,
    pub glides: Option<(f64, Instant)>,
    /// All rows of the last frame, while it glides ([`Tui::only_glides`]).
    pub kept: Option<Vec<crate::ui::chat::Said>>,
    /// The choice under the cursor, and whether the next frame must bring it into sight.
    pub pick: Option<Choice>,
    pub reveal: bool,
    /// The last frame had no room for that choice: it was scrolled past, or lines came.
    /// Or words it decides about were not on the screen yet ([`WasRead`]).
    pub hidden: bool,
    /// Enter was pressed for what was hidden, and the next frame goes on to it; and when.
    pub goes_on: bool,
    pub went_on: Option<Instant>,
    pub read: crate::ui::read::WasRead,
    /// The row that what is asked about the first goal begins at, below the talk, and what tells
    /// it from what was asked before ([`Tui::goal_card`]).
    pub goal_at: Option<(usize, (u8, i64))>,
    /// The aside that the next frame shows from its beginning, when what follows it is longer
    /// than the screen.
    pub from: Option<usize>,
    /// The row of the box on the opening screen: where it starts from when the ship sails off,
    /// and how many rows the ship has above.
    pub home_box: u16,
    pub home_sky: u16,
}

/// Seconds after which a third of a jump is left.
const GLIDE: f64 = 0.025;

impl ChatScroll {
    /// The first row to show on the way to `at`: a page goes by in a tenth of a second, so that
    /// the eye can follow. Keys are not held up by that: they go on from `at`.
    pub fn glide(&mut self, at: usize, may: bool) -> usize {
        // the first step is there with the key
        const BEGUN: f64 = 0.010;
        let (to, page) = (at as f64, self.height as f64);
        let left = match self.glides.take().filter(|_| may) {
            Some((from, when)) => (from - to) * (-when.elapsed().as_secs_f64() / GLIDE).exp(),
            None if may && at.abs_diff(self.seen) > 1 => {
                (self.seen as f64 - to).clamp(-page, page) * (-BEGUN / GLIDE).exp()
            }
            None => 0.0,
        };
        self.seen = at;
        if left.abs() >= 0.5 {
            self.seen = (to + left).round() as usize;
            self.glides = Some((to + left, Instant::now()));
        }
        self.seen
    }
}

/// What the Log's cursor is on: a logbook entry, a change of the World by its commit, or work
/// that ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LogKey {
    Entry(EntryId),
    Change(String),
    Ended(TaskId),
}

#[derive(Default)]
pub(crate) struct LogSel {
    /// `None`: the default watch (the last night watch, the morning report).
    pub watch: Option<(String, Watch)>,
    pub entry: Option<LogKey>,
    pub cite: usize,
    /// All that the entry under the cursor cites can be gone through.
    pub unfolded: bool,
    /// The columns of the list as it was last drawn, and how many rows of citations unfold there.
    pub width: usize,
    pub rows: usize,
    /// How far the entry under the cursor is read, where it is longer than the window.
    pub scroll: usize,
    /// How many of its rows stand above and below the window.
    pub over: (usize, usize),
    /// Entries that arrived while the TUI ran and have not been on screen yet.
    pub unseen: BTreeSet<EntryId>,
}

/// The watches of a snapshot and as many changes of the World, up to that last one.
struct Watches {
    of: Weak<Snapshot>,
    changes: (usize, Option<String>),
    all: Rc<Vec<WatchGroup>>,
}

/// Who looks at the ledger and the World.
enum Looks {
    /// This thread, whenever it is asked to.
    Here(Box<Eyes>),
    /// One of its own. What it saw comes to the loop that runs the bridge.
    Aside(LooksAside),
}

/// The TUI without a terminal: feed it keys, let it render into any ratatui frame. [`crate::run`]
/// drives one with crossterm; tests drive one with `TestBackend`.
pub struct Tui {
    pub(crate) bridge: Engine,
    pub(crate) palette: Palette,
    pub(crate) mode: ColorMode,
    pub(crate) renderer: Renderer,
    pub(crate) motion: bool,
    /// The language the bridge speaks now (`speech.rs`).
    pub(crate) lang: Lang,
    pub(crate) speech: Speech,
    poll: Duration,
    started: Instant,
    last_poll: Option<Instant>,
    /// Something on screen changed since the last frame.
    pub(crate) dirty: bool,
    /// The shield as it was last looked at: it can be turned from elsewhere.
    shielded: bool,
    /// What the clock had moved in the last frame ([`Tui::steps`]).
    drawn_steps: (u128, u128, i64),
    /// How many steps the light over the names of work had gone in it.
    pub(crate) drawn_glint: u128,
    pub(crate) light: Light,
    /// Where a test wants the light.
    #[cfg(test)]
    pub(crate) glint_at: Option<u128>,
    /// The last frame has oars in it.
    pub(crate) oars_shown: Cell<bool>,
    /// The last frame has the name of work in it that light goes over.
    pub(crate) glint_shown: Cell<bool>,
    /// A readable ledger has been seen: what changes after that is news.
    loaded: bool,
    pub(crate) fresh: BTreeMap<Fresh, Instant>,
    /// Marks drawn in the last frame.
    pub(crate) shown: RefCell<BTreeSet<Fresh>>,
    /// One line on the footer until the next key: why a key did nothing, or what it did.
    /// `true`: in the thread colour.
    pub(crate) notice: Option<(String, bool)>,
    /// Unopened results, oldest first. The reports themselves stay in their talks.
    pub(crate) results: Vec<TaskId>,
    /// Ctrl+C was pressed with something to lose; a second one quits.
    quitting: bool,
    /// The answer being given was told to stop.
    pub(crate) hushed: bool,
    /// Who works, as last seen, and what of that the locks beside the ledger said.
    pub(crate) sea: Sea,
    pub(crate) locks: Sea,
    /// Tasks begun that nobody has, since when.
    pub(crate) idle: BTreeMap<TaskId, Instant>,
    /// Those of them that were left, and not only between two hands.
    pub(crate) left: BTreeSet<TaskId>,
    /// What the work in the talk changed.
    pub(crate) changed: Changed,
    /// How the long texts of the conversation break into rows.
    pub(crate) wrapped: RefCell<crate::ui::chat::Wrapped>,

    pub(crate) world_root: PathBuf,
    world_print: Print,
    pub(crate) bundle: Bundle,
    pub(crate) world_error: Option<String>,
    /// Files of the World that Theseus goes on without, and what is wrong with each.
    pub(crate) broken: Vec<Phrase>,
    /// What the World was last called, for when its page cannot be read.
    pub(crate) titled: Option<String>,
    looks: Looks,
    /// The last look that came.
    pub(crate) came: u64,
    /// Another process was answering at the last look.
    others: bool,
    /// The ledger, to ask after one record. What the screen shows of it is in `snap`.
    pub(crate) reader: Reader,
    pub(crate) snap: Arc<Snapshot>,
    /// The World's history.
    pub(crate) git: Git,
    /// The pages open over a view.
    pub(crate) sheets: Sheets,
    /// The pieces of work among the open pages.
    pub(crate) sessions: BTreeMap<TaskId, Session>,
    /// Who reads what they show; `None`: this thread.
    pub(crate) pages: Option<Pages>,
    /// Until then the screen stays as it was: a command is about to open a page, and the talk
    /// that lies between would only flash.
    pub(crate) still: Option<Instant>,
    /// What each piece of work is at now, and since when.
    pub(crate) doing: Doing,
    /// What the panel and the line beside the talk tell of, and the ends of work the sovereign has
    /// seen.
    pub(crate) underway: Underway,
    /// Where the last frame told of it.
    pub(crate) place: Place,
    /// Something of that is new since the engine was last heard.
    news: bool,
    pub(crate) seen_ends: BTreeSet<TaskId>,

    /// When the thread began to run from the ship to the box. `None`: it is there.
    pub(crate) opening: Option<(Instant, Duration)>,
    /// When the first message sent the ship off.
    pub(crate) cast_off: Option<Instant>,
    pub(crate) view: View,
    pub(crate) console: Console,
    /// The example under the cursor on the opening screen.
    pub(crate) example: Option<usize>,
    /// The line about fonts there.
    pub(crate) fonts: FontLine,
    /// The command under the cursor in the list `/` opens.
    pub(crate) command: usize,
    /// The arrows chose it, rather than what was typed.
    commanded: bool,
    pub(crate) chat: ChatScroll,
    /// The answer being given, as far as it is on screen.
    pub(crate) speaking: Option<Speaking>,
    /// All of it that was heard.
    voice: Voice,
    /// It is over, and stays on screen until this look brings it from the ledger.
    ending: Option<u64>,
    /// Another process is answering.
    pub(crate) elsewhere: bool,
    /// Why options of open cards make no sense now, by card and place.
    pub(crate) moot: BTreeMap<(OfferId, usize), Phrase>,
    /// Open offers, and whether the crew of each only plans.
    pub(crate) planners: BTreeMap<TaskId, bool>,
    /// The engine said something while another view was open.
    pub(crate) unread: bool,
    /// The last message the bridge was asked to answer that a crew had left.
    passed_on: i64,
    pub(crate) world: WorldSel,
    pub(crate) deck: Option<DeckKey>,
    /// The choice picked on the card under the Deck's cursor. `None`: nothing yet, as in the talk.
    pub(crate) answer: Option<Choice>,
    /// The question under that cursor, if the last frame showed it and its options whole.
    pub(crate) deck_whole: Option<PetitionId>,
    /// Petitions answered from this Deck: they stay as receipts until the Deck is left.
    pub(crate) answered: Vec<PetitionId>,
    pub(crate) proposals: ProposalSel,
    /// The rules the sovereign keeps, and the pages that say otherwise.
    pub(crate) kept: Kept,
    /// Petitions answered from this screen: the conversation shows how already.
    pub(crate) given: BTreeSet<PetitionId>,
    /// Words that may be an answer, waiting for the sovereign to say so.
    pub(crate) held: Option<Held>,
    /// The pictures whose tags are in the box.
    pub(crate) attached: Attachments,
    /// What was pasted into the box, piece by piece.
    pub(crate) pasted: Vec<String>,
    /// Questions that words other than their options are not asked about any more.
    pub(crate) talked: BTreeSet<PetitionId>,
    /// The line of the talk whose card a "yes" lit.
    pub(crate) nodded: Option<i64>,
    /// When a "yes" lit the button that is picked.
    pub(crate) lit: Option<Instant>,
    /// What was typed for each prompt and set aside with Esc.
    pub(crate) drafts: BTreeMap<Prompt, String>,
    pub(crate) log: LogSel,
    /// The first goal, once it was talked over while this TUI ran.
    pub(crate) first_goal: Option<FirstGoal>,
    /// What was typed before there is a goal, until it is said whether it is one.
    pub(crate) opener: Option<Opener>,
    /// The ledger was looked at once.
    pub(crate) opened: bool,
    /// The folder the ship was found in.
    pub(crate) project: Option<String>,
    /// Why nothing can start on this branch, and the World's files when that was asked.
    pub(crate) adrift: Option<Phrase>,
    world_asked: Print,
    /// The models as the engine last said they stand; `None`: it has not said yet.
    pub(crate) roster: Option<Arc<Roster>>,
    /// The window of the last frame had no room for the bridge.
    pub(crate) small: bool,
    /// What a filter looks at in each of its models, made once: there are many.
    searched: Vec<String>,
    /// `/models`. While it is open the box and the keys are its own.
    pub(crate) connect: Connect,
    /// `/models` opened because no model could take what is in the box: it is sent once one can.
    unsent: bool,
    /// The file of models could not be read, and now it can.
    mended: bool,
    pub(crate) ground: Ground,
    pub(crate) pictures: Pictures,
    /// Something from outside changed what a key does (`aim.rs`).
    pub(crate) turned: Option<Turned>,
    /// The question Shift+Tab asks before yolo.
    pub(crate) before_yolo: BeforeYolo,
    /// The terminal, while the bridge runs on one and nobody is at it.
    pub(crate) stage: Option<Box<Stage>>,
    /// The words in the box are on their way.
    pub(crate) sending: bool,
    kept_watches: RefCell<Option<Watches>>,
    /// What the box will hold once all that is typed already has come to it.
    pub(crate) ahead: Option<Typed>,
}

impl Tui {
    pub fn new(opts: TuiOptions) -> io::Result<Tui> {
        let bundle = load(&opts.world).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("the World at {}: {e}", opts.world.display()),
            )
        })?;
        let pictures = Pictures::new(&opts.world);
        let print = fingerprint(&opts.world);
        let mut tui = Tui {
            bridge: opts.bridge,
            palette: opts.palette,
            mode: opts.color.unwrap_or_else(ColorMode::detect),
            renderer: opts.renderer,
            motion: opts.motion,
            lang: Lang::default(),
            speech: Speech::new(opts.language, opts.locale),
            poll: opts.poll,
            started: Instant::now(),
            last_poll: None,
            dirty: true,
            shielded: false,
            drawn_steps: Default::default(),
            drawn_glint: 0,
            light: Light::default(),
            #[cfg(test)]
            glint_at: None,
            oars_shown: Cell::new(false),
            glint_shown: Cell::new(false),
            loaded: false,
            fresh: BTreeMap::new(),
            shown: RefCell::default(),
            notice: None,
            results: Vec::new(),
            quitting: false,
            hushed: false,
            sea: Sea::default(),
            locks: Sea::default(),
            idle: BTreeMap::new(),
            left: BTreeSet::new(),
            changed: Changed::default(),
            wrapped: RefCell::default(),
            world_print: print,
            looks: Looks::Here(Box::new(Eyes::new(
                &opts.world,
                print,
                bundle.clone(),
                &opts.ledger,
            ))),
            came: 0,
            others: false,
            git: Git::new(opts.world.clone()),
            sheets: Sheets::default(),
            sessions: BTreeMap::new(),
            pages: None,
            still: None,
            doing: Doing::new(),
            underway: Underway::default(),
            place: Place::default(),
            news: false,
            seen_ends: BTreeSet::new(),
            world_root: opts.world,
            bundle,
            world_error: None,
            broken: Vec::new(),
            titled: None,
            reader: Reader::new(&opts.ledger),
            snap: Arc::default(),
            opening: (opts.splash && opts.motion).then(|| (Instant::now(), opts.opening)),
            cast_off: None,
            view: View::Chat,
            console: Console {
                refused: None,
                line: Typed::default(),
                wiped: None,
                prompt: Prompt::Say,
                asides: Vec::new(),
                helps: false,
            },
            example: None,
            fonts: FontLine::default(),
            command: 0,
            commanded: false,
            chat: ChatScroll::default(),
            speaking: None,
            voice: Voice::default(),
            ending: None,
            elsewhere: false,
            moot: BTreeMap::new(),
            planners: BTreeMap::new(),
            unread: false,
            passed_on: 0,
            world: WorldSel::default(),
            deck: None,
            answer: None,
            deck_whole: None,
            answered: Vec::new(),
            proposals: ProposalSel::default(),
            kept: Kept::default(),
            given: BTreeSet::new(),
            held: None,
            attached: Attachments::default(),
            pasted: Vec::new(),
            talked: BTreeSet::new(),
            nodded: None,
            lit: None,
            drafts: BTreeMap::new(),
            log: LogSel::default(),
            first_goal: None,
            opener: None,
            opened: false,
            project: opts.project,
            adrift: None,
            world_asked: Default::default(),
            roster: None,
            small: false,
            searched: Vec::new(),
            connect: Connect::new(),
            unsent: false,
            mended: false,
            ground: Ground::default(),
            pictures,
            turned: None,
            before_yolo: BeforeYolo::default(),
            stage: None,
            sending: false,
            kept_watches: RefCell::default(),
            ahead: None,
        };
        tui.refresh();
        tui.hear_past();
        Ok(tui)
    }

    /// Draws pictures with what the terminal said it can do. Without it they are drawn in ink.
    pub(crate) fn draw_with(&mut self, picker: Picker) {
        self.pictures.draw_with(picker, self.motion);
    }

    /// How a picture is drawn now.
    pub(crate) fn look(&self) -> Look {
        Look {
            renderer: self.renderer,
            palette: self.palette,
            mode: self.mode,
        }
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub(crate) fn ink(&self) -> Ink {
        Ink::new(self.palette, self.mode)
    }

    /// The opening scene's time. Still when motion is off.
    pub(crate) fn t(&self) -> f64 {
        if self.motion {
            self.started.elapsed().as_secs_f64() * 0.83
        } else {
            1.2
        }
    }

    /// The oars beside what is running: they row only while a crew does.
    pub(crate) fn oars(&self) -> &'static str {
        if !(self.motion && (self.rowing() || self.speaking.is_some())) {
            return OARS_REST;
        }
        self.oars_shown.set(true);
        let beat = self.started.elapsed().as_millis() / BEAT.as_millis() % 4;
        ["╲╲╲", "│││", "╱╱╱", "│││"][beat as usize]
    }

    /// How many steps the light over the names of work has gone. One clock for all of them, so that
    /// the same name in two places is lit in the same place.
    pub(crate) fn glint_step(&self) -> u128 {
        #[cfg(test)]
        if let Some(at) = self.glint_at {
            return at;
        }
        self.started.elapsed().as_nanos() / GLINT.as_nanos()
    }

    /// The opening screen: nothing has been said yet, and nothing waits for an answer.
    pub(crate) fn at_home(&self) -> bool {
        self.view == View::Chat
            && self.console.asides.is_empty()
            && self.snap.talk.lines.is_empty()
            && self.first_goal.is_none()
            && self.opener.is_none()
            && !self.attached.waits()
            && self.left_elsewhere().is_empty()
            && self.parts_to_start().is_empty()
            && self.needs_you() == 0
            && self.font_card().is_none()
    }

    /// What a first message can be.
    pub(crate) fn examples(&self) -> [&'static str; 3] {
        match self.is_blank() {
            true => first_examples(self.lang),
            false => examples(self.lang),
        }
    }

    /// The box has the keys: something is typed, or it holds an answer or a correction. When
    /// not, letters still go to it, and the other keys move the view.
    pub(crate) fn typing(&self) -> bool {
        !self.console.line.text.is_empty() || !self.console.prompt.is_open()
    }

    /// The commands that match what is typed, while a command is being typed.
    pub(crate) fn commands(&self) -> Vec<(&'static str, &'static str)> {
        let c = &self.console;
        // the question before yolo stands where they would
        if self.before_yolo.asking.is_some() {
            return Vec::new();
        }
        if self.before_models().is_some() {
            return vec![(MODELS, self.lang.cmd.models)];
        }
        let refused = c.refused.as_ref() == Some(&c.line.text);
        if !c.prompt.talks() || !c.line.text.starts_with('/') || refused {
            return Vec::new();
        }
        let lone = c.line.text == "/";
        self.all_commands(self.lang)
            .into_iter()
            .filter(|(name, _)| name.starts_with(&c.line.text))
            .filter(|(name, _)| !lone || FIRST.contains(name))
            .collect()
    }

    /// How many commands a lone `/` leaves out.
    pub(crate) fn commands_unlisted(&self) -> usize {
        match self.commands().len() {
            listed if listed > 0 && self.console.line.text == "/" => {
                self.all_commands(self.lang).len() - listed
            }
            _ => 0,
        }
    }

    pub(crate) fn all_commands(&self, lang: Lang) -> Vec<(&'static str, &'static str)> {
        // help comes first: on a small screen the list is longer than what shows
        let mut all = vec![
            ("/help", lang.cmd.help),
            ("/help all", lang.cmd.help_all),
            ("/why ", lang.cmd.why),
            (MODELS, lang.cmd.models),
        ];
        let others = sheet::COMMANDS.iter().chain(self.bridge.commands());
        all.extend(others.map(|(name, what)| (*name, what(lang))));
        all.push(("/proposals", lang.cmd.proposals));
        all.push(("/open ", lang.cmd.open));
        all
    }

    /// How long an execution at work has gone without a journal write, once that is past
    /// [`QUIET_SECS`]: it works on something long.
    pub(crate) fn quiet(&self, e: &Exec) -> Option<i64> {
        silent(e.last_call.max(e.started).filter(|_| self.live(e)))
    }

    pub(crate) fn rowing(&self) -> bool {
        self.working() > 0 || self.can_stop(DeckKey::Talk)
    }

    /// Something moves on screen: the opening scene, the ship sailing off, the oars while the
    /// crew rows, an arrival settling (and the one frame after, which clears its last step).
    pub fn animating(&self) -> bool {
        self.motion
            && ((!self.connect.is_open()
                && (self.at_home() || self.first_goal.as_ref().is_some_and(FirstGoal::moves)))
                || self
                    .cast_off
                    .is_some_and(|at| at.elapsed() < CAST_OFF + FRAME)
                || self.rowing()
                || self.speaking.is_some()
                || self.fresh.values().any(|at| at.elapsed() < SETTLE + FRAME))
    }

    /// Something on screen moves with every frame.
    fn flows(&self) -> bool {
        let shown = self.speaking.as_ref().map_or(0, |s| s.text.len());
        let scene = !self.connect.is_open()
            && (self.at_home() || self.first_goal.as_ref().is_some_and(FirstGoal::moves));
        let sails = |at: Instant| at.elapsed() < CAST_OFF + FRAME;
        let glides = self.chat.glides.is_some() && self.view == View::Chat;
        self.motion && (scene || self.cast_off.is_some_and(sails))
            || glides
            || self.voice.flows(shown)
    }

    /// The talk is on the way of a jump, and nothing else on screen is another than it was in the
    /// last frame.
    pub(crate) fn only_glides(&self) -> bool {
        let shown = self.speaking.as_ref().map_or(0, |s| s.text.len());
        self.chat.glides.is_some()
            && !self.dirty
            && self.steps() == self.drawn_steps
            && !self.voice.flows(shown)
            && self.first_goal.is_none()
            && self.cast_off.is_none()
    }

    /// Oars are on the screen, and they row.
    fn beating(&self) -> bool {
        self.oars_shown.get() && self.motion && (self.rowing() || self.speaking.is_some())
    }

    /// The frame is drawn: whether oars and lit names are in it is known only now.
    pub(crate) fn beats(&mut self) {
        if !self.beating() {
            self.drawn_steps.0 = 0;
        }
        if !self.counts_minutes() {
            self.drawn_steps.2 = 0;
        }
    }

    /// Light goes over the name of work on the screen.
    pub(crate) fn glinting(&self) -> bool {
        self.glint_shown.get() && self.motion
    }

    /// The light has gone on since the last frame, and nothing else on the screen has.
    pub(crate) fn only_glints(&self) -> bool {
        self.glinting() && !self.dirty && !self.flows() && self.steps() == self.drawn_steps
    }

    /// Something on the screen is told in minutes, or rests once nothing was heard of it for some.
    fn counts_minutes(&self) -> bool {
        use theseus_ledger::Status::{Parked, Running};
        let counts = |e: &Exec| matches!(e.status, Running | Parked);
        self.glinting() || self.snap.execs.iter().any(counts)
    }

    /// What of the screen the clock moves in steps: the oars, the marks of what came, and the
    /// minutes that work under way has taken. The light over its names is apart: [`Tui::only_glints`].
    fn steps(&self) -> (u128, u128, i64) {
        let oars = match self.beating() {
            true => self.started.elapsed().as_millis() / BEAT.as_millis(),
            false => 0,
        };
        let step = |at: &Instant| (at.elapsed().as_millis() / MARK.as_millis()).min(4);
        let marks = match self.motion {
            true => self.fresh.values().map(step).sum(),
            false => 0,
        };
        let minute = match self.counts_minutes() {
            true => now() / 60,
            false => 0,
        };
        (oars, marks, minute)
    }

    /// Whether the screen needs drawing: something changed, something moves, or the clock moved
    /// something on. At rest nothing is drawn.
    pub fn needs_draw(&self) -> bool {
        if self.stands_still().is_some() {
            return false;
        }
        let glints = self.glinting() && self.glint_step() != self.drawn_glint;
        self.dirty || glints || self.flows() || self.steps() != self.drawn_steps
    }

    /// For how long the screen stays as it was.
    fn stands_still(&self) -> Option<Duration> {
        let left = self.still?.saturating_duration_since(Instant::now());
        (!left.is_zero()).then_some(left)
    }

    /// The next frame is drawn whatever happens (the terminal was resized).
    pub fn touch(&mut self) {
        self.dirty = true;
    }

    pub(crate) fn drawn(&mut self) {
        self.dirty = self.pictures.next_frame();
        self.drawn_steps = self.steps();
        self.drawn_glint = self.glint_step();
        self.aim_drawn();
    }

    /// The arrival mark for `f` in this frame: `█▓▒░` as it settles, or `•` until seen when
    /// nothing moves.
    pub(crate) fn mark(&self, f: Fresh) -> Option<char> {
        let at = self.fresh.get(&f)?;
        self.shown.borrow_mut().insert(f);
        if !self.motion {
            return Some('•');
        }
        let step = at.elapsed().as_millis() / MARK.as_millis();
        ['█', '▓', '▒', '░'].get(step as usize).copied()
    }

    /// How long the event loop may sleep if nothing wakes it: until the clock moves something on
    /// screen, or until the engine is asked again what it has to say.
    pub fn wait(&self) -> Duration {
        let poll = self
            .last_poll
            .map_or(Duration::ZERO, |at| self.poll.saturating_sub(at.elapsed()));
        let busy = self.git.busy()
            || self.connect.job().is_some()
            || self.making_pictures()
            || self.pictures.pending();
        let wait = self.next_step().min(poll);
        match busy {
            true => wait.min(BUSY),
            false => wait,
        }
    }

    /// Until the clock moves something on screen; not at all if there is something to draw, and
    /// for a while if nothing moves.
    pub(crate) fn next_step(&self) -> Duration {
        if self.needs_draw() {
            return Duration::ZERO;
        }
        let mut wait = self.pictures.due().unwrap_or(self.poll).min(self.poll);
        wait = wait.min(self.stands_still().unwrap_or(wait));
        let mut step = |since: Instant, every: Duration| {
            let over = (since.elapsed().as_micros() % every.as_micros()) as u64;
            wait = wait.min(every.saturating_sub(Duration::from_micros(over)));
        };
        if self.motion {
            if self.beating() {
                step(self.started, BEAT);
            }
            if self.glinting() {
                step(self.started, GLINT);
            }
            self.fresh.values().for_each(|at| step(*at, MARK));
        }
        wait
    }

    /// From now on the engine works on a thread of its own and another looks at the ledger and the
    /// World, which tell `told` of what is new, and an answer flows in.
    pub(crate) fn go_aside(&mut self, told: Sender<Woke>) -> io::Result<()> {
        self.bridge.go_aside(told.clone())?;
        let world = self.bundle.clone();
        let eyes = Eyes::new(
            &self.world_root,
            self.world_print,
            world,
            self.reader.path(),
        );
        self.pages = Some(Pages::new(self.reader.path(), told.clone())?);
        self.looks = Looks::Aside(LooksAside::new(eyes, told)?);
        Ok(())
    }

    /// Nobody looks at the ledger any more. The screen stays, and says that it is old.
    pub(crate) fn blind(&mut self) {
        self.reader.health = Health::Error(Phrase::of(|l| l.app.ledger_broke));
        self.came = u64::MAX;
        self.dirty = true;
    }

    /// It is time to hear the engine again.
    fn is_due(&self) -> bool {
        self.last_poll.is_none_or(|at| at.elapsed() >= self.poll)
    }

    pub fn refresh_if_due(&mut self) {
        self.dirty |= self.pictures.arrived();
        let shielded = self.bridge.shield();
        self.dirty |= std::mem::replace(&mut self.shielded, shielded) != shielded;
        self.hear_voice();
        self.hear_git();
        self.hear_pictures();
        let (due, job) = (self.is_due(), self.connect.job().is_some());
        match self.looks {
            Looks::Here(_) if due => self.refresh(),
            Looks::Aside(_) if due || job || self.bridge.curious() => {
                self.last_poll = Some(Instant::now());
                if self.bridge.round(false).is_none() {
                    self.outside(Tui::hear_engine);
                }
            }
            _ if job => self.listen(),
            _ => {}
        }
    }

    /// Hears the answer that is being given.
    fn hear_voice(&mut self) {
        if self.ending.is_some_and(|look| look > self.came) {
            return;
        }
        let (heard, now) = (self.bridge.speaking(), Instant::now());
        let ended = self.ending.take().is_some();
        if heard != self.voice.heard || ended {
            let len = |s: &Option<Speaking>| s.as_ref().map_or(0, |s| s.text.len());
            // an answer that ends is in the ledger: read it now, so that it never blinks out
            let over = self.voice.heard.is_some()
                && (heard.is_none() || len(&heard) < len(&self.voice.heard));
            self.dirty = true;
            if over {
                self.hushed = false;
                self.speaking = self.voice.heard.take();
                self.voice.ends();
                if let Looks::Aside(eyes) = &mut self.looks {
                    self.ending = Some(eyes.ask());
                    self.bridge.round(true);
                    return;
                }
                self.speaking = heard.clone();
                self.refresh();
            }
            match heard {
                Some(heard) => {
                    let shown = match &mut self.speaking {
                        Some(s) if heard.text.starts_with(&s.text) => {
                            s.looking = heard.looking;
                            s.text.len()
                        }
                        shown => {
                            *shown = Some(Speaking {
                                text: String::new(),
                                looking: heard.looking,
                            });
                            0
                        }
                    };
                    self.voice.hear(heard, shown, now);
                }
                None => {
                    self.speaking = None;
                    self.hushed = false;
                }
            }
        }
        self.flow();
    }

    /// How much of the answer that is being given is on screen, if its end is in view.
    pub(crate) fn says(&self) -> usize {
        let in_view = self.view == View::Chat && self.chat.top.is_none();
        let said = self.speaking.as_ref().filter(|_| in_view);
        said.map_or(0, |s| s.text.len())
    }

    /// Shows as much of what was heard as is due by now.
    pub(crate) fn flow(&mut self) {
        let at_once = !self.motion || matches!(self.looks, Looks::Here(_));
        if let (Some(shown), Some(heard)) = (&mut self.speaking, &self.voice.heard) {
            let to = match at_once {
                true => heard.text.len(),
                false => self.voice.upto(Instant::now()),
            };
            if let Some(more) = heard
                .text
                .get(shown.text.len()..to)
                .filter(|m| !m.is_empty())
            {
                shown.text.push_str(more);
                self.dirty = true;
            }
        }
    }

    /// Hears how the models stand and what the background jobs of `/models` say.
    fn listen(&mut self) {
        if let Some(roster) = self.bridge.roster() {
            // the list may have another order now: its cursor stays on what it was on
            let on = self.listed().get(self.connect.pick).map(Listed::name);
            self.searched = roster.models.iter().map(Model::searched).collect();
            self.mended |= self.unread().is_some() && roster.unread.is_none();
            self.roster = Some(roster);
            let to = self.listed().iter().position(|l| Some(l.name()) == on);
            self.connect.pick = to.unwrap_or(self.connect.pick);
            self.provider_first();
            self.dirty = true;
        }
        for (job, heard) in self.bridge.heard() {
            self.drive(Did::Heard(job, heard));
            self.dirty = true;
        }
    }

    /// The file of models can be read again: what waited for that goes on, a message or an
    /// agreement. Where no model can be called yet, `/models` stays open and it waits for that.
    fn go_on_mended(&mut self) {
        if !std::mem::take(&mut self.mended) || self.blocked().is_some() {
            return;
        }
        let agreeing = self
            .first_goal
            .as_ref()
            .is_some_and(|f| f.agreeing.is_some());
        // `/models` lay open to say what was wrong; a step further on it is being used
        if !(self.unsent || agreeing) || self.connect.step != Step::Aliases {
            return;
        }
        self.drive(Did::Cancel);
        self.notice = None;
        if std::mem::take(&mut self.unsent) {
            self.submit();
        }
        self.connected(true);
    }

    /// Takes what git's threads have read.
    fn hear_git(&mut self) {
        let (news, pages) = self.git.heard();
        self.git.ask();
        self.dirty |= news || !pages.is_empty();
        for read in pages {
            self.page_read(read);
        }
    }

    /// Looks at the ledger and the Canon now, and hears the engine.
    pub fn refresh(&mut self) {
        // who asked goes on with what there was if this takes longer
        const MOST: Duration = Duration::from_millis(500);
        self.last_poll = Some(Instant::now());
        let look = match &mut self.looks {
            Looks::Here(eyes) => {
                let seen = eyes.look();
                return self.see(seen);
            }
            Looks::Aside(eyes) => eyes.ask(),
        };
        let round = self.bridge.round(true);
        let until = Instant::now() + MOST;
        while self.came < look || round.is_some_and(|n| !self.bridge.answered(n)) {
            let news = |w: &Woke| matches!(w, Woke::Look(_) | Woke::Round(_) | Woke::Died(_));
            match self.meanwhile(Some(until), news) {
                Some(w) => self.hear_of(w),
                None => break,
            }
        }
    }

    /// Has the ledger and the World looked at once more. The look that shows how they stand now.
    pub(crate) fn look_again(&mut self) -> u64 {
        match &mut self.looks {
            Looks::Aside(eyes) => eyes.ask(),
            Looks::Here(eyes) => {
                let seen = eyes.look();
                self.see(seen);
                self.came
            }
        }
    }

    /// Takes in what a thread of the bridge says.
    pub(crate) fn hear_of(&mut self, news: Woke) {
        match news {
            Woke::Look(look) => self.outside(|tui| tui.see(*look)),
            Woke::Round(round) => {
                self.bridge.hears(*round);
                self.outside(Tui::hear_engine);
            }
            Woke::Page(read) => self.outside(read),
            Woke::Died(LEDGER) => self.blind(),
            Woke::Died(PAGES) => {
                // from now on they are read here, which is slower and no worse
                self.pages = None;
                self.sessions.values_mut().for_each(Session::forget);
                self.read_on();
            }
            Woke::Died(ENGINE) => {
                self.bridge.broke();
                self.hear(Err(broke()));
                self.dirty = true;
            }
            _ => {}
        }
    }

    /// Takes in what a look at the ledger and the World brought, and hears the engine.
    pub(crate) fn see(&mut self, seen: Seen) {
        self.came = self.came.max(seen.answers);
        let news = seen.world.is_some() || seen.ledger.is_some() || seen.doing.is_some();
        if let Some((print, world)) = seen.world {
            self.world_print = print;
            self.dirty = true;
            match world {
                Ok(b) => {
                    self.bundle = b;
                    self.planners.clear();
                    self.world_error = None;
                }
                Err(e) => self.world_error = Some(e),
            }
        }
        self.git.stands(seen.head);
        self.others = seen.elsewhere;
        self.locks = seen.sea;
        let health = self.reader.health.clone();
        self.reader.as_found(seen.health);
        if let Some(read) = seen.ledger {
            let snap = read.snap;
            if self.loaded {
                self.arrivals(read.fresh);
                // Compare task states rather than the visible lines: switching talks
                // must neither replay old reports nor misroute a simultaneous end.
                let elsewhere = |t: &crate::reader::Task| {
                    t.parent != snap.talk.id && t.parent.is_some_and(|p| snap.talks.contains(&p))
                };
                self.results
                    .retain(|id| snap.task(*id).is_some_and(elsewhere));
                for t in snap.tasks.iter().filter(|t| elsewhere(t)) {
                    if matches!(
                        t.status,
                        TaskStatus::Done
                            | TaskStatus::Partial
                            | TaskStatus::Blocked
                            | TaskStatus::Failed
                    ) && self
                        .snap
                        .task(t.id)
                        .is_none_or(|old| old.status != t.status)
                        && !self.results.contains(&t.id)
                    {
                        self.results.push(t.id);
                    }
                }
            }
            let tail = self.log_tail();
            let shows = self.asked_to_see(&snap);
            if self.loaded && snap.talk != self.snap.talk {
                self.unread |= self.view != View::Chat && !snap.talk.lines.is_empty();
                if snap.talk.id != self.snap.talk.id && self.snap.talk.id.is_some() {
                    // a new conversation: what was said beside the last one goes with it
                    self.console.asides.clear();
                    self.first_goal = self.first_goal.take().filter(|f| !f.g.is_over());
                    if let Some(f) = &mut self.first_goal {
                        f.afresh();
                    }
                    self.chat = ChatScroll::default();
                }
            }
            self.snap = snap;
            if !self.loaded {
                self.seen_ends = known(&self.snap);
            }
            self.changed = read.changed;
            self.read_on();
            if let Some(group) = tail {
                self.follow(&group);
            }
            self.dirty = true;
            if let Some(line) = shows {
                self.show(&line);
            }
            if let Some(left) = self.snap.talk.left().filter(|id| *id > self.passed_on) {
                self.passed_on = left;
                self.bridge.answer_left();
            }
        } else if seen.wrote && !self.sessions.is_empty() {
            self.read_on();
        }
        if let Some(doing) = seen.doing {
            self.doing = doing;
            self.dirty = true;
        }
        self.weigh_rules(seen.rules);
        if self.ending.is_some_and(|look| look <= self.came) {
            // what was said is on record now
            self.hear_voice();
        }
        self.loaded |= self.reader.health == Health::Ok;
        self.dirty |= self.reader.health != health;
        self.news |= news;
        self.hear_engine();
    }

    /// Hears what the engine and git have to say about what was seen.
    fn hear_engine(&mut self) {
        self.feel_ground();
        self.hear_git();
        if self.view == View::Log {
            self.git.look();
        }
        let changed = !self.opened || self.world_asked != self.world_print;
        self.world_asked = self.world_print;
        if let Some((adrift, trouble)) = self.bridge.world(changed, self.is_blank()) {
            self.adrift = adrift;
            self.inspect_world(trouble);
            self.dirty = true;
        }
        let elsewhere = self.speaking.is_none() && self.others;
        self.dirty |= elsewhere != self.elsewhere;
        self.elsewhere = elsewhere;
        let turned = self.look_out();
        self.dirty |= turned;
        let news = std::mem::take(&mut self.news);
        self.tell_underway(turned || news);
        self.weigh_cards();
        self.find_planners();
        self.watch_first_goal();
        self.return_held();
        self.opened = true;
        for news in self.bridge.news() {
            if news.as_ref().is_ok_and(Phrase::is_empty) {
                continue;
            }
            self.hear(news);
            self.rules_heard();
            self.unread |= self.view != View::Chat;
            self.dirty = true;
        }
        self.listen();
        self.go_on_mended();
        self.go_on_grounded();
        self.hear_fonts();
        self.hear_language();
        if self.motion {
            let before = self.fresh.len();
            self.fresh.retain(|_, at| at.elapsed() < SETTLE);
            self.dirty |= self.fresh.len() != before;
        }
    }

    /// The World's own page is there and cannot be read.
    pub(crate) fn world_page_broken(&self) -> bool {
        self.bundle.broken_page().is_some()
    }

    /// Notes what the World is called and which of its files are left out.
    fn inspect_world(&mut self, trouble: Vec<(String, Phrase)>) {
        let world = self.bundle.concepts().find(|c| c.is_type("World"));
        if let Some(title) = world.and_then(|c| c.title.clone()) {
            self.titled = Some(title);
        }
        // the page that says what the project is for comes first
        let page = self.bundle.broken_page().map(|why| ("world.md", why));
        let files = self.bundle.unreadable();
        let files = files.map(|(id, why)| (id.as_str(), why.clone()));
        let files = files.filter(|(id, _)| *id != "world.md");
        let mut broken: Vec<Phrase> = (page.into_iter().chain(files))
            .map(|(id, why)| Phrase::with(|l| l.app.left_out(&id, &why.is(l))))
            .collect();
        let told = |page: &str| self.bundle.unreadable().any(|(id, _)| id.as_str() == page);
        let trouble = trouble.into_iter().filter(|(page, _)| !told(page));
        broken.extend(trouble.map(|(_, said)| said));
        self.broken = broken;
    }

    /// Marks what the last look brought.
    fn arrivals(&mut self, fresh: Vec<Fresh>) {
        let now = Instant::now();
        for f in fresh {
            if let Fresh::Entry(id) = f {
                self.log.unseen.insert(id);
            }
            self.fresh.insert(f, now);
        }
    }

    /// The watch on screen, when its last entry is selected: new entries in it are followed.
    fn log_tail(&self) -> Option<(String, Watch)> {
        let watches = self.watches();
        let g = &watches[self.watch_index(&watches)?];
        let at = Some(self.item_at(g)?);
        let tail = at == last_entry(g) || at == g.items.last().copied();
        tail.then(|| (g.day.clone(), g.watch))
    }

    fn follow(&mut self, (day, watch): &(String, Watch)) {
        let watches = self.watches();
        let group = watches.iter().find(|g| &g.day == day && g.watch == *watch);
        if let Some((g, last)) = group.and_then(|g| Some((g, last_entry(g)?))) {
            self.select_item(g, last);
        }
    }

    // ── keys ────────────────────────────────────────────────────────────────────

    /// Handles one key. `false`: the operator quit.
    pub fn key(&mut self, k: KeyEvent) -> bool {
        let was = self.box_before_yolo();
        let goes_on = self.press(k);
        self.box_follows();
        self.before_yolo_follows(was);
        goes_on
    }

    /// The box belongs to the page above it: on the page of a piece of work it is about that, and
    /// what was typed for one is not carried to another.
    fn box_follows(&mut self) {
        let to = self.work_open().map_or(Prompt::Say, Prompt::About);
        if self.console.prompt.is_open() && self.console.prompt != to {
            self.ask(to, None);
        }
    }

    pub(crate) fn next_result(&self) -> Option<&crate::reader::Task> {
        if self.view != View::Chat
            || self.connect.is_open()
            || self.sheet().is_some()
            || self.console.prompt != Prompt::Say
            || self.needs_you() > 0
        {
            return None;
        }
        self.snap.task(*self.results.first()?)
    }

    fn open_result(&mut self) {
        let Some(t) = self.next_result() else { return };
        let Some(source) = t.parent else { return };
        let id = t.id;
        let title = format!("{} · {}", t.title, t.stands(self.lang));
        let text = match self.read_now(move |conn| Some(crate::talk::report(conn?, id.0))) {
            Some(Some(Ok(report))) => report
                .as_ref()
                .map_or(self.lang.keys.report_missing, |r| r.is(self.lang))
                .to_owned(),
            Some(Some(Err(e))) => {
                self.notice = Some((e.to_string(), true));
                return;
            }
            _ => {
                self.notice = Some((self.lang.keys.report_error.into(), true));
                return;
            }
        };
        self.results.retain(|&r| r != id);
        self.open_page(sheet::Page::Report {
            source,
            title,
            text,
        });
        self.passing_pages();
    }

    fn press(&mut self, k: KeyEvent) -> bool {
        self.dirty = true;
        if !self.motion {
            // a mark that was on screen when a key came has been seen
            for f in self.shown.take() {
                self.fresh.remove(&f);
            }
        }
        let quitting = std::mem::take(&mut self.quitting);
        let can_open = self.notice.is_none() && !self.small;
        self.notice = None;
        if let Some(source) = self.report_source() {
            match k.code {
                KeyCode::F(7) if can_open => match self.submits(&format!("/back {source}")) {
                    Ok(_) => {
                        self.close_pages();
                        self.refresh();
                    }
                    Err(why) => self.notice = Some((why.is(self.lang).to_owned(), true)),
                },
                KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                    return self.quit(quitting);
                }
                _ => {
                    self.sheet_key(k);
                }
            }
            return true;
        }
        if can_open && k.code == KeyCode::F(6) && self.next_result().is_some() {
            self.open_result();
            return true;
        }
        self.hold_pictures();
        self.opening = None;
        if let Some(wiped) = self.console.wiped.take() {
            match k.code {
                // a choice may have come up meanwhile
                KeyCode::Up
                    if self.console.line.text.is_empty() && self.goal_choices().is_empty() =>
                {
                    self.console.line = Typed::new(wiped);
                    return true;
                }
                KeyCode::Esc => self.console.wiped = Some(wiped),
                _ => {}
            }
        }
        if self.before_yolo_key(k) {
            return true;
        }
        if k.modifiers.contains(KeyModifiers::CONTROL) {
            match k.code {
                KeyCode::Char('c') => return self.quit(quitting),
                KeyCode::Char('t') => {
                    self.palette = self.palette.next();
                    self.notice = Some((self.lang.app.theme(&self.palette.name), false));
                }
                // the box of `/models` is its own: the message behind it waits
                KeyCode::Char('u') if self.connect.is_open() => self.connect.clear(),
                KeyCode::Char('u') => self.wipe(),
                KeyCode::Char('v') if !self.connect.is_open() => {
                    self.paste_clipboard();
                }
                KeyCode::Char('e')
                    if self.view == View::Log && !self.typing() && self.sheet().is_none() =>
                {
                    self.correct();
                }
                KeyCode::Char('o')
                    if self.view == View::Log && !self.typing() && self.sheet().is_none() =>
                {
                    self.fold_cites();
                }
                _ => {}
            }
            return true;
        }
        match k.code {
            // it never does what could not be seen
            KeyCode::Enter if self.small => {}
            KeyCode::Enter if self.is_unseen() && !self.typing() && !self.connect.is_open() => {
                self.chat.goes_on = true;
                self.chat.went_on = Some(Instant::now());
            }
            KeyCode::Enter
                if k.modifiers
                    .intersects(KeyModifiers::ALT | KeyModifiers::SHIFT) =>
            {
                if !self.console.line.text.is_empty() {
                    self.insert("\n");
                }
            }
            KeyCode::F(n @ 1..=5) => {
                self.drive(Did::Cancel);
                self.go(KEYS[usize::from(n - 1)]);
            }
            _ if self.connect.is_open() => self.connect_key(k),
            KeyCode::Tab if !self.commands().is_empty() => self.complete(),
            KeyCode::Tab => self.turn(1),
            KeyCode::BackTab => self.next_mode(),
            KeyCode::Char(ch) if !k.modifiers.contains(KeyModifiers::ALT) && !disguises(ch) => {
                self.insert(ch.encode_utf8(&mut [0; 4]));
                if ch == ' ' {
                    self.name_picture();
                }
            }
            KeyCode::Char(_) => {}
            _ if self.typing() => self.box_key(k),
            _ => self.view_key(k),
        }
        // what was cleared just now has the first right to the box
        if self.console.wiped.is_none() {
            self.return_draft();
        }
        true
    }

    /// Text pasted into the terminal goes into the box as one piece, its line breaks and tabs
    /// with it: a line break in it is never an Enter. While `/models` is open it goes on one line
    /// into the one that asks for it, or nowhere: it may be a key.
    pub fn paste(&mut self, text: &str) {
        if self.report_source().is_some() {
            return;
        }
        let was = self.box_before_yolo();
        self.dirty = true;
        self.opening = None;
        if self.connect.is_open() {
            for ch in entry::one_line(&entry::pasted(text)).chars() {
                self.drive(Did::Typed(KeyCode::Char(ch)));
            }
        } else if !self.paste_pictures(text) {
            let text = entry::pasted(text);
            self.insert(&text);
            // some tools that write down what is spoken end it with a line break
            self.pasted.push(text.trim().to_owned());
        }
        self.before_yolo_follows(was);
    }

    fn insert(&mut self, text: &str) {
        self.console.line.insert(text);
        self.command = 0;
        self.commanded = false;
        self.example = None;
    }

    /// Opens `view`. An answer or a correction belongs to the row it is about, so leaving that
    /// row sets it aside.
    pub(crate) fn go(&mut self, view: View) {
        if view != self.view && self.console.prompt != Prompt::Say {
            self.set_aside();
        }
        // what was opened from the talk is over with it: the view shows itself
        if view != self.view {
            self.close_passing_pages();
        }
        self.view = view;
        // the Deck opens on what waits for an answer, wherever its cursor was
        let first = self.snap.open_petitions().next().map(|p| p.id);
        if view == View::Deck
            && let Some(first) = first
            && !matches!(self.deck, Some(DeckKey::Petition(p)) if self.snap.waits(p))
        {
            self.deck_to(DeckKey::Petition(first));
        }
        if view == View::Chat {
            self.unread = false;
        }
        if view != View::Deck {
            self.answer = None;
            self.proposals.read = None;
            self.proposals.no = None;
            self.answered.clear();
            self.proposals.decided.clear();
        }
    }

    fn turn(&mut self, by: usize) {
        let at = VIEWS.iter().position(|v| *v == self.view).unwrap_or(0);
        self.go(VIEWS[(at + by) % VIEWS.len()]);
    }

    /// Theseus starts by itself what it offers.
    pub(crate) fn yolo(&self) -> bool {
        self.bridge.mode() == Some(Mode::Yolo)
    }

    /// Puts the command under the cursor in the box.
    fn complete(&mut self) {
        if self.before_models().is_some() {
            return; // it is whole, and a message may stand before it
        }
        let list = self.commands();
        if let Some((name, _)) = list.get(self.command.min(list.len().saturating_sub(1))) {
            self.console.line = Typed::new((*name).to_owned());
            self.command = 0;
            self.commanded = false;
        }
    }

    /// `false` quits. The first press only says what quitting does, when it stops or loses
    /// something.
    fn quit(&mut self, confirmed: bool) -> bool {
        let Some(what) = self.lost_by_quitting().filter(|_| !confirmed) else {
            return false;
        };
        self.notice = Some((self.lang.app.again_to_quit(&what), true));
        self.quitting = true;
        true
    }

    fn lost_by_quitting(&self) -> Option<String> {
        if let Some(h) = &self.held {
            return Some(self.lang.app.not_sent(&short(&h.words, 24)));
        }
        if let Some((words, _)) = self.unseen() {
            return Some(self.lang.app.not_sent(&short(&words, 24)));
        }
        let reworded = self.first_goal.as_ref().and_then(|f| f.reworded.as_ref());
        // what was answered as talk is in the ledger
        let opener = self.opener.as_ref().filter(|o| !o.offered);
        if let Some(words) = opener.map(|o| &o.words).or(reworded) {
            return Some(self.lang.app.not_saved(&short(words, 24)));
        }
        let unsent = !self.console.line.text.trim().is_empty() || !self.drafts.is_empty();
        let unsent = unsent.then(|| self.lang.app.typed_not_sent.to_owned());
        let stops = self.stopped_by_quitting();
        match (unsent, stops) {
            (Some(unsent), Some(stops)) => Some(self.lang.app.both(&unsent, &stops)),
            (unsent, stops) => unsent.or(stops),
        }
    }

    fn stopped_by_quitting(&self) -> Option<String> {
        let answering = usize::from(self.speaking.is_some());
        let crews = match self.bridge.at_sea() {
            0 => return None,
            n => n.saturating_sub(answering),
        };
        let mut works: Vec<&str> = (self.at_work())
            .filter_map(|t| self.snap.task(t))
            .map(|t| t.called(self.lang))
            .collect();
        works.dedup();
        Some(match (crews, works.as_slice()) {
            (0, _) => self.lang.app.stops_answering.to_owned(),
            (1, [title]) => self.lang.app.pauses(&short(title, 30)),
            (1, _) => self.lang.app.one_pauses.to_owned(),
            (n, _) => self.lang.app.many_pause(&n),
        })
    }

    fn view_key(&mut self, k: KeyEvent) {
        if self.sheet_key(k) {
            return;
        }
        match self.view {
            View::Chat => self.chat_key(k),
            View::World => self.world_key(k),
            View::Deck => self.deck_key(k),
            View::Log => self.log_key(k),
        }
    }

    fn chat_key(&mut self, k: KeyEvent) {
        if self.first_goal_key(k) {
            return;
        }
        if self.at_home() {
            let last = self.home_rows().saturating_sub(1);
            match k.code {
                code if self.font_key(code) => {}
                KeyCode::Down | KeyCode::Right if self.home_rows() > 0 => {
                    self.example = Some(self.example.map_or(0, |i| (i + 1).min(last)));
                }
                KeyCode::Up | KeyCode::Left => {
                    self.example = self.example.and_then(|i| i.checked_sub(1));
                }
                KeyCode::Esc => self.example = None,
                KeyCode::Enter => match self.example.take() {
                    Some(i) => {
                        self.insert(self.examples()[i]);
                        self.example = Some(i);
                        self.submit();
                        self.example = None;
                    }
                    None if self.blocked().is_some() => self.connect_one(),
                    None => self.notice = Some((self.lang.app.type_first.into(), false)),
                },
                _ => {}
            }
            return;
        }
        let choices = self.choices();
        let at = self
            .chat
            .pick
            .and_then(|p| choices.iter().position(|c| *c == p));
        match k.code {
            // once a card has the arrows, all four of them move there
            KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down
                if at.is_some() || across(k.code) && !choices.is_empty() =>
            {
                let to = at.map_or_else(|| self.first_choice(&choices), |i| step(i, k.code));
                self.chat.pick = Some(choices[to.min(choices.len() - 1)]);
                self.chat.reveal = true;
                self.lit = None;
                return;
            }
            KeyCode::Enter if at.is_some() && !self.seen_lit() => return,
            KeyCode::Enter if at.is_some() => return self.choose(choices[at.unwrap_or(0)]),
            KeyCode::Esc if at.is_some() || self.work_beside() => {
                self.chat.pick = None;
                self.chat.shows = None;
                return;
            }
            KeyCode::Esc if self.speaking.is_some() => {
                self.hush();
                return;
            }
            _ => {}
        }
        let c = &mut self.chat;
        let page = c.height.saturating_sub(2).max(1);
        c.top = match k.code {
            KeyCode::Up => Some(c.at.saturating_sub(1)),
            KeyCode::Down => Some(c.at + 1),
            KeyCode::PageUp => Some(c.at.saturating_sub(page)),
            KeyCode::PageDown => Some(c.at + page),
            KeyCode::Home => Some(0),
            KeyCode::End | KeyCode::Esc => None,
            KeyCode::Enter if self.blocked().is_some() => return self.connect_one(),
            KeyCode::Enter => {
                let how = if choices.is_empty() {
                    self.lang.app.type_first
                } else {
                    self.lang.app.pick_first
                };
                self.notice = Some((how.into(), false));
                return;
            }
            _ => return,
        };
        // at the end again: follow what comes
        let last = c.rows.saturating_sub(c.height);
        c.top = c.top.filter(|top| *top < last);
        c.at = c.top.unwrap_or(last);
    }

    /// Where in `choices` the arrows start: at the words that came back, else on the card the
    /// newest line put up or is about, else on the one nearest the box. A red card has F3. Never on
    /// a stop while there is anything else.
    pub(crate) fn first_choice(&self, choices: &[Choice]) -> usize {
        if let Some(help) = choices.iter().position(|c| *c == Choice::AllHelp) {
            return help;
        }
        let calm = |c: &&Choice| !matches!(c, Choice::Stop(_)) && !c.reads();
        let on = |card: (u8, i64)| choices.iter().position(|c| calm(&c) && c.card() == card);
        let nearest = || choices.iter().rfind(calm).and_then(|c| on(c.card()));
        if self.held.is_some() || self.attached.waits() {
            return nearest().unwrap_or(0);
        }
        let mut cards = Vec::new();
        for line in self.snap.talk.lines.iter().rev() {
            match &line.what {
                What::Said {
                    about,
                    offers,
                    acts,
                    changes,
                    ..
                } => {
                    let changes = changes.iter().rev();
                    cards.extend(changes.map(|p| Choice::Change(*p, Pick::Open)));
                    cards.extend(acts.iter().rev().map(|a| Choice::NotNow(a.id)));
                    cards.extend(offers.iter().rev().map(|o| Choice::Start(o.task)));
                    cards.push(Choice::Resend);
                    cards.extend(about.as_ref().and_then(|(of, _)| match of {
                        Ref::Petition(p) => Some(Choice::Other(*p)),
                        Ref::Proposal(p) => Some(Choice::Change(*p, Pick::Open)),
                        _ => None,
                    }));
                    break;
                }
                What::Again(o) | What::Ordered(o) => cards.push(Choice::Start(o.task)),
                What::Ended { task, .. } => cards.push(Choice::Again(*task)),
            }
        }
        let back = self.snap.talk.brought_back();
        cards.extend(back.map(|o| Choice::Start(o.task)));
        let newest = cards.iter().find_map(|c| on(c.card()));
        let newest = newest.or_else(nearest);
        // nothing waits: the first there is to read on the last row
        let last = choices.iter().rfind(|c| c.reads()).map(|c| c.card());
        newest
            .or_else(|| {
                let card = last?;
                let of = |c: &Choice| c.reads() && c.card() == card;
                // what is there to read says more than the name over it
                let more = |c: &Choice| of(c) && !matches!(c, Choice::Open(_));
                let more = choices.iter().position(more);
                more.or_else(|| choices.iter().position(of))
            })
            .unwrap_or(0)
    }

    /// What the conversation lets the sovereign choose now, in the order it stands on the screen:
    /// the work offered and the open cards, then the questions that wait, then the words that came
    /// back: nearest the box last.
    pub(crate) fn choices(&self) -> Vec<Choice> {
        let talk = &self.snap.talk;
        let offers: Vec<TaskId> = talk
            .open_offers()
            .filter(|o| o.follows.is_none())
            .take(OFFERS)
            .map(|o| o.task)
            .collect();
        let back = talk.brought_back();
        let newest = talk.newest().map(|(id, ..)| id);
        let undone = self.undone();
        let start = |out: &mut Vec<Choice>, o: &Offer| {
            out.push(Choice::Start(o.task));
            if !o.put_off {
                out.push(Choice::Later(o.task));
            }
        };
        let again = talk.unanswered().map(|(id, ..)| id.0);
        let parts = self.parts_cards();
        let mut out = Vec::new();
        for line in &talk.lines {
            let (here, acts) = match &line.what {
                What::Said { offers, acts, .. } => (offers.as_slice(), acts.as_slice()),
                What::Again(offer) | What::Ordered(offer) => (std::slice::from_ref(offer), &[][..]),
                What::Ended { task, .. } => {
                    if self.ends_last(*task, line.id) {
                        out.push(Choice::Open(*task));
                    }
                    if undone.contains(task) {
                        out.extend([Choice::Again(*task), Choice::TalkOver(*task)]);
                    }
                    out.extend(self.changed.of(*task).map(|_| Choice::Changes(*task)));
                    out.push(Choice::WhyWork(*task));
                    continue;
                }
            };
            // their names stand over the answer
            let named = here
                .iter()
                .filter(|o| o.status == TaskStatus::Active && self.folds(o));
            out.extend(named.map(|o| Choice::Open(o.task)));
            for o in here {
                if offers.contains(&o.task) && back != Some(o) {
                    start(&mut out, o);
                } else if o.status == TaskStatus::Active {
                    match self.folds(o) {
                        true => {}
                        // its parts have a card of their own
                        false if parts.contains_key(&o.task) => {}
                        false => out.extend(self.under_way(o.task)),
                    }
                }
            }
            for a in acts {
                match a.state {
                    State::Open => {}
                    State::Chosen(..) => {
                        out.push(Choice::WhyCard(a.id));
                        continue;
                    }
                    _ => continue,
                }
                if a.look {
                    out.extend((newest == Some(line.id)).then_some(Choice::Look(a.id)));
                    continue;
                }
                let can = (0..a.options.len()).filter(|n| !self.moot.contains_key(&(a.id, *n)));
                let before = out.len();
                out.extend(can.map(|n| Choice::Do(a.id, n)));
                if out.len() > before {
                    out.push(Choice::NotNow(a.id));
                }
            }
            if again == Some(line.id) {
                out.extend([Choice::Resend, Choice::Rewrite]);
            }
        }
        if self.help_is_folded() {
            out.push(Choice::AllHelp);
        }
        if self.font_card().is_some() {
            out.extend([Choice::Font(true), Choice::Font(false)]);
        }
        if let Some(o) = back {
            start(&mut out, o);
        }
        for task in self.left_elsewhere() {
            out.extend(self.under_way(task));
        }
        for (work, parts) in parts {
            out.extend(self.start_parts_word(&parts).map(|_| Choice::Parts(work)));
            out.extend([Choice::ShowParts(work), Choice::Stop(work)]);
        }
        for p in self.snap.open_petitions() {
            out.extend(self.question_choices(p.id).into_iter().map(|(c, _)| c));
        }
        if let Some(p) = self.change_shown() {
            out.extend([Pick::Open, Pick::Talk].map(|pick| Choice::Change(p.id, pick)));
        }
        out.extend(self.rule_choices());
        out.extend(self.held_choices().into_iter().map(|(c, _)| c));
        out.extend(self.unseen_choices().into_iter().map(|(c, _)| c));
        out
    }

    /// Asks the bridge which options of the open cards make no sense any more.
    fn weigh_cards(&mut self) {
        let mut moot = BTreeMap::new();
        for line in &self.snap.talk.lines {
            let What::Said { acts, .. } = &line.what else {
                continue;
            };
            for a in acts.iter().filter(|a| !a.look && a.state == State::Open) {
                for (n, o) in a.options.iter().enumerate() {
                    if let Some(why) = self.bridge.moot(&o.line) {
                        moot.insert((a.id, n), why);
                    }
                }
            }
        }
        if moot != self.moot {
            self.moot = moot;
            self.dirty = true;
        }
    }

    /// What Theseus was just asked to show: its answer ended while this screen was open, and the
    /// sovereign is still here with nothing typed or picked. It opens at once, because looking
    /// changes nothing; otherwise it waits in the conversation as a choice.
    fn asked_to_see(&self, snap: &Snapshot) -> Option<String> {
        let (id, settled, acts) = snap.talk.newest()?;
        let watched = self.snap.talk.id == snap.talk.id
            && self.snap.talk.newest().map(|(id, done, _)| (id, done)) == Some((id, false));
        let idle = self.view == View::Chat && !self.typing() && self.chat.pick.is_none();
        if !(self.loaded && settled && watched && idle) {
            return None;
        }
        let look = acts.iter().rfind(|a| a.look && a.state == State::Open)?;
        Some(look.options.first()?.line.clone())
    }

    /// What Enter would decide in the conversation is not on the screen, or its words never were:
    /// it brings them first. The pick may be of a moment ago, and in no frame yet.
    fn is_unseen(&self) -> bool {
        let takes = self.view == View::Chat && self.sheet().is_none() && self.pick_takes_words();
        let card = match (self.goal_choices().is_empty(), self.chat.pick) {
            (true, Some(pick)) => pick.card(),
            _ => self.goal_card(),
        };
        self.chat.hidden || takes && !self.chat.read.whole(card)
    }

    /// Opens what `line` shows, from the conversation.
    fn show(&mut self, line: &str) {
        let reply = self.say(line, View::Chat);
        if reply.is_ok() && self.view != View::Chat {
            self.opened_from_the_talk();
        }
        self.hear(reply);
    }

    /// Opens work on its page, from the conversation.
    fn open_from_the_talk(&mut self, work: TaskId) {
        if let Err(why) = self.show_task(work) {
            return self.hear(Err(why));
        }
        self.open_work(work);
        self.opened_from_the_talk();
    }

    fn opened_from_the_talk(&mut self) {
        self.pages_of_the_talk();
        self.notice = Some((self.lang.app.opened_for_you.into(), false));
    }

    fn choose(&mut self, choice: Choice) {
        // the talk stays where it is, and so does the cursor
        if let Choice::Open(task) = choice
            && self.shows_beside(task)
        {
            return;
        }
        self.chat.pick = None;
        self.chat.top = None;
        let (task, start) = match choice {
            Choice::Parts(t) => {
                if let Some(line) = self.start_parts(t) {
                    self.order(&line);
                }
                return;
            }
            Choice::Continue(t) => return self.order(&format!("/resume {t}")),
            Choice::Stop(t) => return self.order(&format!("/stop {t}")),
            Choice::Again(t) => {
                if let Err(why) = self.again(t) {
                    self.hear(Err(why));
                }
                return self.refresh();
            }
            // its page, where the box is about it
            Choice::TalkOver(t) => return self.open_from_the_talk(t),
            Choice::Do(..) | Choice::NotNow(_) | Choice::Look(_) => return self.pick(choice),
            Choice::Change(p, pick) => return self.pick_change(p, pick),
            Choice::Rule(shown, pick) => return self.pick_rule(shown, pick),
            Choice::Changes(t) => return self.show(&format!("/changes {t}")),
            Choice::ShowParts(t) | Choice::Open(t) => return self.open_from_the_talk(t),
            Choice::Talk(t) => return self.show(&format!("/talk {t}")),
            Choice::WhyWork(t) => return self.show(&format!("/why {t}")),
            Choice::WhyCard(o) => return self.show(&format!("/why {o}")),
            Choice::AllHelp => return self.hear(Ok(Phrase::with(|lang| self.all_help(lang)))),
            Choice::Font(yes) => return self.pick_font(yes),
            Choice::Start(t) => (t, true),
            Choice::Later(t) => (t, false),
            Choice::Resend | Choice::Rewrite => return self.say_again(choice),
            Choice::AskOther(_) | Choice::Unpictured | Choice::Rework => {
                return self.choose_unseen(choice);
            }
            _ => return self.choose_answer(choice),
        };
        self.decide(task, start);
    }

    /// Has `task`, which ended, tried again, with the promise its card shows (Parts.tla `Again`).
    pub(crate) fn again(&mut self, task: TaskId) -> Reply {
        match self.promises(task) {
            true => self.has_engine(move |b| b.again(task, true)),
            false => self.submits(&format!("/again {task}")),
        }
    }

    /// Starts offered work, or says not yet.
    fn decide(&mut self, task: TaskId, start: bool) {
        let plans = start && self.promises(task);
        let reply = self.has_engine(move |b| b.decide(task, start, plans));
        self.hear(reply);
        self.refresh();
    }

    /// The newest message once more: sent as it was, or back in the box to be changed.
    fn say_again(&mut self, how: Choice) {
        let Some((id, text, about)) = self.snap.talk.unanswered() else {
            return;
        };
        let text = text.to_owned();
        // a question answered meanwhile is not talked over any more
        let about = match about {
            Some(Ref::Petition(p)) if self.snap.open_petitions().any(|q| q.id == p) => {
                Prompt::Discuss(p)
            }
            Some(Ref::Proposal(p)) if self.snap.proposals.iter().any(|q| q.id == p) => {
                Prompt::DiscussChange(p)
            }
            Some(Ref::Task(t)) => Prompt::About(t),
            _ => Prompt::Say,
        };
        let text = self.attached_again(id, &text);
        if let Prompt::About(t) = about
            && self.work_open() != Some(t)
            && (how == Choice::Rewrite || self.attached.mentioned(&text))
        {
            self.open_from_the_talk(t);
        }
        if how == Choice::Rewrite {
            return self.ask(about, Some(&text));
        }
        if self.attached.mentioned(&text) {
            // as if it were typed again: another model may answer now
            self.ask(about, Some(&text));
            return self.submit();
        }
        let about = match about {
            Prompt::Discuss(p) => Some(Ref::Petition(p)),
            Prompt::DiscussChange(p) => Some(Ref::Proposal(p)),
            Prompt::About(t) => Some(Ref::Task(t)),
            _ => None,
        };
        let reply = self.deliver(&text, about);
        self.hear(reply);
        self.refresh();
    }

    /// Has the engine take `line`.
    pub(crate) fn submits(&mut self, line: &str) -> Reply {
        let line = line.to_owned();
        self.has_engine(move |b| b.submit(&line))
    }

    /// A command picked instead of typed: the conversation shows what comes of it.
    fn order(&mut self, line: &str) {
        if let Err(why) = self.submits(line) {
            self.hear(Err(why));
        }
        self.refresh();
    }

    /// Does what was picked on a card.
    pub(crate) fn pick(&mut self, choice: Choice) {
        let reply = match choice {
            Choice::Do(o, n) => self.has_engine(move |b| b.choose(o, Some(n))),
            Choice::NotNow(o) => self.has_engine(move |b| b.choose(o, None)),
            Choice::Look(o) => {
                let acts = self.snap.talk.newest().map_or(&[][..], |(_, _, a)| a);
                let line = acts.iter().find(|a| a.id == o).map(|a| &a.options[0].line);
                if let Some(line) = line.cloned() {
                    self.show(&line);
                }
                return;
            }
            _ => return,
        };
        self.hear(reply);
        self.refresh();
    }

    /// Opens the box on `prompt`: with `prefill`, else with what was set aside for it.
    pub(crate) fn ask(&mut self, prompt: Prompt, prefill: Option<&str>) {
        self.stash();
        self.console.prompt = prompt;
        self.console.line = Typed::new(match prefill {
            Some(p) => p.to_owned(),
            None => self.drafts.remove(&prompt).unwrap_or_default(),
        });
    }

    /// Keeps what is typed under its prompt, so a later `ask` brings it back.
    fn stash(&mut self) {
        let c = &mut self.console;
        let text = std::mem::take(&mut c.line).text;
        if text.trim().is_empty() {
            self.drafts.remove(&c.prompt);
        } else {
            self.drafts.insert(c.prompt, text);
        }
    }

    /// The answer or correction in the box is kept for later, and the box goes back to talk.
    fn set_aside(&mut self) {
        self.stash();
        self.talk_again();
        self.return_draft();
    }

    pub(crate) fn talk_again(&mut self) {
        self.console.prompt = Prompt::Say;
        self.console.line = Typed::new(self.drafts.remove(&Prompt::Say).unwrap_or_default());
    }

    /// Clears the box, until the next key with a way back.
    fn wipe(&mut self) {
        // where ↑ chooses, it does only that: Enter would send what came back
        let chooses = self.view == View::Chat && !self.goal_choices().is_empty();
        let wiped = std::mem::take(&mut self.console.line).text;
        self.command = 0;
        if !wiped.trim().is_empty() {
            let said = match chooses {
                true => self.lang.input.cleared,
                false => self.lang.input.cleared_back,
            };
            self.console.wiped = (!chooses).then_some(wiped);
            self.notice = Some((said.into(), false));
        }
    }

    fn box_key(&mut self, k: KeyEvent) {
        let listed = self.commands().len();
        let home = self.at_home();
        if self.tag_key(k.code) {
            return;
        }
        let c = &mut self.console;
        match k.code {
            KeyCode::Esc if !c.prompt.is_open() => self.set_aside(),
            KeyCode::Esc => self.wipe(),
            KeyCode::Enter => self.submit(),
            KeyCode::Backspace | KeyCode::Delete => {
                if c.line.edit(k.code) {
                    self.command = 0;
                }
            }
            KeyCode::Up if listed > 0 => {
                self.command = self.command.saturating_sub(1);
                self.commanded = true;
            }
            KeyCode::Down if listed > 0 => {
                self.command = (self.command + 1).min(listed - 1);
                self.commanded = true;
            }
            KeyCode::PageUp | KeyCode::PageDown if matches!(c.prompt, Prompt::Reject(_)) => {
                self.scroll_proposal(k.code);
            }
            // reading on while a message is half written
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown
                if c.prompt.is_open() && !home =>
            {
                self.view_key(k);
            }
            code => {
                c.line.edit(code);
            }
        }
    }

    /// Sends what is in the box. A refusal keeps the line and the prompt, to try again. A
    /// message goes to the conversation; an answer or a correction stays with the row it was
    /// about, and what came of it shows on the footer.
    pub(crate) fn submit(&mut self) {
        self.sending = true;
        self.submits_box();
        self.sending = false;
    }

    fn submits_box(&mut self) {
        if self.open_models() {
            return;
        }
        // A command chosen from the list runs. The start of one is only filled in: whoever typed
        // it has not said yet that this is the one. So is one that wants more.
        if let Some((name, _)) = self.commands().get(self.command)
            && *name != self.console.line.text
        {
            let chosen = self.commanded;
            self.complete();
            if name.ends_with(' ') {
                return;
            }
            if !chosen {
                self.notice = Some((self.lang.app.enter_runs(&name), false));
                return;
            }
            if self.open_models() {
                return;
            }
        }
        let mut text = entry::message(&self.console.line.text);
        let command = self.console.prompt.talks() && is_command(&text);
        if !self.console.prompt.talks() || command {
            text = entry::one_line(&text);
        }
        if text.is_empty() {
            self.notice = Some((self.lang.app.nothing_to_send.into(), false));
            return;
        }
        self.unpick();
        if self.console.prompt.is_open() && self.nods_to_yolo(&text) {
            return;
        }
        if self.pictures_wait(command) {
            return;
        }
        // the answer comes in their language already
        self.hear_writing(&text);
        let prompt = self.console.prompt;
        let words = prompt == Prompt::Say && !command;
        if words && self.waits_for_ground() {
            return;
        }
        if words && (self.first_words(&text) || self.first_goal_said(&text)) {
            return;
        }
        let plain = !command && !self.attached.mentioned(&text);
        let holds = plain && prompt.is_open();
        if words && plain && self.nod(&text) || holds && self.hold(&text) {
            return;
        }
        let asides = self.console.asides.len();
        let reply = match prompt {
            Prompt::Say => self.speak(&text, command),
            // a command is one also in the box a question is talked over in
            Prompt::About(_) | Prompt::Discuss(_) | Prompt::DiscussChange(_) if command => {
                let reply = self.speak(&text, command);
                // which stays, unless the command left the talk
                if self.console.prompt != prompt && self.view == View::Chat {
                    self.ask(prompt, None);
                }
                reply
            }
            Prompt::About(t) => self.deliver(&text, Some(Ref::Task(t))),
            Prompt::Discuss(p) => self.deliver(&text, Some(Ref::Petition(p))),
            Prompt::DiscussChange(p) => self.deliver(&text, Some(Ref::Proposal(p))),
            Prompt::Reject(p) => return self.reject_because(p, &text),
            // an answer is final: it is read once more on its card before it is sent
            Prompt::Answer(p) => return self.put_on_card(p, &text, true),
            Prompt::Correct(e) => {
                let text = text.clone();
                self.has_engine(move |b| b.request_correction(e, &text))
            }
            Prompt::Change(line) => {
                let text = text.clone();
                self.has_engine(move |b| b.first_goal(Event::Edited { line, text }))
            }
        };
        let sent = reply.is_ok();
        // on the page of work the talk is out of sight
        let unseen = matches!(prompt, Prompt::About(_)) && !sent;
        if !prompt.talks() || unseen {
            self.notice = match &reply {
                Ok(said) if said.is_empty() => None,
                Ok(said) => Some((said.is(self.lang).to_owned(), false)),
                Err(why) => Some((format!("✗ {}", why.is(self.lang)), true)),
            };
        }
        self.hear(reply);
        self.console.refused = (!sent).then(|| self.console.line.text.clone());
        if !sent {
            self.feel_ground_now();
            if words && self.waits_for_ground() {
                // it is sent again then, and said once
                self.console.asides.truncate(asides);
                self.chat.from = None;
                self.cast_off = None;
                return;
            }
            if words && self.blocked().is_some() {
                // it is sent again then, and said once
                self.console.asides.truncate(asides);
                self.chat.from = None;
                self.cast_off = None;
                self.connect_one();
                self.unsent = true;
                let kept = match self.unread() {
                    Some(_) => self.lang.app.waits_file,
                    None => self.lang.app.waits_model,
                };
                self.notice = Some((kept.into(), false));
            }
            return;
        }
        self.drafts.remove(&prompt);
        // else a command left the talk, and with it the question
        if self.console.prompt == prompt {
            self.console.line = Typed::default();
            if !command {
                self.talk_again();
            }
        }
        self.drop_pictures();
        // The engine may have written already; show it now rather than at the next poll.
        self.refresh();
        match prompt {
            Prompt::Correct(e) => {
                let fix = self.snap.log.iter().rev().find(|x| x.corrects == Some(e));
                if let Some(fix) = fix {
                    self.log.watch = Some((fix.day().to_owned(), fix.watch));
                    self.log.entry = Some(LogKey::Entry(fix.id));
                    self.log.cite = 0;
                    self.log.unfolded = false;
                }
            }
            Prompt::Change(_) => self.card_changed(),
            Prompt::Discuss(_) | Prompt::DiscussChange(_) if !command => {
                self.answer = None;
                self.chat.top = None;
                self.go(View::Chat);
            }
            // the page goes on with what was said
            Prompt::About(task) if !command => {
                if let Some(s) = self.sessions.get_mut(&task) {
                    s.follow();
                }
                if !self.asked_by(task).is_empty() {
                    let waits = self.lang.app.sent_waits;
                    self.notice = Some((waits.into(), false));
                }
            }
            Prompt::Say if words => self.still_waits(),
            Prompt::Say
            | Prompt::About(_)
            | Prompt::Discuss(_)
            | Prompt::DiscussChange(_)
            | Prompt::Answer(_)
            | Prompt::Reject(_) => {}
        }
    }

    /// A pick is for the Enter that follows it, not for one that comes after a message.
    pub(crate) fn unpick(&mut self) {
        self.chat.pick = None;
        self.answer = None;
        if let Some(o) = &mut self.opener {
            o.pick = None;
        }
        if let Some(f) = &mut self.first_goal {
            f.pick = None;
        }
    }

    /// Talk, or a command, from whatever view it was typed on.
    fn speak(&mut self, text: &str, command: bool) -> Reply {
        let home = self.at_home();
        let from = self.view;
        self.chat.top = None;
        self.go(View::Chat);
        // whoever waits longer than this sees that something goes on
        const MOST: Duration = Duration::from_millis(if cfg!(test) { 10_000 } else { 150 });
        let verb = text.split(' ').next().unwrap_or_default();
        let opens = [
            "/changes",
            "/history",
            "/proposals",
            "/read",
            "/talk",
            "/why",
        ]
        .contains(&verb);
        let passes = command && opens && from != View::Chat;
        self.still = passes.then(|| Instant::now() + MOST);
        let reply = self.converse(text, from);
        self.still = None;
        let went = home && !(command && reply == Ok(Phrase::default()));
        self.cast_off = (went && self.motion).then(Instant::now);
        reply
    }

    /// Sends a line as talk, or runs it as a command. What the engine took without a word shows
    /// through the ledger; the rest is kept on this screen.
    pub(crate) fn converse(&mut self, line: &str, from: View) -> Reply {
        let reply = self.say(line, from);
        // an answer given as a command shows as one, from the ledger
        let told = line.starts_with("/answer ") && reply.is_ok();
        if !told && reply.as_ref().map_or(true, |said| !said.is_empty()) {
            self.chat.from = Some(self.console.asides.len());
            self.aside(Speaker::You, attach::spaced(line).into());
        }
        reply
    }

    pub(crate) fn hear(&mut self, reply: Reply) {
        match reply {
            Ok(r) if r.is_empty() => {}
            Ok(r) => self.aside(Speaker::Theseus, r),
            Err(e) => {
                self.ground.doubt = true;
                self.aside(Speaker::Refused, e);
            }
        }
    }

    pub(crate) fn aside(&mut self, who: Speaker, text: Phrase) {
        let after = self.snap.talk.last();
        let help = who == Speaker::Theseus && std::mem::take(&mut self.console.helps);
        self.console.asides.push(Aside {
            after,
            who,
            text,
            help,
        });
    }

    /// Does what a typed `line` says. A page it opens from the talk does not stay on the view it
    /// lies on.
    fn say(&mut self, line: &str, from: View) -> Reply {
        let reply = self.obey(line, from);
        if from == View::Chat && self.view != from && reply.is_ok() {
            self.passing_pages();
        }
        reply
    }

    /// `/why`, `/open`, `/read`, `/history`, `/proposals` and `/help` the TUI answers itself, by
    /// going there; every other line goes to the bridge. `from` is the view it was typed on.
    fn obey(&mut self, line: &str, from: View) -> Reply {
        if line == "/stop" && self.speaking.is_some() {
            self.hush();
            return Ok(Phrase::default());
        }
        if line == "/new" && self.open_afresh() {
            return Ok(Phrase::default());
        }
        match line {
            "/help" => {
                self.console.helps = true;
                return Ok(Phrase::with(|lang| self.help(lang)));
            }
            "/help all" => return Ok(Phrase::with(|lang| self.all_help(lang))),
            _ => {}
        }
        if line == MODELS {
            self.connect_one();
            return Ok(Phrase::default());
        }
        if let Some(rest) = line.strip_prefix("/proposals")
            && (rest.is_empty() || rest.starts_with(' '))
        {
            return self.open_proposal(rest.trim());
        }
        if let Some(reply) = self.page_command(line, from) {
            return reply;
        }
        if let Some(name) = line.strip_prefix("/open").map(str::trim) {
            self.go(match name {
                "chat" => View::Chat,
                "goals" | "thread" | "work" | "deck" => View::Deck,
                "history" | "log" => View::Log,
                "knowledge" | "world" => View::World,
                _ => return Err(Phrase::of(|l| l.app.open_what)),
            });
            return Ok(Phrase::default());
        }
        match line.strip_prefix("/why") {
            Some(rest) if rest.is_empty() || rest.starts_with(' ') => self.why(rest.trim()),
            _ => self.deliver(line, None),
        }
    }

    fn help(&self, lang: Lang) -> String {
        let starts = if self.yolo() { lang.help.yolo } else { "" };
        lang.help.text(&starts)
    }

    /// What `/help` said stands last, with the rest of it still to be had.
    pub(crate) fn help_is_folded(&self) -> bool {
        let last = self.console.asides.last();
        last.is_some_and(|a| a.help && a.after == self.snap.talk.last())
    }

    /// Every command, view and key.
    fn all_help(&self, lang: Lang) -> String {
        let t = &lang.help;
        let mut out = format!("{}\n", t.commands);
        // one line for a command and what may follow it, so that help fits a screen
        let mut rows: Vec<(&str, &str, Vec<&str>)> = Vec::new();
        for (name, what) in self.all_commands(lang) {
            match (rows.last_mut(), name.split_once(' ')) {
                (Some((last, _, more)), Some((first, rest))) if *last == first => {
                    more.extend(Some(rest).filter(|r| !r.is_empty()));
                }
                _ => rows.push((name, what, Vec::new())),
            }
        }
        for (name, what, more) in rows {
            out.push_str(&format!("{name:<11} {what}"));
            if !more.is_empty() {
                out.push_str(&format!(": {}", more.join(", ")));
            }
            out.push('\n');
        }
        out.push_str(&format!("\n{}\n", t.views));
        for (view, what) in [
            (View::Deck, t.work),
            (View::Log, t.history),
            (View::World, t.knowledge),
        ] {
            out.push_str(&format!("{:<11} {what}\n", view.name()));
        }
        out.push('\n');
        out.push_str(t.keys);
        out
    }

    /// Shows where `target` came from: an execution or an open petition on the Deck with its why
    /// chain, a logbook entry (or the Captain's decision on an answered petition) in the Log with
    /// its first citation unfolded, a Task on the Thread, a concept in the World, a plank's lineage
    /// on a page over the Log. Why work was done, or a step of it, opens whole, as a page.
    fn why(&mut self, target: &str) -> Reply {
        if target.is_empty() {
            return Err(Phrase::of(|l| l.why.usage));
        }
        self.refresh();
        // a card leads where it was offered
        let from = target.strip_prefix("offer/").and_then(|n| {
            let id = OfferId(n.parse().ok()?);
            let exec = crate::acts::offered_by(self.reader.conn()?, id)?;
            Some(exec.to_string())
        });
        let target = from.as_deref().unwrap_or(target);
        if let Some(reply) = self.lineage(target) {
            return reply;
        }
        self.close_pages();
        let cite = Cite::parse(target);
        match cite {
            Cite::Ref(Ref::Exec(id) | Ref::Call(id, _)) => {
                let Some(e) = self.snap.execs.iter().find(|e| e.id == id) else {
                    return Err(Phrase::of(|l| l.app.too_old(&id)));
                };
                self.deck = Some(self.row_of(e));
                self.view = View::Deck;
                self.read_why(cite);
            }
            Cite::Ref(Ref::Petition(id)) => {
                let p = self.snap.petition(id);
                let Some(p) = p else {
                    return Err(Phrase::of(|l| l.app.no_such(&id)));
                };
                if p.open {
                    self.view = View::Deck;
                    self.deck = Some(DeckKey::Petition(id));
                } else if p.answer.is_none() {
                    // stopped with what asked it
                    let e = self.snap.execs.iter().find(|e| e.id == p.execution);
                    self.deck = e.map(|e| self.row_of(e));
                    self.view = View::Deck;
                } else {
                    let cite = Cite::Ref(Ref::Petition(id));
                    let decision = self.snap.log.iter().find_map(|e| {
                        let k = e.cites.iter().position(|c| *c == cite)?;
                        (e.signer == Signer::Captain).then_some((e.id, k))
                    });
                    let (entry, k) =
                        decision.ok_or_else(|| Phrase::of(|l| l.app.no_decision(&id)))?;
                    self.show_entry(entry, k);
                }
            }
            Cite::Ref(Ref::Proposal(id)) => self.why_proposal(id)?,
            Cite::Ref(Ref::Word(id)) => {
                let told = theseus_ledger::told_word(
                    self.reader
                        .conn()
                        .ok_or(Phrase::of(|l| l.app.nothing_said))?,
                    id,
                );
                let told = told
                    .ok()
                    .flatten()
                    .ok_or_else(|| Phrase::of(|l| l.app.no_such(&id)))?;
                self.show_task(told.word.task)?;
                self.read_why(cite);
            }
            Cite::Ref(Ref::Log(id)) => {
                if !self.snap.log.iter().any(|e| e.id == id) {
                    return Err(Phrase::of(|l| l.app.not_in_history(&id)));
                }
                self.show_entry(id, 0);
            }
            Cite::Task(id) | Cite::Ref(Ref::Task(id)) => {
                self.show_task(id)?;
                self.read_why(cite);
            }
            Cite::Other(name) => {
                let id = self
                    .concept_named(&name)?
                    .ok_or_else(|| Phrase::of(|l| l.app.no_record(&name, &l.why.usage)))?;
                self.view = View::World;
                self.go_to_concept(&id);
            }
        }
        Ok(Phrase::default())
    }

    pub(crate) fn show_task(&mut self, id: TaskId) -> Result<(), Phrase> {
        if self.snap.task(id).is_none() {
            return Err(Phrase::of(|l| l.app.no_such(&id)));
        }
        self.view = View::Deck;
        self.deck_to(DeckKey::Work(id));
        Ok(())
    }

    /// The Log at `id`, in its watch, with its citation `cite` unfolded.
    pub(crate) fn show_entry(&mut self, id: EntryId, cite: usize) {
        let Some(e) = self.snap.log.iter().find(|e| e.id == id) else {
            return;
        };
        self.view = View::Log;
        self.log.watch = Some((e.day().to_owned(), e.watch));
        self.log.entry = Some(LogKey::Entry(id));
        self.log.cite = cite;
        // it may be one that does not show while they are folded
        self.log.unfolded = cite > 0;
        let at = self.snap.log.iter().position(|e| e.id == id);
        if let Some(i) = at {
            self.open_entry(i);
        }
    }

    // ── Models ──────────────────────────────────────────────────────────────────

    /// Feeds `/models` one event and has the bridge do what it asks for.
    fn drive(&mut self, event: Did) {
        let mut next = Some(event);
        while let Some(event) = next.take() {
            match self.connect.on(event) {
                None => {}
                Some(Effect::SignIn { job, provider }) => self.bridge.sign_in(job, provider),
                Some(Effect::StoreKey {
                    job,
                    provider,
                    key,
                    settings,
                }) => self.bridge.store_key(job, provider, key, settings),
                Some(Effect::Answer { job, text }) => self.bridge.answer(job, text),
                Some(Effect::Cancel(job)) => self.bridge.cancel(job),
                Some(Effect::SetAlias { alias, model }) => {
                    let set = self.has_engine(move |b| b.set_alias(&alias, &model));
                    next = Some(match set {
                        Ok(said) => {
                            self.notice = Some((said.is(self.lang).to_owned(), false));
                            Did::AliasSet
                        }
                        Err(why) => Did::AliasRefused(why),
                    });
                }
            }
        }
    }

    /// The rows of the list on screen, those the typed filter leaves.
    pub(crate) fn listed(&self) -> Vec<Listed<'_>> {
        let filter = Filter::new(&self.connect.typed.text);
        // while the file cannot be read, whatever is chosen could not be kept
        let roster = self.roster.as_deref().filter(|r| r.unread.is_none());
        match &self.connect.step {
            Step::Aliases => {
                let all = roster.iter().flat_map(|r| &r.aliases);
                all.map(Listed::Alias).collect()
            }
            Step::Providers { .. } => {
                let all = roster.iter().flat_map(|r| &r.providers);
                all.filter(|p| filter.keeps(&p.searched()))
                    .map(Listed::Provider)
                    .collect()
            }
            Step::Ways(_) => vec![Listed::Way(Way::SignIn), Listed::Way(Way::Key)],
            Step::Models(who) => {
                let all = roster.iter().flat_map(|r| &r.models).zip(&self.searched);
                let (exact, scattered): (Vec<_>, Vec<_>) = all
                    .filter(|(m, text)| m.provider == who.provider.id && filter.keeps(text))
                    .partition(|(_, text)| filter.exact(text));
                let rows = exact.into_iter().chain(scattered);
                rows.map(|(m, _)| Listed::Model(m)).collect()
            }
            Step::SigningIn { shown, .. } => {
                let options = shown.question.iter().flat_map(|q| &q.options);
                options
                    .map(|(answer, label)| Listed::Answer(answer, label))
                    .collect()
            }
            Step::Closed | Step::Settings { .. } | Step::Key { .. } | Step::Storing { .. } => {
                Vec::new()
            }
        }
    }

    /// The message in the box, when `/models` stands behind it (or alone). Right behind a word it
    /// may be the end of a path, so then it counts only while Theseus cannot answer, when the line
    /// could not be sent anyway.
    fn before_models(&self) -> Option<&str> {
        let c = &self.console;
        let message = c.line.text.trim_end().strip_suffix(MODELS)?;
        let apart = message.is_empty() || message.ends_with(char::is_whitespace);
        (c.prompt.talks() && (apart || self.blocked().is_some())).then(|| message.trim_end())
    }

    /// Opens `/models` if the box asks for it. The message before it is there again afterwards.
    fn open_models(&mut self) -> bool {
        let Some(message) = self.before_models().map(str::to_owned) else {
            return false;
        };
        self.console.line = Typed::new(message);
        self.connect_one();
        true
    }

    /// Opens `/models` on what is in the box, which waits there.
    pub(crate) fn connect_one(&mut self) {
        self.command = 0;
        self.unsent = false;
        self.go(View::Chat);
        self.drive(Did::Open);
        self.provider_first();
    }

    /// Whoever has no model yet is asked whose they want, not which of two names gets it: the
    /// first model is both.
    fn provider_first(&mut self) {
        if self.connect.step == Step::Aliases && self.no_model() {
            let first = self.roster.as_ref().and_then(|r| r.aliases.first());
            if let Some(alias) = first.map(|a| a.name.clone()) {
                self.drive(Did::AliasChosen(alias));
            }
        }
    }

    /// Whether Theseus cannot answer because no model was ever chosen: nothing is broken then,
    /// and one is to be connected first.
    pub(crate) fn no_model(&self) -> bool {
        self.blocked().is_some()
            && self.unread().is_none()
            && self
                .roster
                .as_ref()
                .is_some_and(|r| r.only.is_none() && r.aliases.iter().all(|a| a.model.is_none()))
    }

    /// What is wrong with the file of models, if it cannot be read.
    pub(crate) fn unread(&self) -> Option<&str> {
        Some(self.roster.as_ref()?.unread.as_ref()?.is(self.lang))
    }

    /// Why Theseus cannot answer now, as far as the engine has said.
    pub(crate) fn blocked(&self) -> Option<&str> {
        // the World names the models, and is away or cannot be written: that is said, not this
        if self.keeps_nothing() {
            return None;
        }
        Some(self.roster.as_ref()?.blocked.as_ref()?.why.is(self.lang))
    }

    /// Keys while `/models` is open. The box is its own then: what was typed to Theseus waits.
    fn connect_key(&mut self, k: KeyEvent) {
        let listed = self.listed();
        let last = listed.len().saturating_sub(1);
        let at = self.connect.pick.min(last);
        let event = match k.code {
            // there was no step before it
            KeyCode::Esc
                if matches!(self.connect.step, Step::Providers { .. }) && self.no_model() =>
            {
                Did::Cancel
            }
            KeyCode::Esc => Did::Back,
            KeyCode::Up => Did::Moved(at.saturating_sub(1)),
            KeyCode::Down => Did::Moved((at + 1).min(last)),
            KeyCode::PageUp => Did::Moved(at.saturating_sub(10)),
            KeyCode::PageDown => Did::Moved((at + 10).min(last)),
            KeyCode::Enter | KeyCode::Tab => {
                let again = k.code == KeyCode::Tab;
                match (listed.get(at), &self.connect.step) {
                    (Some(Listed::Provider(p)), _) => Did::ProviderChosen {
                        provider: (*p).clone(),
                        again,
                    },
                    _ if again => return,
                    (Some(Listed::Alias(a)), _) => Did::AliasChosen(a.name.clone()),
                    (Some(Listed::Way(way)), _) => Did::WayChosen(*way),
                    (Some(Listed::Model(m)), _) => {
                        Did::ModelChosen(format!("{}/{}", m.provider, m.id))
                    }
                    (Some(Listed::Answer(answer, _)), _) => {
                        Did::Answered(Some((*answer).to_owned()))
                    }
                    (None, Step::Settings { .. }) => Did::SettingGiven,
                    (None, Step::Key { .. }) => Did::KeyGiven,
                    (None, Step::SigningIn { .. }) => Did::Answered(None),
                    (None, _) => return,
                }
            }
            KeyCode::Char(_) if k.modifiers.contains(KeyModifiers::ALT) => return,
            code => Did::Typed(code),
        };
        let chosen = matches!(event, Did::ModelChosen(_));
        self.drive(event);
        // What the engine did at once shows now rather than at the next poll.
        self.listen();
        if !self.connect.is_open()
            && std::mem::take(&mut self.unsent)
            && chosen
            && self.blocked().is_none()
        {
            self.submit();
        }
        if !self.connect.is_open() {
            self.connected(chosen);
        }
    }

    // ── World ───────────────────────────────────────────────────────────────────

    pub(crate) fn world_rows(&self) -> Vec<WorldRow> {
        model::world_rows(&self.bundle, &self.world.closed)
    }

    pub(crate) fn world_index(&self, rows: &[WorldRow]) -> usize {
        let key = self.world.at.as_ref();
        rows.iter()
            .position(|r| Some(&world_key(r)) == key)
            // else on the first that is no heading
            .or_else(|| {
                rows.iter()
                    .position(|r| matches!(r, WorldRow::Concept { .. }))
            })
            .unwrap_or(0)
    }

    /// The selected concept's relations: `(rel, other end, outgoing)`.
    pub(crate) fn relations(&self, id: &str) -> Vec<(String, String, bool)> {
        self.bundle
            .related(id, None)
            .into_iter()
            .map(|e| {
                if e.from.as_str() == id {
                    (e.rel.clone(), e.to.to_string(), true)
                } else {
                    (e.rel.clone(), e.from.to_string(), false)
                }
            })
            .collect()
    }

    fn world_key(&mut self, k: KeyEvent) {
        if k.code == KeyCode::Esc {
            return self.go(View::Chat);
        }
        let rows = self.world_rows();
        if rows.is_empty() {
            return;
        }
        let i = self.world_index(&rows);
        if k.code == KeyCode::Enter {
            match &rows[i] {
                WorldRow::Group { ty, .. } => {
                    if !self.world.closed.remove(ty) {
                        self.world.closed.insert(ty.clone());
                    }
                }
                WorldRow::Concept { id } => self.read_concept(id.clone()),
            }
        }
        self.world.at = Some(world_key(&rows[moved(i, k.code, rows.len())]));
    }

    pub(crate) fn go_to_concept(&mut self, id: &str) {
        if let Some(c) = self.bundle.read(id) {
            self.world
                .closed
                .remove(c.ty.as_deref().unwrap_or(model::UNTYPED));
        }
        self.world.at = Some(WorldKey::Concept(id.to_owned()));
    }

    // ── Deck ────────────────────────────────────────────────────────────────────

    /// What the cursor can be on in Work: what needs you, then the goals and the work under each.
    pub(crate) fn deck_rows(&self) -> Vec<DeckKey> {
        let petitions = self.snap.open_petitions().map(|p| DeckKey::Petition(p.id));
        petitions
            .chain(self.snap.proposals.iter().map(|p| DeckKey::Proposal(p.id)))
            .chain(self.work_keys())
            .collect()
    }

    /// The row of Work under the cursor: the one it was put on, else the first that is no heading.
    pub(crate) fn deck_at(&self, rows: &[DeckKey]) -> Option<DeckKey> {
        let heading = |k: &&DeckKey| !matches!(k, DeckKey::Goal(_));
        let first = || rows.iter().find(heading).or(rows.first()).copied();
        self.deck.filter(|k| rows.contains(k)).or_else(first)
    }

    fn deck_key(&mut self, k: KeyEvent) {
        if k.code == KeyCode::Esc {
            if self.keep_waiting() || self.answer.take().is_some() || self.close_proposal() {
                return;
            }
            return self.go(View::Chat);
        }
        let rows = self.deck_rows();
        let Some(here) = self.deck_at(&rows) else {
            return;
        };
        let i = rows.iter().position(|r| *r == here).unwrap_or(0);
        // the answer under the cursor belongs to the petition under the cursor
        if self.deck != Some(rows[i]) {
            self.deck_to(rows[i]);
        }
        let choices = match rows[i] {
            DeckKey::Petition(p) => self.deck_choices(p),
            DeckKey::Proposal(p) => self
                .proposal(p)
                .map_or_else(Vec::new, |p| self.change_choices(p)),
            DeckKey::Work(task) => self.work_acts(task),
            _ => Vec::new(),
        };
        let at = self
            .answer
            .and_then(|picked| choices.iter().position(|(c, _)| *c == picked));
        // ↑ ↓ read on in a change that is open, and move in a card that has the arrows
        let reads = matches!(rows[i], DeckKey::Proposal(p) if self.proposals.read == Some(p));
        match (k.code, rows[i]) {
            (KeyCode::Up | KeyCode::Down, DeckKey::Proposal(p)) if reads => {
                self.proposal_key(p, k.code);
            }
            (KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down, _)
                if at.is_some() || across(k.code) && !choices.is_empty() =>
            {
                let to = at.map_or(0, |i| step(i, k.code)).min(choices.len() - 1);
                self.answer = Some(choices[to].0);
            }
            (KeyCode::Enter, _) if at.is_some() => match choices[at.unwrap_or(0)].0 {
                Choice::Change(p, pick) => self.pick_change(p, pick),
                choice if !self.decides_here(choice) => self.read_first(rows[i], choice),
                choice => {
                    if matches!(rows[i], DeckKey::Work(_)) {
                        self.answer = None;
                    }
                    self.do_here(choice);
                }
            },
            (code, DeckKey::Proposal(p)) if reads || code == KeyCode::Enter => {
                self.proposal_key(p, code);
            }
            (KeyCode::Enter, row) => self.open_deck_row(row),
            (code, _) => self.deck_to(rows[moved(i, code, rows.len())]),
        }
    }

    /// Whether Work shows all the words that `choice` takes. Of work that is offered it has the
    /// title alone, and of a long question only as much as there is room for.
    pub(crate) fn decides_here(&self, choice: Choice) -> bool {
        match choice {
            Choice::Reply(p, _) => self.deck_whole == Some(p),
            _ => !choice.takes_words(),
        }
    }

    /// Opens what the row `row` is about, where all of it can be read, with `choice` under the
    /// cursor.
    fn read_first(&mut self, row: DeckKey, choice: Choice) {
        let work = match row {
            DeckKey::Work(task) => Some(task),
            DeckKey::Petition(p) => self.snap.work_of(p).map(|t| t.id),
            _ => None,
        };
        self.answer = None;
        self.chat.went_on = Some(Instant::now());
        match work {
            Some(task) => {
                self.open_work(task);
                if let Some(s) = self.sessions.get_mut(&task) {
                    s.pick = Some(choice);
                }
            }
            // its card in the talk has it whole
            None => {
                self.go(View::Chat);
                self.chat.pick = Some(choice);
                self.chat.reveal = true;
            }
        }
    }

    fn open_deck_row(&mut self, row: DeckKey) {
        let work = match row {
            DeckKey::Work(task) => Some(task),
            DeckKey::Petition(p) => self.snap.work_of(p).map(|t| t.id),
            _ => None,
        };
        if let Some(task) = work {
            self.open_work(task);
        } else if let Some(id) = self.goal_of(row) {
            self.read_concept(id);
        } else if let Some(cite) = self.cite_of(row) {
            self.read_why(cite);
        }
    }
    pub(crate) fn deck_to(&mut self, key: DeckKey) {
        if self.deck != Some(key) {
            self.deck = Some(key);
            self.proposals.scroll = 0;
            self.proposals.read = None;
            self.proposals.no = None;
            self.answer = None;
        }
    }

    // ── Log ─────────────────────────────────────────────────────────────────────

    pub(crate) fn watches(&self) -> Rc<Vec<WatchGroup>> {
        let changes = &self.git.changes;
        // a change names all that were before it
        let head = changes.last().map(|c| c.commit.hash.clone());
        let mut kept = self.kept_watches.borrow_mut();
        let same = |w: &Watches| {
            std::ptr::eq(w.of.as_ptr(), Arc::as_ptr(&self.snap))
                && w.changes == (changes.len(), head.clone())
        };
        if let Some(watches) = kept.as_ref().filter(|w| same(w)) {
            return watches.all.clone();
        }
        let s = &self.snap;
        let all = Rc::new(model::watches(&s.log, changes, &s.ended, &s.nights));
        *kept = Some(Watches {
            of: Arc::downgrade(&self.snap),
            changes: (changes.len(), head.clone()),
            all: all.clone(),
        });
        all
    }

    /// The watch on screen: the chosen one, else the last night watch (the morning report), else
    /// the last watch.
    pub(crate) fn watch_index(&self, watches: &[WatchGroup]) -> Option<usize> {
        let chosen = self
            .log
            .watch
            .as_ref()
            .and_then(|(d, w)| watches.iter().position(|g| &g.day == d && g.watch == *w));
        chosen
            .or_else(|| watches.iter().rposition(|g| g.watch == Watch::Night))
            .or_else(|| watches.len().checked_sub(1))
    }

    /// What the cursor is on within `group`: the chosen one, else the first entry of the logbook,
    /// else the first change.
    pub(crate) fn item_at(&self, group: &WatchGroup) -> Option<Item> {
        let mut items = group.items.iter().copied();
        let chosen = |item: &Item| Some(self.log_key_of(*item)) == self.log.entry;
        items
            .clone()
            .find(chosen)
            .or_else(|| items.clone().find(|i| matches!(i, Item::Entry(_))))
            .or_else(|| items.next())
    }

    fn log_key_of(&self, item: Item) -> LogKey {
        match item {
            Item::Entry(i) => LogKey::Entry(self.snap.log[i].id),
            Item::Change(k) => LogKey::Change(self.git.changes[k].commit.hash.clone()),
            Item::Ended(k) => LogKey::Ended(self.snap.ended[k].task),
        }
    }

    /// Asks for a correction of the entry under the cursor.
    fn correct(&mut self) {
        let watches = self.watches();
        let item = self
            .watch_index(&watches)
            .and_then(|w| self.item_at(&watches[w]));
        match item {
            Some(Item::Entry(i)) => self.ask(Prompt::Correct(self.snap.log[i].id), None),
            Some(Item::Change(_)) => {
                self.notice = Some((self.lang.app.not_an_entry.into(), false));
            }
            Some(Item::Ended(_)) => {
                self.notice = Some((self.lang.app.not_an_entry_work.into(), false));
            }
            None => {}
        }
    }

    /// Whether the entry `i` cites more than it shows at once.
    pub(crate) fn cites_fold(&self, i: usize) -> bool {
        cites::folded(&self.snap.log[i], self.log.width, self.lang).is_some()
    }

    /// The last citation of the entry `i`, which is under the cursor, that can be chosen now.
    pub(crate) fn last_cite(&self, i: usize) -> usize {
        let e = &self.snap.log[i];
        let shown = match cites::folded(e, self.log.width, self.lang) {
            Some(f) if !self.log.unfolded => f.shown,
            _ => e.cites.len(),
        };
        shown.saturating_sub(1)
    }

    /// The entry under the cursor, if it cites more than it shows at once.
    fn folding(&self) -> Option<usize> {
        let watches = self.watches();
        let w = self.watch_index(&watches)?;
        match self.item_at(&watches[w])? {
            Item::Entry(i) => self.cites_fold(i).then_some(i),
            _ => None,
        }
    }

    /// Unfolds what the entry under the cursor cites, or folds it again.
    fn fold_cites(&mut self) {
        if let Some(i) = self.folding() {
            self.log.unfolded = !self.log.unfolded;
            self.log.cite = self.log.cite.min(self.last_cite(i));
            // they stand at its end
            self.log.scroll = usize::MAX;
        }
    }

    fn log_key(&mut self, k: KeyEvent) {
        let unfolded = self.folding().filter(|_| self.log.unfolded);
        if k.code == KeyCode::Esc {
            return match unfolded {
                Some(_) => self.fold_cites(),
                None => self.go(View::Chat),
            };
        }
        let watches = self.watches();
        let Some(w) = self.watch_index(&watches) else {
            return;
        };
        let Some(item) = self.item_at(&watches[w]) else {
            return;
        };
        let (above, below) = self.log.over;
        // through the rows of what is unfolded, and on from its first and last
        if let Some(i) = unfolded
            && below == 0
            && matches!(k.code, KeyCode::Up | KeyCode::Down)
        {
            let (cites, up) = (&self.snap.log[i].cites, k.code == KeyCode::Up);
            if let Some(to) = cites::row_from(cites, self.log.cite, up, self.log.width) {
                self.log.cite = to;
                self.log.scroll = usize::MAX;
                return;
            }
        }
        match k.code {
            // an entry longer than the window is read before the next one comes
            KeyCode::Up if above > 0 => self.log.scroll -= above.min(3),
            KeyCode::Down if below > 0 => self.log.scroll += below.min(3),
            KeyCode::Left | KeyCode::Right => {
                if let Item::Entry(e) = item {
                    let last = self.last_cite(e);
                    self.log.cite = match k.code {
                        KeyCode::Left => self.log.cite.saturating_sub(1),
                        _ => (self.log.cite + 1).min(last),
                    };
                    // they stand at its end
                    self.log.scroll = usize::MAX;
                }
            }
            KeyCode::Enter => {
                self.select_item(&watches[w], item);
                match item {
                    Item::Entry(e) => self.open_entry(e),
                    Item::Change(c) => {
                        let commit = self.git.changes[c].commit.clone();
                        self.read_diff(commit, None);
                    }
                    Item::Ended(e) => {
                        let task = self.snap.ended[e].task;
                        self.open_work(task);
                    }
                }
            }
            // a day further
            KeyCode::PageUp | KeyCode::PageDown => {
                let to = match k.code {
                    KeyCode::PageUp => w.saturating_sub(1),
                    _ => (w + 1).min(watches.len() - 1),
                };
                if to != w
                    && let Some(&first) = watches[to].items.first()
                {
                    self.select_item(&watches[to], first);
                }
            }
            code => {
                let all = || {
                    watches
                        .iter()
                        .flat_map(|g| g.items.iter().map(move |i| (g, *i)))
                };
                let at = all().position(|(_, i)| i == item).unwrap_or(0);
                if let Some((g, to)) = all().nth(moved(at, code, all().count())) {
                    self.select_item(g, to);
                    if code == KeyCode::Up && to != item {
                        // it is read backwards
                        self.log.scroll = usize::MAX;
                    }
                }
            }
        }
    }

    /// Why the entry `i` says what it says: what the citation under the cursor leads to.
    fn open_entry(&mut self, i: usize) {
        let entry = &self.snap.log[i];
        let last = entry.cites.len().saturating_sub(1);
        let cite = entry.cites.get(self.log.cite.min(last)).cloned();
        self.read_why(cite.unwrap_or(Cite::Ref(Ref::Log(entry.id))));
    }

    pub(crate) fn select_item(&mut self, group: &WatchGroup, item: Item) {
        let key = Some(self.log_key_of(item));
        if self.log.entry != key {
            self.log.cite = 0;
            self.log.unfolded = false;
            self.log.scroll = 0;
        }
        self.log.watch = Some((group.day.clone(), group.watch));
        self.log.entry = key;
    }
}

/// The last of a watch that the ledger tells.
fn last_entry(g: &WatchGroup) -> Option<Item> {
    let entry = |i: &&Item| !matches!(i, Item::Change(_));
    g.items.iter().rev().find(entry).copied()
}

/// How far PgUp and PgDn go in a list.
const PAGE: usize = 10;

/// Where a key takes the cursor of a list of `n` rows from its row `i`.
fn moved(i: usize, code: KeyCode, n: usize) -> usize {
    match code {
        KeyCode::Up => i.saturating_sub(1),
        KeyCode::Down => i + 1,
        KeyCode::PageUp => i.saturating_sub(PAGE),
        KeyCode::PageDown => i + PAGE,
        KeyCode::Home => 0,
        KeyCode::End => n,
        _ => i,
    }
    .min(n.saturating_sub(1))
}

pub(crate) fn world_key(r: &WorldRow) -> WorldKey {
    match r {
        WorldRow::Group { ty, .. } => WorldKey::Group(ty.clone()),
        WorldRow::Concept { id } => WorldKey::Concept(id.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_goes_by_and_ends_where_it_should() {
        let mut chat = ChatScroll {
            height: 20,
            ..ChatScroll::default()
        };
        assert_eq!(chat.glide(1, true), 1, "one row is one step");
        let first = chat.glide(19, true);
        assert!((2..19).contains(&first), "it moves with the key: {first}");
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(chat.glide(19, true), 19);
        assert!(chat.glides.is_none(), "and then it is still");
        assert_eq!(chat.glide(900, false), 900, "at once where nothing moves");
        let far = chat.glide(0, true);
        assert!(far < 20, "no more than a page is seen of a long way: {far}");
    }
}
