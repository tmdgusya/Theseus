//! The TUI's state and what each key does to it. Selections are kept by identity (a concept
//! path, a Task id, an entry id), so a ledger refresh never moves the cursor onto something else.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use theseus_canon::Bundle;
use theseus_genesis::{Event, Line};
use theseus_ledger::{EntryId, ExecutionId, OfferId, PetitionId, Ref, TaskId};

use crate::acts::State;
use crate::art::{ColorMode, Ink, Palette, Renderer};
use crate::genesis::FirstGoal;
use crate::git::Git;
use crate::model::{self, Item, Node, WatchGroup, WorldRow};
use crate::reader::{Cite, Exec, Health, Reader, Signer, Snapshot, Watch};
use crate::sheet::{self, Sheets};
use crate::talk::{Offer, What};
use crate::{Bridge, Reply, Speaking, TuiOptions, entry, is_command, why};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The conversation: where the TUI opens.
    Chat,
    World,
    Thread,
    Deck,
    /// The Log (logbook) view.
    Log,
}

pub(crate) const VIEWS: [(View, &str); 5] = [
    (View::Chat, "Chat"),
    (View::World, "World"),
    (View::Thread, "Thread"),
    (View::Deck, "Deck"),
    (View::Log, "Log"),
];

/// What a first message can be, offered on the opening screen.
pub(crate) const EXAMPLES: [&str; 3] = [
    "What can you do?",
    "Read this project and tell me what needs work",
    "Explain what this project is for, in plain words",
];

/// What the operator can do with the petition under the Deck's cursor. The first only shows why
/// it was asked, so a stray Enter decides nothing.
pub(crate) const ANSWERS: [&str; 5] = ["why", "approve", "reject", "amend", "discuss"];

/// What Enter in the box sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Prompt {
    Say,
    /// Talking a petition over, which leaves it open.
    Discuss(PetitionId),
    Answer(PetitionId),
    Correct(EntryId),
    /// A new wording for a line of the first goal's card.
    Change(Line),
}

impl Prompt {
    /// Enter sends talk, or runs a command. In the other boxes a `/` is a letter like any other.
    pub(crate) fn talks(self) -> bool {
        matches!(self, Prompt::Say | Prompt::Discuss(_))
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
    pub text: String,
}

/// What can be chosen in the conversation while the box is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Start(TaskId),
    Later(TaskId),
    Answer(PetitionId),
    Discuss(PetitionId),
    /// The newest message, whose answer never finished, sent again as it was.
    Resend,
    /// The same message, back in the box.
    Rewrite,
    /// An option of a card, by its place there.
    Do(OfferId, usize),
    NotNow(OfferId),
    /// What a card only shows.
    Look(OfferId),
}

impl Choice {
    /// The card it is on: the choices of one card stand together.
    fn card(self) -> (u8, i64) {
        match self {
            Choice::Start(t) | Choice::Later(t) => (0, t.0),
            Choice::Do(o, _) | Choice::NotNow(o) | Choice::Look(o) => (1, o.0),
            Choice::Resend | Choice::Rewrite => (2, 0),
            Choice::Answer(p) | Choice::Discuss(p) => (3, p.0),
        }
    }
}

/// Offers with a choice in the conversation: the newest. `/start` takes any.
const OFFERS: usize = 6;

pub(crate) struct Console {
    pub input: String,
    /// Cursor position in chars.
    pub cursor: usize,
    pub prompt: Prompt,
    pub asides: Vec<Aside>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WorldKey {
    Group(String),
    Concept(String),
}

#[derive(Default)]
pub(crate) struct WorldSel {
    pub at: Option<WorldKey>,
    /// Some: the cursor is in the selected concept's relations.
    pub rel: Option<usize>,
    pub closed: BTreeSet<String>,
    pub back: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeckKey {
    Petition(PetitionId),
    Exec(ExecutionId),
}

/// Something the engine changed since the last look: it carries an arrival mark until it settles
/// (or, without motion, until a key is pressed while it is on screen).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Fresh {
    Entry(EntryId),
    Exec(ExecutionId),
    Petition(PetitionId),
}

/// How long an arrival mark takes to settle, in four steps.
const SETTLE: Duration = Duration::from_millis(1200);
/// One frame while something moves: at most 10 a second.
const FRAME: Duration = Duration::from_millis(100);
/// A running execution with no journal write for this long has gone quiet: it may be down.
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
    /// The first row the last frame drew, how many it had room for, and how many there are.
    pub at: usize,
    pub height: usize,
    pub rows: usize,
    /// The choice under the cursor, and whether the next frame must bring it into sight.
    pub pick: Option<Choice>,
    pub reveal: bool,
    /// The aside that the next frame shows from its beginning, when what follows it is longer
    /// than the screen.
    pub from: Option<usize>,
    /// The row of the box on the opening screen: where it starts from when the ship sails off.
    pub home_box: u16,
}

/// What the Log's cursor is on: a logbook entry, or a change of the World by its commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LogKey {
    Entry(EntryId),
    Change(String),
}

#[derive(Default)]
pub(crate) struct LogSel {
    /// `None`: the default watch (the last night watch, the morning report).
    pub watch: Option<(String, Watch)>,
    pub entry: Option<LogKey>,
    pub cite: usize,
    /// The citation whose why chain is unfolded, and the chain.
    pub open: Option<(EntryId, usize)>,
    pub why: Vec<why::Line>,
    pub scroll: usize,
    /// Entries that arrived while the TUI ran and have not been on screen yet.
    pub unseen: BTreeSet<EntryId>,
}

/// The TUI without a terminal: feed it keys, let it render into any ratatui frame. [`crate::run`]
/// drives one with crossterm; tests drive one with `TestBackend`.
pub struct Tui {
    pub(crate) bridge: Box<dyn Bridge>,
    pub(crate) palette: Palette,
    pub(crate) mode: ColorMode,
    pub(crate) renderer: Renderer,
    pub(crate) motion: bool,
    poll: Duration,
    started: Instant,
    last_poll: Option<Instant>,
    /// Something on screen changed since the last frame.
    dirty: bool,
    /// The minute the last frame was drawn in: elapsed times tick by the minute.
    drawn_minute: i64,
    /// A readable ledger has been seen: what changes after that is news.
    loaded: bool,
    pub(crate) fresh: BTreeMap<Fresh, Instant>,
    /// Marks drawn in the last frame.
    pub(crate) shown: RefCell<BTreeSet<Fresh>>,
    /// One line on the footer until the next key: why a key did nothing, or what it did.
    /// `true`: in the thread colour.
    pub(crate) notice: Option<(String, bool)>,
    /// Ctrl+C was pressed with something to lose; a second one quits.
    quitting: bool,

    world_root: PathBuf,
    world_print: (usize, u64, Option<SystemTime>),
    pub(crate) bundle: Bundle,
    pub(crate) world_error: Option<String>,
    /// Files of the World that Theseus goes on without, and what is wrong with each.
    pub(crate) broken: Vec<String>,
    /// What the World was last called, for when its page cannot be read.
    pub(crate) titled: Option<String>,
    pub(crate) reader: Reader,
    pub(crate) snap: Snapshot,
    /// The World's history.
    pub(crate) git: Git,
    /// The pages open over a view.
    pub(crate) sheets: Sheets,

    /// When the thread began to run from the ship to the box. `None`: it is there.
    pub(crate) opening: Option<(Instant, Duration)>,
    /// When the first message sent the ship off.
    pub(crate) cast_off: Option<Instant>,
    pub(crate) view: View,
    pub(crate) console: Console,
    /// The example under the cursor on the opening screen.
    pub(crate) example: Option<usize>,
    /// The command under the cursor in the list `/` opens.
    pub(crate) command: usize,
    /// The arrows chose it, rather than what was typed.
    commanded: bool,
    pub(crate) chat: ChatScroll,
    /// The answer being given, as last heard.
    pub(crate) speaking: Option<Speaking>,
    /// Another process is answering.
    pub(crate) elsewhere: bool,
    /// Why options of open cards make no sense now, by card and place.
    pub(crate) moot: BTreeMap<(OfferId, usize), String>,
    /// The engine said something while another view was open.
    pub(crate) unread: bool,
    pub(crate) world: WorldSel,
    pub(crate) thread: Option<Node>,
    pub(crate) deck: Option<DeckKey>,
    /// Which of [`ANSWERS`] is under the cursor.
    pub(crate) answer: usize,
    /// Petitions answered from this Deck: they stay as receipts until the Deck is left.
    pub(crate) answered: Vec<PetitionId>,
    /// What was typed for each prompt and set aside with Esc.
    pub(crate) drafts: BTreeMap<Prompt, String>,
    pub(crate) log: LogSel,
    /// The first goal, once it was talked over while this TUI ran.
    pub(crate) first_goal: Option<FirstGoal>,
    /// The ledger was looked at once.
    pub(crate) opened: bool,
    /// The folder the ship was found in.
    pub(crate) project: Option<String>,
    /// Why nothing can start on this branch, and the World's files when that was asked.
    pub(crate) adrift: Option<String>,
    world_asked: (usize, u64, Option<SystemTime>),
}

impl Tui {
    pub fn new(opts: TuiOptions) -> io::Result<Tui> {
        let bundle = load(&opts.world).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("the World at {}: {e}", opts.world.display()),
            )
        })?;
        let mut tui = Tui {
            bridge: opts.bridge,
            palette: opts.palette,
            mode: opts.color.unwrap_or_else(ColorMode::detect),
            renderer: opts.renderer,
            motion: opts.motion,
            poll: opts.poll,
            started: Instant::now(),
            last_poll: None,
            dirty: true,
            drawn_minute: 0,
            loaded: false,
            fresh: BTreeMap::new(),
            shown: RefCell::default(),
            notice: None,
            quitting: false,
            world_print: fingerprint(&opts.world),
            git: Git::new(opts.world.clone()),
            sheets: Sheets::default(),
            world_root: opts.world,
            bundle,
            world_error: None,
            broken: Vec::new(),
            titled: None,
            reader: Reader::new(&opts.ledger),
            snap: Snapshot::default(),
            opening: (opts.splash && opts.motion).then(|| (Instant::now(), opts.opening)),
            cast_off: None,
            view: View::Chat,
            console: Console {
                input: String::new(),
                cursor: 0,
                prompt: Prompt::Say,
                asides: Vec::new(),
            },
            example: None,
            command: 0,
            commanded: false,
            chat: ChatScroll::default(),
            speaking: None,
            elsewhere: false,
            moot: BTreeMap::new(),
            unread: false,
            world: WorldSel::default(),
            thread: None,
            deck: None,
            answer: 0,
            answered: Vec::new(),
            drafts: BTreeMap::new(),
            log: LogSel::default(),
            first_goal: None,
            opened: false,
            project: opts.project,
            adrift: None,
            world_asked: Default::default(),
        };
        tui.refresh();
        Ok(tui)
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
            return "│││";
        }
        let beat = self.started.elapsed().as_millis() / 250 % 4;
        ["╲╲╲", "│││", "╱╱╱", "│││"][beat as usize]
    }

    /// The opening screen: nothing has been said yet.
    pub(crate) fn at_home(&self) -> bool {
        self.view == View::Chat
            && self.console.asides.is_empty()
            && self.snap.talk.lines.is_empty()
            && self.first_goal.is_none()
    }

    /// The box has the keys: something is typed, or it holds an answer or a correction. When
    /// not, letters still go to it, and the other keys move the view.
    pub(crate) fn typing(&self) -> bool {
        !self.console.input.is_empty() || self.console.prompt != Prompt::Say
    }

    /// The commands that match what is typed, while a command is being typed.
    pub(crate) fn commands(&self) -> Vec<(&'static str, &'static str)> {
        let c = &self.console;
        if !c.prompt.talks() || !c.input.starts_with('/') {
            return Vec::new();
        }
        self.all_commands()
            .into_iter()
            .filter(|(name, _)| name.starts_with(&c.input))
            .collect()
    }

    fn all_commands(&self) -> Vec<(&'static str, &'static str)> {
        let mut all = vec![("/why ", "Show the reason behind something, such as exec/4")];
        all.extend(sheet::COMMANDS);
        all.extend(self.bridge.commands());
        all.push(("/open ", "Open goals, work, history or knowledge"));
        all.push(("/help", "Say what you can do here"));
        all
    }

    /// An execution is at work: running, with its journal written to lately.
    pub(crate) fn live(&self, e: &Exec) -> bool {
        e.status == theseus_ledger::Status::Running && self.quiet(e).is_none()
    }

    /// How long a running execution has gone without a journal write, once that is past
    /// [`QUIET_SECS`]: it may have stopped without saying so.
    pub(crate) fn quiet(&self, e: &Exec) -> Option<i64> {
        let last = e.last_call.max(e.started)?;
        let silent = now() - last;
        (e.status == theseus_ledger::Status::Running && silent >= QUIET_SECS).then_some(silent)
    }

    pub(crate) fn rowing(&self) -> bool {
        self.snap.execs.iter().any(|e| self.live(e))
    }

    /// Something moves on screen: the opening scene, the ship sailing off, the oars while the
    /// crew rows, an arrival settling (and the one frame after, which clears its last step).
    pub fn animating(&self) -> bool {
        self.motion
            && (self.at_home()
                || self.first_goal.as_ref().is_some_and(FirstGoal::moves)
                || self
                    .cast_off
                    .is_some_and(|at| at.elapsed() < CAST_OFF + FRAME)
                || self.rowing()
                || self.speaking.is_some()
                || self.fresh.values().any(|at| at.elapsed() < SETTLE + FRAME))
    }

    /// Whether the screen needs drawing: something changed, something moves, or a minute
    /// passed while the Deck counts one (a live or waiting execution's elapsed time). At rest
    /// nothing is drawn.
    pub fn needs_draw(&self) -> bool {
        let ticking = self.snap.execs.iter().any(|e| {
            matches!(
                e.status,
                theseus_ledger::Status::Running | theseus_ledger::Status::Parked
            )
        });
        self.dirty || self.animating() || (ticking && now() / 60 != self.drawn_minute)
    }

    /// The next frame is drawn whatever happens (the terminal was resized).
    pub fn touch(&mut self) {
        self.dirty = true;
    }

    pub(crate) fn drawn(&mut self) {
        self.dirty = false;
        self.drawn_minute = now() / 60;
    }

    /// The arrival mark for `f` in this frame: `█▓▒░` as it settles, or `•` until seen when
    /// nothing moves.
    pub(crate) fn mark(&self, f: Fresh) -> Option<char> {
        let at = self.fresh.get(&f)?;
        self.shown.borrow_mut().insert(f);
        if !self.motion {
            return Some('•');
        }
        let step = at.elapsed().as_millis() / (SETTLE.as_millis() / 4);
        ['█', '▓', '▒', '░'].get(step as usize).copied()
    }

    /// How long the event loop may sleep: one frame while something moves, else until the
    /// next poll.
    pub fn wait(&self) -> Duration {
        let next_poll = self
            .last_poll
            .map_or(Duration::ZERO, |at| self.poll.saturating_sub(at.elapsed()));
        if self.animating() || self.speaking.is_some() || self.git.busy() {
            next_poll.min(FRAME)
        } else {
            next_poll
        }
    }

    pub fn refresh_if_due(&mut self) {
        let heard = self.bridge.speaking();
        let mut over = false;
        if heard != self.speaking {
            // an answer that ends is in the ledger: read it now, so that it never blinks out
            let len = |s: &Option<Speaking>| s.as_ref().map_or(0, |s| s.text.len());
            over = heard.is_none() || len(&heard) < len(&self.speaking);
            self.speaking = heard;
            self.dirty = true;
        }
        self.hear_git();
        if over || self.last_poll.is_none_or(|at| at.elapsed() >= self.poll) {
            self.refresh();
        }
    }

    /// Takes what git's threads have read.
    fn hear_git(&mut self) {
        let (news, pages) = self.git.heard();
        self.dirty |= news || !pages.is_empty();
        for read in pages {
            self.page_read(read);
        }
    }

    /// Looks at the ledger and the Canon now.
    pub fn refresh(&mut self) {
        self.last_poll = Some(Instant::now());
        let print = fingerprint(&self.world_root);
        if print != self.world_print {
            self.world_print = print;
            self.dirty = true;
            match load(&self.world_root) {
                Ok(b) => {
                    self.bundle = b;
                    self.world_error = None;
                }
                Err(e) => self.world_error = Some(e.to_string()),
            }
        }
        self.hear_git();
        if self.view == View::Log {
            self.git.look();
        }
        if !self.opened || self.world_asked != self.world_print {
            self.world_asked = self.world_print;
            self.adrift = match self.is_blank() {
                true => self.bridge.adrift(),
                false => None,
            };
            self.inspect_world();
        }
        let elsewhere = self.speaking.is_none() && self.reader.answered_elsewhere();
        self.dirty |= elsewhere != self.elsewhere;
        self.elsewhere = elsewhere;
        let health = self.reader.health.clone();
        if let Some(snap) = self.reader.poll()
            && snap != self.snap
        {
            if self.loaded {
                self.arrivals(&snap);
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
                        f.since = 0;
                    }
                    self.chat = ChatScroll::default();
                }
            }
            self.snap = snap;
            if let Some(group) = tail {
                self.follow(&group);
            }
            self.reopen_why();
            self.dirty = true;
            if let Some(line) = shows {
                self.show(&line);
            }
        }
        self.weigh_cards();
        self.loaded |= self.reader.health == Health::Ok;
        if self.reader.health != health {
            self.dirty = true;
        }
        self.watch_first_goal();
        self.opened = true;
        for news in self.bridge.news() {
            if news.as_ref().is_ok_and(String::is_empty) {
                continue;
            }
            self.hear(news);
            self.unread |= self.view != View::Chat;
            self.dirty = true;
        }
        if self.motion {
            let before = self.fresh.len();
            self.fresh.retain(|_, at| at.elapsed() < SETTLE);
            self.dirty |= self.fresh.len() != before;
        }
    }

    /// The World's own page is there and cannot be read.
    pub(crate) fn world_page_broken(&self) -> bool {
        let mut broken = self.bundle.unreadable();
        broken.any(|(id, _)| id.as_str() == "world.md")
    }

    /// Notes what the World is called and which of its files are left out.
    fn inspect_world(&mut self) {
        let world = self.bundle.concepts().find(|c| c.is_type("World"));
        if let Some(title) = world.and_then(|c| c.title.clone()) {
            self.titled = Some(title);
        }
        // the page that says what the project is for comes first
        let mut files: Vec<_> = self.bundle.unreadable().collect();
        files.sort_by_key(|(id, _)| id.as_str() != "world.md");
        let mut broken: Vec<String> = files
            .into_iter()
            .map(|(id, why)| format!("{id} is left out: {why}"))
            .collect();
        let told = |line: &String| {
            let mut files = self.bundle.unreadable();
            files.any(|(id, _)| line.starts_with(&format!("{id} ")))
        };
        let more = self.bridge.trouble();
        broken.extend(more.into_iter().filter(|line| !told(line)));
        self.broken = broken;
    }

    /// Stamps what `snap` brings that the screen does not show yet: new logbook entries, new
    /// executions or ones whose status changed, new petitions.
    fn arrivals(&mut self, snap: &Snapshot) {
        let now = Instant::now();
        let old = &self.snap;
        let logged: BTreeSet<EntryId> = old.log.iter().map(|e| e.id).collect();
        let asked: BTreeSet<PetitionId> = old.petitions.iter().map(|p| p.id).collect();
        let mut fresh = Vec::new();
        for e in snap.log.iter().filter(|e| !logged.contains(&e.id)) {
            fresh.push(Fresh::Entry(e.id));
            self.log.unseen.insert(e.id);
        }
        for e in &snap.execs {
            if old.execs.iter().find(|o| o.id == e.id).map(|o| o.status) != Some(e.status) {
                fresh.push(Fresh::Exec(e.id));
            }
        }
        for p in snap.open_petitions().filter(|p| !asked.contains(&p.id)) {
            fresh.push(Fresh::Petition(p.id));
        }
        for f in fresh {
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
        let last = self
            .watches()
            .into_iter()
            .find(|g| &g.day == day && g.watch == *watch)
            .and_then(|g| last_entry(&g));
        if let Some(i) = last {
            self.select_item(i);
        }
    }

    // ── keys ────────────────────────────────────────────────────────────────────

    /// Handles one key. `false`: the operator quit.
    pub fn key(&mut self, k: KeyEvent) -> bool {
        self.dirty = true;
        if !self.motion {
            // a mark that was on screen when a key came has been seen
            for f in self.shown.take() {
                self.fresh.remove(&f);
            }
        }
        self.notice = None;
        let quitting = std::mem::take(&mut self.quitting);
        self.opening = None;
        if k.modifiers.contains(KeyModifiers::CONTROL) {
            match k.code {
                KeyCode::Char('c') => return self.quit(quitting),
                KeyCode::Char('t') => {
                    self.palette = self.palette.next();
                    self.notice = Some((
                        format!("theme {} · Ctrl+T for the next", self.palette.name),
                        false,
                    ));
                }
                KeyCode::Char('e')
                    if self.view == View::Log && !self.typing() && self.sheet().is_none() =>
                {
                    self.correct();
                }
                _ => {}
            }
            return true;
        }
        match k.code {
            KeyCode::Enter
                if k.modifiers
                    .intersects(KeyModifiers::ALT | KeyModifiers::SHIFT) =>
            {
                if !self.console.input.is_empty() {
                    self.insert("\n");
                }
            }
            KeyCode::F(n @ 1..=5) => self.go(VIEWS[usize::from(n - 1)].0),
            KeyCode::Tab if !self.commands().is_empty() => self.complete(),
            KeyCode::Tab => self.turn(1),
            KeyCode::BackTab => self.turn(VIEWS.len() - 1),
            KeyCode::Char(ch) if !k.modifiers.contains(KeyModifiers::ALT) => {
                self.insert(ch.encode_utf8(&mut [0; 4]));
            }
            KeyCode::Char(_) => {}
            _ if self.typing() => self.box_key(k),
            _ => self.view_key(k),
        }
        true
    }

    /// Text pasted into the terminal goes into the box as one piece, its line breaks and tabs
    /// with it: a line break in it is never an Enter.
    pub fn paste(&mut self, text: &str) {
        self.dirty = true;
        self.opening = None;
        self.insert(&entry::pasted(text));
    }

    fn insert(&mut self, text: &str) {
        let c = &mut self.console;
        let i = byte_at(&c.input, c.cursor);
        c.input.insert_str(i, text);
        c.cursor += text.chars().count();
        self.command = 0;
        self.commanded = false;
        self.example = None;
    }

    /// Opens `view`. An answer or a correction belongs to the row it is about, so leaving that
    /// row sets it aside.
    fn go(&mut self, view: View) {
        if view != self.view && self.console.prompt != Prompt::Say {
            self.set_aside();
        }
        self.view = view;
        if view == View::Chat {
            self.unread = false;
        }
        if view != View::Deck {
            self.answered.clear();
        }
    }

    fn turn(&mut self, by: usize) {
        let at = VIEWS.iter().position(|(v, _)| *v == self.view).unwrap_or(0);
        self.go(VIEWS[(at + by) % VIEWS.len()].0);
    }

    /// Puts the command under the cursor in the box.
    fn complete(&mut self) {
        let list = self.commands();
        if let Some((name, _)) = list.get(self.command.min(list.len().saturating_sub(1))) {
            self.console.input = (*name).to_owned();
            self.console.cursor = name.chars().count();
            self.command = 0;
            self.commanded = false;
        }
    }

    /// `false` quits. With voyages at sea or a message not sent, the first press only says what
    /// quitting does.
    fn quit(&mut self, confirmed: bool) -> bool {
        let n = self.bridge.at_sea();
        let unsent = !self.console.input.trim().is_empty() || !self.drafts.is_empty();
        if (n == 0 && !unsent) || confirmed {
            return false;
        }
        let what = if n == 1 {
            "1 voyage at sea stops".to_owned()
        } else {
            format!("{n} voyages at sea stop")
        };
        let what = match (n, unsent) {
            (0, _) => "What you typed is not sent yet".to_owned(),
            (_, false) => format!("{what} where it stands if you quit"),
            (_, true) => format!("What you typed is not sent, and {what}"),
        };
        self.notice = Some((format!("{what} · Ctrl+C again to quit"), true));
        self.quitting = true;
        true
    }

    fn view_key(&mut self, k: KeyEvent) {
        if self.sheet_key(k) {
            return;
        }
        match self.view {
            View::Chat => self.chat_key(k),
            View::World => self.world_key(k),
            View::Thread => self.thread_key(k),
            View::Deck => self.deck_key(k),
            View::Log => self.log_key(k),
        }
    }

    fn chat_key(&mut self, k: KeyEvent) {
        if self.first_goal_key(k) {
            return;
        }
        if self.at_home() {
            let last = EXAMPLES.len() - 1;
            match k.code {
                KeyCode::Down => self.example = Some(self.example.map_or(0, |i| (i + 1).min(last))),
                KeyCode::Up => self.example = self.example.and_then(|i| i.checked_sub(1)),
                KeyCode::Esc => self.example = None,
                KeyCode::Enter => match self.example.take() {
                    Some(i) => {
                        self.insert(EXAMPLES[i]);
                        self.submit();
                    }
                    None => self.notice = Some(("type a message first".into(), false)),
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
            KeyCode::Left | KeyCode::Right if !choices.is_empty() => {
                // the card nearest the box first
                let nearest = choices.last().map(|c| c.card());
                let to = match (at, k.code) {
                    (None, _) => choices
                        .iter()
                        .position(|c| Some(c.card()) == nearest)
                        .unwrap_or(0),
                    (Some(i), KeyCode::Left) => i.saturating_sub(1),
                    (Some(i), _) => (i + 1).min(choices.len() - 1),
                };
                self.chat.pick = Some(choices[to]);
                self.chat.reveal = true;
                return;
            }
            KeyCode::Enter if at.is_some() => return self.choose(choices[at.unwrap_or(0)]),
            KeyCode::Esc if at.is_some() => {
                self.chat.pick = None;
                return;
            }
            KeyCode::Esc if self.speaking.is_some() => {
                self.bridge.hush();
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
            KeyCode::Enter => {
                self.notice = Some(("type a message first".into(), false));
                return;
            }
            _ => return,
        };
        // at the end again: follow what comes
        let last = c.rows.saturating_sub(c.height);
        c.top = c.top.filter(|top| *top < last);
        c.at = c.top.unwrap_or(last);
    }

    /// What the conversation lets the sovereign choose now, in the order it stands on the screen:
    /// the work offered and the open cards, then the petitions that wait.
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
        let start = |out: &mut Vec<Choice>, o: &Offer| {
            out.push(Choice::Start(o.task));
            if !o.put_off {
                out.push(Choice::Later(o.task));
            }
        };
        let again = talk.unanswered().map(|(id, ..)| id.0);
        let mut out = Vec::new();
        for line in &talk.lines {
            let What::Said {
                offers: here, acts, ..
            } = &line.what
            else {
                continue;
            };
            for o in here {
                if offers.contains(&o.task) && back != Some(o) {
                    start(&mut out, o);
                }
            }
            for a in acts.iter().filter(|a| a.state == State::Open) {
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
        if let Some(o) = back {
            start(&mut out, o);
        }
        for p in self.snap.open_petitions() {
            out.extend([Choice::Answer(p.id), Choice::Discuss(p.id)]);
        }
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

    /// Opens what `line` shows, from the conversation.
    fn show(&mut self, line: &str) {
        let reply = self.say(line, View::Chat);
        if reply.is_ok() && self.view != View::Chat {
            self.notice = Some(("opened for you · Esc goes back to the talk".into(), false));
        }
        self.hear(reply);
    }

    fn choose(&mut self, choice: Choice) {
        self.chat.pick = None;
        self.chat.top = None;
        let (task, start) = match choice {
            Choice::Answer(p) => {
                self.go(View::Deck);
                self.deck_to(DeckKey::Petition(p));
                return;
            }
            Choice::Discuss(p) => return self.ask(Prompt::Discuss(p), None),
            Choice::Do(..) | Choice::NotNow(_) | Choice::Look(_) => return self.pick(choice),
            Choice::Start(t) => (t, true),
            Choice::Later(t) => (t, false),
            Choice::Resend | Choice::Rewrite => return self.say_again(choice),
        };
        let reply = self.bridge.decide(task, start);
        self.hear(reply);
        self.refresh();
    }

    /// The newest message once more: sent as it was, or back in the box to be changed.
    fn say_again(&mut self, how: Choice) {
        let Some((_, text, about)) = self.snap.talk.unanswered() else {
            return;
        };
        let text = text.to_owned();
        // a question answered meanwhile is not talked over any more
        let about = about.filter(|p| self.snap.open_petitions().any(|q| q.id == *p));
        if how == Choice::Rewrite {
            return self.ask(about.map_or(Prompt::Say, Prompt::Discuss), Some(&text));
        }
        let reply = match about {
            Some(p) => self.bridge.discuss(p, &text),
            None => self.bridge.submit(&text),
        };
        self.hear(reply);
        self.refresh();
    }

    /// Does what was picked on a card.
    fn pick(&mut self, choice: Choice) {
        let reply = match choice {
            Choice::Do(o, n) => self.bridge.choose(o, Some(n)),
            Choice::NotNow(o) => self.bridge.choose(o, None),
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
        let c = &mut self.console;
        c.prompt = prompt;
        c.input = match prefill {
            Some(p) => p.to_owned(),
            None => self.drafts.remove(&prompt).unwrap_or_default(),
        };
        c.cursor = c.input.chars().count();
    }

    /// Keeps what is typed under its prompt, so a later `ask` brings it back.
    fn stash(&mut self) {
        let c = &mut self.console;
        let text = std::mem::take(&mut c.input);
        c.cursor = 0;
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
    }

    fn talk_again(&mut self) {
        let c = &mut self.console;
        c.prompt = Prompt::Say;
        c.input = self.drafts.remove(&Prompt::Say).unwrap_or_default();
        c.cursor = c.input.chars().count();
    }

    fn box_key(&mut self, k: KeyEvent) {
        let listed = self.commands().len();
        let home = self.at_home();
        let c = &mut self.console;
        match k.code {
            KeyCode::Esc if c.prompt != Prompt::Say => self.set_aside(),
            KeyCode::Esc => {
                c.input.clear();
                c.cursor = 0;
            }
            KeyCode::Enter => self.submit(),
            KeyCode::Backspace if c.cursor > 0 => {
                c.cursor -= 1;
                let i = byte_at(&c.input, c.cursor);
                c.input.remove(i);
                self.command = 0;
            }
            KeyCode::Delete if c.cursor < c.input.chars().count() => {
                let i = byte_at(&c.input, c.cursor);
                c.input.remove(i);
                self.command = 0;
            }
            KeyCode::Left => c.cursor = c.cursor.saturating_sub(1),
            KeyCode::Right => c.cursor = (c.cursor + 1).min(c.input.chars().count()),
            KeyCode::Home => c.cursor = 0,
            KeyCode::End => c.cursor = c.input.chars().count(),
            KeyCode::Up if listed > 0 => {
                self.command = self.command.saturating_sub(1);
                self.commanded = true;
            }
            KeyCode::Down if listed > 0 => {
                self.command = (self.command + 1).min(listed - 1);
                self.commanded = true;
            }
            // reading on while a message is half written
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown
                if c.prompt == Prompt::Say && !home =>
            {
                self.view_key(k);
            }
            _ => {}
        }
    }

    /// Sends what is in the box. A refusal keeps the line and the prompt, to try again. A
    /// message goes to the conversation; an answer or a correction stays with the row it was
    /// about, and what came of it shows on the footer.
    fn submit(&mut self) {
        // A command chosen from the list runs. The start of one is only filled in: whoever typed
        // it has not said yet that this is the one. So is one that wants more.
        if let Some((name, _)) = self.commands().get(self.command)
            && *name != self.console.input
        {
            let chosen = self.commanded;
            self.complete();
            if name.ends_with(' ') {
                return;
            }
            if !chosen {
                self.notice = Some((format!("Enter again runs {name}"), false));
                return;
            }
        }
        let mut text = entry::message(&self.console.input);
        let command = self.console.prompt.talks() && is_command(&text);
        if !self.console.prompt.talks() || command {
            text = entry::one_line(&text);
        }
        if text.is_empty() {
            self.notice = Some(("nothing to send yet".into(), false));
            return;
        }
        let prompt = self.console.prompt;
        if prompt == Prompt::Say && !command && self.first_goal_said(&text) {
            return;
        }
        let reply = match prompt {
            Prompt::Say => self.speak(&text, command),
            // a command is one also in the box a question is talked over in
            Prompt::Discuss(_) if command => {
                let reply = self.speak(&text, command);
                // which stays, unless the command left the talk
                if self.console.prompt != prompt && self.view == View::Chat {
                    self.ask(prompt, None);
                }
                reply
            }
            Prompt::Discuss(p) => self.bridge.discuss(p, &text),
            Prompt::Answer(p) => self.bridge.answer_petition(p, &text),
            Prompt::Correct(e) => self.bridge.request_correction(e, &text),
            Prompt::Change(line) => self.bridge.first_goal(Event::Edited {
                line,
                text: text.clone(),
            }),
        };
        let sent = reply.is_ok();
        if !prompt.talks() {
            self.notice = match &reply {
                Ok(said) if said.is_empty() => None,
                Ok(said) => Some((said.clone(), false)),
                Err(why) => Some((format!("✗ {why}"), true)),
            };
        }
        self.hear(reply);
        if !sent {
            return;
        }
        self.drafts.remove(&prompt);
        // else a command left the talk, and with it the question
        if self.console.prompt == prompt {
            self.console.input.clear();
            self.console.cursor = 0;
            if !command {
                self.talk_again();
            }
        }
        // The engine may have written already; show it now rather than at the next poll.
        self.refresh();
        match prompt {
            Prompt::Answer(p) => {
                self.answered.push(p);
                let woke = self.snap.petitions.iter().find(|q| q.id == p);
                if let Some(e) = woke.map(|q| q.execution)
                    && self.snap.execs.iter().any(|x| x.id == e)
                {
                    self.deck = Some(DeckKey::Exec(e));
                }
            }
            Prompt::Correct(e) => {
                let fix = self.snap.log.iter().rev().find(|x| x.corrects == Some(e));
                if let Some(fix) = fix {
                    self.log.watch = Some((fix.day().to_owned(), fix.watch));
                    self.log.entry = Some(LogKey::Entry(fix.id));
                    self.log.cite = 0;
                }
            }
            Prompt::Change(_) => self.card_changed(),
            Prompt::Discuss(_) if !command => {
                self.chat.top = None;
                self.go(View::Chat);
            }
            Prompt::Say | Prompt::Discuss(_) => {}
        }
    }

    /// Talk, or a command, from whatever view it was typed on.
    fn speak(&mut self, text: &str, command: bool) -> Reply {
        let home = self.at_home();
        let from = self.view;
        self.chat.top = None;
        self.go(View::Chat);
        let reply = self.say(text, from);
        // what the engine took without a word shows through the ledger
        if reply.as_ref().map_or(true, |said| !said.is_empty()) {
            self.chat.from = Some(self.console.asides.len());
            self.aside(Speaker::You, text.to_owned());
        }
        let went = home && !(command && reply == Ok(String::new()));
        self.cast_off = (went && self.motion).then(Instant::now);
        reply
    }

    pub(crate) fn hear(&mut self, reply: Reply) {
        match reply {
            Ok(r) if r.is_empty() => {}
            Ok(r) => self.aside(Speaker::Theseus, r),
            Err(e) => self.aside(Speaker::Refused, e),
        }
    }

    pub(crate) fn aside(&mut self, who: Speaker, text: String) {
        let after = self.snap.talk.last();
        self.console.asides.push(Aside { after, who, text });
    }

    /// `/why`, `/open`, `/read`, `/history` and `/help` the TUI answers itself, by going there;
    /// every other line goes to the bridge. `from` is the view it was typed on.
    fn say(&mut self, line: &str, from: View) -> Reply {
        if line == "/help" {
            return Ok(self.help());
        }
        if let Some(reply) = self.page_command(line, from) {
            return reply;
        }
        if let Some(name) = line.strip_prefix("/open").map(str::trim) {
            self.go(match name {
                "chat" => View::Chat,
                "goals" | "thread" => View::Thread,
                "work" | "deck" => View::Deck,
                "history" | "log" => View::Log,
                "knowledge" | "world" => View::World,
                _ => return Err("/open goals, work, history or knowledge".into()),
            });
            return Ok(String::new());
        }
        match line.strip_prefix("/why") {
            Some(rest) if rest.is_empty() || rest.starts_with(' ') => self.why(rest.trim()),
            _ => self.bridge.submit(line),
        }
    }

    fn help(&self) -> String {
        let mut out = String::from(
            "Say it in your own words, such as “show me what happened” or “stop dreaming”. What \
             Theseus would do comes on a card, and nothing happens until you pick a button with ← → \
             and Enter. Typing never decides.\n\nCommands\n",
        );
        for (name, what) in self.all_commands() {
            out.push_str(&format!("{name:<11} {what}\n"));
        }
        out.push_str(
            "\nViews (Tab, or F1 to F5)\n\
             World       what Theseus knows and believes about the project\n\
             Thread      the goals, and the work that serves each\n\
             Deck        what needs you, and what the crews are doing\n\
             Log         what happened, and why\n\n\
             Alt+Enter starts a new line. Ctrl+T changes the theme. Ctrl+C quits.",
        );
        out
    }

    /// Shows where `target` came from: an execution or an open petition on the Deck with its why
    /// chain, a logbook entry (or the Captain's decision on an answered petition) in the Log with
    /// its first citation unfolded, a Task on the Thread, a concept in the World, a plank's lineage
    /// on a page over the Log. Why work was done, or a step of it, opens whole, as a page.
    fn why(&mut self, target: &str) -> Reply {
        let usage = "/why <exec/N | petition/N | log/N | task/N | plank@vN | concept>";
        if target.is_empty() {
            return Err(usage.into());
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
                if !self.snap.execs.iter().any(|e| e.id == id) {
                    return Err(format!("{id} is not on the Deck"));
                }
                self.view = View::Deck;
                self.deck = Some(DeckKey::Exec(id));
                self.read_why(cite);
            }
            Cite::Ref(Ref::Petition(id)) => {
                let p = self.snap.petitions.iter().find(|p| p.id == id);
                let Some(p) = p else {
                    return Err(format!("{id} is not in the ledger"));
                };
                if p.answer.is_none() {
                    self.view = View::Deck;
                    self.deck = Some(DeckKey::Petition(id));
                } else {
                    let cite = Cite::Ref(Ref::Petition(id));
                    let decision = self.snap.log.iter().find_map(|e| {
                        let k = e.cites.iter().position(|c| *c == cite)?;
                        (e.signer == Signer::Captain).then_some((e.id, k))
                    });
                    let (entry, k) = decision
                        .ok_or_else(|| format!("{id} is answered, but no decision cites it"))?;
                    self.show_entry(entry, k);
                }
            }
            Cite::Ref(Ref::Log(id)) => {
                if !self.snap.log.iter().any(|e| e.id == id) {
                    return Err(format!("{id} is not in the logbook"));
                }
                self.show_entry(id, 0);
            }
            Cite::Task(id) => {
                self.show_task(id)?;
                self.read_why(cite);
            }
            Cite::Other(name) => {
                let id = self
                    .concept_named(&name)?
                    .ok_or_else(|| format!("{name}: no such record or concept; {usage}"))?;
                self.view = View::World;
                self.go_to_concept(&id);
            }
        }
        Ok(String::new())
    }

    fn show_task(&mut self, id: TaskId) -> Result<(), String> {
        if self.snap.task(id).is_none() {
            return Err(format!("{id} is not in the ledger"));
        }
        self.view = View::Thread;
        self.thread = Some(Node::Task(id));
        Ok(())
    }

    /// The Log at `id`, in its watch, with its citation `cite` unfolded.
    fn show_entry(&mut self, id: EntryId, cite: usize) {
        let Some(e) = self.snap.log.iter().find(|e| e.id == id) else {
            return;
        };
        self.view = View::Log;
        self.log.watch = Some((e.day().to_owned(), e.watch));
        self.log.entry = Some(LogKey::Entry(id));
        self.log.cite = cite;
        self.log.open = Some((id, cite));
        self.log.scroll = 0;
        self.reopen_why();
    }

    // ── World ───────────────────────────────────────────────────────────────────

    pub(crate) fn world_rows(&self) -> Vec<WorldRow> {
        model::world_rows(&self.bundle, &self.world.closed)
    }

    pub(crate) fn world_index(&self, rows: &[WorldRow]) -> usize {
        let key = self.world.at.as_ref();
        rows.iter()
            .position(|r| Some(&world_key(r)) == key)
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

    pub(crate) fn selected_concept(&self) -> Option<String> {
        let rows = self.world_rows();
        match rows.get(self.world_index(&rows))? {
            WorldRow::Concept { id } => Some(id.clone()),
            WorldRow::Group { .. } => None,
        }
    }

    fn world_key(&mut self, k: KeyEvent) {
        let rows = self.world_rows();
        if rows.is_empty() {
            return;
        }
        let i = self.world_index(&rows);
        if k.code == KeyCode::PageDown
            && let WorldRow::Concept { id } = &rows[i]
        {
            return self.read_concept(id.clone());
        }
        if let Some(r) = self.world.rel {
            let rels = self
                .selected_concept()
                .map(|id| self.relations(&id))
                .unwrap_or_default();
            match k.code {
                KeyCode::Up => self.world.rel = Some(r.saturating_sub(1)),
                KeyCode::Down => {
                    self.world.rel = Some((r + 1).min(rels.len().saturating_sub(1)));
                }
                KeyCode::Esc | KeyCode::Left => self.world.rel = None,
                KeyCode::Enter | KeyCode::Right => match rels.get(r) {
                    Some((_, to, _)) if self.bundle.read(to).is_some() => {
                        let to = to.clone();
                        if let Some(from) = self.selected_concept() {
                            self.world.back.push(from);
                        }
                        self.go_to_concept(&to);
                    }
                    Some((_, to, _)) => {
                        self.notice = Some((
                            format!("{to} is not in this World: nothing to follow"),
                            false,
                        ));
                    }
                    None => {}
                },
                KeyCode::Backspace => self.world_back(),
                _ => {}
            }
            return;
        }
        match k.code {
            KeyCode::Up => self.world.at = Some(world_key(&rows[i.saturating_sub(1)])),
            KeyCode::Down => self.world.at = Some(world_key(&rows[(i + 1).min(rows.len() - 1)])),
            KeyCode::Enter | KeyCode::Right => match &rows[i] {
                WorldRow::Group { ty, .. } => {
                    if !self.world.closed.remove(ty) {
                        self.world.closed.insert(ty.clone());
                    }
                }
                WorldRow::Concept { id } => self.enter_relations(id),
            },
            KeyCode::Backspace => self.world_back(),
            KeyCode::Esc => self.go(View::Chat),
            _ => {}
        }
    }

    /// Puts the cursor in the relations of the concept `id`, the one selected.
    pub(crate) fn enter_relations(&mut self, id: &str) {
        if self.relations(id).is_empty() {
            let title = self.bundle.read(id).map_or(id, why::title);
            self.notice = Some((format!("{title} has no relations to follow"), false));
        } else {
            self.world.rel = Some(0);
        }
    }

    fn world_back(&mut self) {
        match self.world.back.pop() {
            Some(id) => self.go_to_concept(&id),
            None => self.notice = Some(("nothing to go back to".into(), false)),
        }
    }

    pub(crate) fn go_to_concept(&mut self, id: &str) {
        if let Some(c) = self.bundle.read(id) {
            self.world
                .closed
                .remove(c.ty.as_deref().unwrap_or(model::UNTYPED));
        }
        self.world.at = Some(WorldKey::Concept(id.to_owned()));
        self.world.rel = None;
    }

    // ── Thread ──────────────────────────────────────────────────────────────────

    fn thread_key(&mut self, k: KeyEvent) {
        if k.code == KeyCode::Esc {
            return self.go(View::Chat);
        }
        let rows = model::thread_rows(&self.bundle, &self.snap);
        if rows.is_empty() {
            return;
        }
        let i = rows
            .iter()
            .position(|r| Some(&r.node) == self.thread.as_ref())
            .unwrap_or(0);
        let j = match k.code {
            KeyCode::Up => i.saturating_sub(1),
            KeyCode::Down => (i + 1).min(rows.len() - 1),
            KeyCode::PageDown => {
                self.thread = Some(rows[i].node.clone());
                match &rows[i].node {
                    Node::Goal(id) => self.read_concept(id.clone()),
                    Node::Task(id) => self.read_why(Cite::Task(*id)),
                    _ => {}
                }
                return;
            }
            _ => return,
        };
        self.thread = Some(rows[j].node.clone());
    }

    // ── Deck ────────────────────────────────────────────────────────────────────

    pub(crate) fn deck_rows(&self) -> Vec<DeckKey> {
        let petitions = self.snap.open_petitions().map(|p| DeckKey::Petition(p.id));
        petitions
            .chain(self.snap.execs.iter().map(|e| DeckKey::Exec(e.id)))
            .collect()
    }

    fn deck_key(&mut self, k: KeyEvent) {
        if k.code == KeyCode::Esc {
            return self.go(View::Chat);
        }
        let rows = self.deck_rows();
        if rows.is_empty() {
            return;
        }
        let i = rows.iter().position(|r| Some(*r) == self.deck).unwrap_or(0);
        // the answer under the cursor belongs to the petition under the cursor
        if self.deck != Some(rows[i]) {
            self.deck = Some(rows[i]);
            self.answer = 0;
        }
        match (k.code, rows[i]) {
            (KeyCode::PageDown | KeyCode::Enter, DeckKey::Exec(e)) => {
                self.read_why(Cite::Ref(Ref::Exec(e)));
            }
            (KeyCode::PageDown, DeckKey::Petition(p)) => {
                self.read_why(Cite::Ref(Ref::Petition(p)));
            }
            (KeyCode::Up, _) => self.deck_to(rows[i.saturating_sub(1)]),
            (KeyCode::Down, _) => self.deck_to(rows[(i + 1).min(rows.len() - 1)]),
            (KeyCode::Left, DeckKey::Petition(_)) => self.answer = self.answer.saturating_sub(1),
            (KeyCode::Right, DeckKey::Petition(_)) => {
                self.answer = (self.answer + 1).min(ANSWERS.len() - 1);
            }
            (KeyCode::Enter, DeckKey::Petition(p)) => {
                // choosing starts an answer; one set aside comes back instead, whole
                let kept = self.drafts.contains_key(&Prompt::Answer(p));
                if ANSWERS[self.answer] == "discuss" {
                    return self.ask(Prompt::Discuss(p), None);
                }
                let prefill = match ANSWERS[self.answer] {
                    "why" => return self.read_why(Cite::Ref(Ref::Petition(p))),
                    _ if kept => None,
                    "amend" => Some("amend: "),
                    word => Some(word),
                };
                self.ask(Prompt::Answer(p), prefill);
            }
            _ => {}
        }
    }

    fn deck_to(&mut self, key: DeckKey) {
        if self.deck != Some(key) {
            self.deck = Some(key);
            self.answer = 0;
        }
    }

    // ── Log ─────────────────────────────────────────────────────────────────────

    pub(crate) fn watches(&self) -> Vec<WatchGroup> {
        model::watches(&self.snap.log, &self.git.changes, &self.snap.nights)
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
                let said = "this is a change of the World, not an entry of the logbook";
                self.notice = Some((said.into(), false));
            }
            None => {}
        }
    }

    fn log_key(&mut self, k: KeyEvent) {
        if k.code == KeyCode::Esc && self.log.open.is_none() {
            return self.go(View::Chat);
        }
        let watches = self.watches();
        let Some(w) = self.watch_index(&watches) else {
            return;
        };
        let group = &watches[w];
        let Some(item) = self.item_at(group) else {
            return;
        };
        let pos = group.items.iter().position(|&i| i == item).unwrap_or(0);
        let shift_watch = |to: usize| (watches[to].day.clone(), watches[to].watch);
        match k.code {
            KeyCode::Up => self.select_item(group.items[pos.saturating_sub(1)]),
            KeyCode::Down => {
                self.select_item(group.items[(pos + 1).min(group.items.len() - 1)]);
            }
            KeyCode::End => {
                if let Some(&last) = group.items.last() {
                    self.select_item(last);
                }
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Enter => match item {
                Item::Entry(e) => self.entry_key(k, e),
                Item::Change(c) if k.code == KeyCode::Enter => {
                    let commit = self.git.changes[c].commit.clone();
                    self.log.entry = Some(LogKey::Change(commit.hash.clone()));
                    self.read_diff(commit, None);
                }
                Item::Change(_) => {}
            },
            KeyCode::Esc => {
                self.log.open = None;
                self.log.why.clear();
            }
            KeyCode::PageDown => {
                self.log.watch = Some(shift_watch((w + 1) % watches.len()));
                self.log.entry = None;
                self.log.scroll = 0;
            }
            KeyCode::PageUp => {
                self.log.watch = Some(shift_watch((w + watches.len() - 1) % watches.len()));
                self.log.entry = None;
                self.log.scroll = 0;
            }
            _ => {}
        }
    }

    /// A key for the logbook entry under the cursor: its citations, and why.
    fn entry_key(&mut self, k: KeyEvent, i: usize) {
        let entry = &self.snap.log[i];
        let last = entry.cites.len().saturating_sub(1);
        match k.code {
            KeyCode::Left => self.log.cite = self.log.cite.saturating_sub(1),
            KeyCode::Right => self.log.cite = (self.log.cite + 1).min(last),
            KeyCode::Enter => {
                let here = (entry.id, self.log.cite.min(last));
                if self.log.open == Some(here) {
                    self.log.open = None;
                    self.log.why.clear();
                } else {
                    self.log.entry = Some(LogKey::Entry(entry.id));
                    self.log.open = Some(here);
                    self.reopen_why();
                }
            }
            _ => {}
        }
    }

    fn select_item(&mut self, item: Item) {
        self.log.entry = Some(self.log_key_of(item));
        self.log.cite = 0;
    }

    /// Recomputes the open why chain against the current ledger and Canon.
    fn reopen_why(&mut self) {
        let Some((id, n)) = self.log.open else { return };
        let cite: Option<Cite> = self
            .snap
            .log
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.cites.get(n).cloned());
        self.log.why = match cite {
            Some(c) => why::chain(self.reader.conn(), &self.bundle, &c),
            None => Vec::new(),
        };
    }
}

/// The last logbook entry of a watch.
fn last_entry(g: &WatchGroup) -> Option<Item> {
    let entry = |i: &&Item| matches!(i, Item::Entry(_));
    g.items.iter().rev().find(entry).copied()
}

/// The byte where char `n` of `s` starts.
fn byte_at(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)
}

pub(crate) fn world_key(r: &WorldRow) -> WorldKey {
    match r {
        WorldRow::Group { ty, .. } => WorldKey::Group(ty.clone()),
        WorldRow::Concept { id } => WorldKey::Concept(id.clone()),
    }
}

/// Count, total size and newest mtime of the World's visible files: enough to notice an edit
/// without reading them.
/// The World at `root`; an empty one while nobody has written it.
fn load(root: &Path) -> io::Result<Bundle> {
    match Bundle::load(root) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Bundle::empty(root)),
        loaded => loaded,
    }
}

fn fingerprint(root: &Path) -> (usize, u64, Option<SystemTime>) {
    let mut acc = (0, 0, None);
    fn walk(dir: &Path, acc: &mut (usize, u64, Option<SystemTime>)) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                walk(&e.path(), acc);
            } else {
                acc.0 += 1;
                acc.1 += meta.len();
                acc.2 = acc.2.max(meta.modified().ok());
            }
        }
    }
    walk(root, &mut acc);
    acc
}
