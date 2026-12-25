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
use theseus_ledger::{EntryId, ExecutionId, PetitionId, Ref, TaskId};

use crate::art::{ColorMode, Ink, Palette, Renderer};
use crate::genesis::FirstGoal;
use crate::git::Git;
use crate::model::{self, Item, Node, WatchGroup, WorldRow};
use crate::questions::Held;
use crate::reader::{Cite, Exec, Health, Reader, Signer, Snapshot, Watch, short};
use crate::sheet::{self, Sheets};
use crate::why;
use crate::{Bridge, Reply, Speaking, TuiOptions};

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
    "Read this project and tell me what needs work",
    "Explain what this project is for, in plain words",
    "/help",
];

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
    /// One of a question's own options.
    Reply(PetitionId, usize),
    /// An answer in one's own words.
    Other(PetitionId),
    Discuss(PetitionId),
    /// Why it was asked; on the Deck.
    Why(PetitionId),
    /// The words that came back are the answer, need changing, or were talk.
    Send,
    Reword,
    JustTalk,
}

/// Offers with a choice in the conversation: the newest. `/start` takes any.
const OFFERS: usize = 3;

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

/// How long the thread takes to run from the ship to the box when the TUI opens.
pub(crate) const OPENING: Duration = Duration::from_millis(1400);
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
    /// Ctrl+C was pressed with voyages at sea; a second one quits.
    quitting: bool,

    world_root: PathBuf,
    world_print: (usize, u64, Option<SystemTime>),
    pub(crate) bundle: Bundle,
    pub(crate) world_error: Option<String>,
    pub(crate) reader: Reader,
    pub(crate) snap: Snapshot,
    /// The World's history.
    pub(crate) git: Git,
    /// The pages open over a view.
    pub(crate) sheets: Sheets,

    /// When the thread began to run from the ship to the box. `None`: it is there.
    pub(crate) opening: Option<Instant>,
    /// When the first message sent the ship off.
    pub(crate) cast_off: Option<Instant>,
    pub(crate) view: View,
    pub(crate) console: Console,
    /// The example under the cursor on the opening screen.
    pub(crate) example: Option<usize>,
    /// The command under the cursor in the list `/` opens.
    pub(crate) command: usize,
    pub(crate) chat: ChatScroll,
    /// The answer being given, as last heard.
    pub(crate) speaking: Option<Speaking>,
    /// The engine said something while another view was open.
    pub(crate) unread: bool,
    pub(crate) world: WorldSel,
    pub(crate) thread: Option<Node>,
    pub(crate) deck: Option<DeckKey>,
    /// Which of the question's choices is under the cursor on the Deck.
    pub(crate) answer: usize,
    /// Petitions answered from this Deck: they stay as receipts until the Deck is left.
    pub(crate) answered: Vec<PetitionId>,
    /// Petitions answered from this screen: the conversation shows how already.
    pub(crate) given: BTreeSet<PetitionId>,
    /// Words that may be an answer, waiting for the sovereign to say so.
    pub(crate) held: Option<Held>,
    /// Questions that words other than their options are not asked about any more.
    pub(crate) talked: BTreeSet<PetitionId>,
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
            reader: Reader::new(&opts.ledger),
            snap: Snapshot::default(),
            opening: (opts.splash && opts.motion).then(Instant::now),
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
            chat: ChatScroll::default(),
            speaking: None,
            unread: false,
            world: WorldSel::default(),
            thread: None,
            deck: None,
            answer: 0,
            answered: Vec::new(),
            given: BTreeSet::new(),
            held: None,
            talked: BTreeSet::new(),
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

    /// The opening screen: nothing has been said yet, and nothing waits for an answer.
    pub(crate) fn at_home(&self) -> bool {
        self.view == View::Chat
            && self.console.asides.is_empty()
            && self.snap.talk.lines.is_empty()
            && self.first_goal.is_none()
            && self.snap.open_petitions().next().is_none()
    }

    /// The box has the keys: something is typed, or it holds an answer or a correction. When
    /// not, letters still go to it, and the other keys move the view.
    pub(crate) fn typing(&self) -> bool {
        !self.console.input.is_empty() || self.console.prompt != Prompt::Say
    }

    /// The commands that match what is typed, while a command is being typed.
    pub(crate) fn commands(&self) -> Vec<(&'static str, &'static str)> {
        let c = &self.console;
        if c.prompt != Prompt::Say || !c.input.starts_with('/') {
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
        }
        let health = self.reader.health.clone();
        if let Some(snap) = self.reader.poll()
            && snap != self.snap
        {
            if self.loaded {
                self.arrivals(&snap);
            }
            let tail = self.log_tail();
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
        }
        self.loaded |= self.reader.health == Health::Ok;
        if self.reader.health != health {
            self.dirty = true;
        }
        self.watch_first_goal();
        self.return_held();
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
                KeyCode::Char('u') => self.clear_box(),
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

    /// Text pasted into the terminal goes into the box as one piece: a line break in it is a
    /// space, never an Enter.
    pub fn paste(&mut self, text: &str) {
        self.dirty = true;
        self.opening = None;
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        self.insert(&line);
    }

    fn insert(&mut self, text: &str) {
        let c = &mut self.console;
        let i = byte_at(&c.input, c.cursor);
        c.input.insert_str(i, text);
        c.cursor += text.chars().count();
        self.command = 0;
        self.example = None;
    }

    /// Opens `view`. An answer or a correction belongs to the row it is about, so leaving that
    /// row sets it aside.
    pub(crate) fn go(&mut self, view: View) {
        if view != self.view && self.console.prompt != Prompt::Say {
            self.set_aside();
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
        }
    }

    /// `false` quits. The first press only says what quitting does, when it stops or loses
    /// something.
    fn quit(&mut self, confirmed: bool) -> bool {
        let Some(what) = self.lost_by_quitting().filter(|_| !confirmed) else {
            return false;
        };
        self.notice = Some((format!("{what} · Ctrl+C again to quit"), true));
        self.quitting = true;
        true
    }

    fn lost_by_quitting(&self) -> Option<String> {
        if let Some(h) = &self.held {
            return Some(format!("“{}” is not sent yet", short(&h.words, 24)));
        }
        if !self.console.input.trim().is_empty() {
            return Some("What you typed is not sent yet".into());
        }
        let answering = usize::from(self.speaking.is_some());
        let crews = match self.bridge.at_sea() {
            0 => return None,
            n => n.saturating_sub(answering),
        };
        let mut works: Vec<&str> = self
            .snap
            .execs
            .iter()
            .filter(|e| self.live(e))
            .filter_map(|e| self.snap.exec_task.get(&e.id))
            .filter(|t| self.snap.talk.id != Some(**t))
            .filter_map(|t| self.snap.task(*t))
            .map(|t| t.title.as_str())
            .collect();
        works.dedup();
        Some(match (crews, works.as_slice()) {
            (0, _) => "If you quit, I stop answering".to_owned(),
            (1, [title]) => format!("If you quit, “{}” stops where it is", short(title, 30)),
            (1, _) => "If you quit, the work under way stops where it is".to_owned(),
            (n, _) => format!("If you quit, {n} pieces of work stop where they are"),
        })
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
                let to = match (at, k.code) {
                    (None, _) => crate::questions::nearest(&choices),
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
                let how = if choices.is_empty() {
                    "type a message first"
                } else {
                    "pick with ← → first, or type a message"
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

    /// What the conversation lets the sovereign choose now: the offers not started, then the
    /// questions that wait, then the words that came back: nearest the box last.
    pub(crate) fn choices(&self) -> Vec<Choice> {
        let mut offers: Vec<_> = self.snap.talk.open_offers().take(OFFERS).collect();
        offers.reverse();
        let mut out = Vec::new();
        for o in offers {
            out.push(Choice::Start(o.task));
            if !o.put_off {
                out.push(Choice::Later(o.task));
            }
        }
        for p in self.snap.open_petitions() {
            out.extend(self.question_choices(p.id).into_iter().map(|(c, _)| c));
        }
        out.extend(self.held_choices().into_iter().map(|(c, _)| c));
        out
    }

    fn choose(&mut self, choice: Choice) {
        self.chat.pick = None;
        self.chat.top = None;
        let (task, start) = match choice {
            Choice::Start(t) => (t, true),
            Choice::Later(t) => (t, false),
            _ => return self.choose_answer(choice),
        };
        let reply = self.bridge.decide(task, start);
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

    pub(crate) fn talk_again(&mut self) {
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
            KeyCode::Up if listed > 0 => self.command = self.command.saturating_sub(1),
            KeyCode::Down if listed > 0 => self.command = (self.command + 1).min(listed - 1),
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
        // a command chosen from the list; one that wants more is only filled in
        if let Some((name, _)) = self.commands().get(self.command)
            && *name != self.console.input
        {
            self.complete();
            if name.ends_with(' ') {
                return;
            }
        }
        let text = self.console.input.trim().to_owned();
        if text.is_empty() {
            self.notice = Some(("nothing to send yet".into(), false));
            return;
        }
        let prompt = self.console.prompt;
        if prompt == Prompt::Say && !text.starts_with('/') && self.first_goal_said(&text) {
            return;
        }
        let words = prompt == Prompt::Say && !text.starts_with('/');
        if words && self.hold(&text) {
            return;
        }
        let reply = match prompt {
            Prompt::Say => {
                let home = self.at_home();
                let from = self.view;
                self.chat.top = None;
                self.go(View::Chat);
                let reply = self.converse(&text, from);
                let went = home && !(text.starts_with('/') && reply == Ok(String::new()));
                self.cast_off = (went && self.motion).then(Instant::now);
                reply
            }
            Prompt::Discuss(p) => self.bridge.discuss(p, &text),
            // an answer is final: it is read once more on its card before it is sent
            Prompt::Answer(p) => return self.put_on_card(p, &text, true),
            Prompt::Correct(e) => self.bridge.request_correction(e, &text),
            Prompt::Change(line) => self.bridge.first_goal(Event::Edited {
                line,
                text: text.clone(),
            }),
        };
        let sent = reply.is_ok();
        let talk = matches!(prompt, Prompt::Say | Prompt::Discuss(_));
        if !talk {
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
        if prompt == Prompt::Say {
            self.console.input.clear();
        }
        self.talk_again();
        // The engine may have written already; show it now rather than at the next poll.
        self.refresh();
        match prompt {
            Prompt::Correct(e) => {
                let fix = self.snap.log.iter().rev().find(|x| x.corrects == Some(e));
                if let Some(fix) = fix {
                    self.log.watch = Some((fix.day().to_owned(), fix.watch));
                    self.log.entry = Some(LogKey::Entry(fix.id));
                    self.log.cite = 0;
                }
            }
            Prompt::Change(_) => self.card_changed(),
            Prompt::Discuss(_) => {
                self.chat.top = None;
                self.go(View::Chat);
            }
            Prompt::Say if words => self.still_waits(),
            Prompt::Say | Prompt::Answer(_) => {}
        }
    }

    /// Sends a line as talk, or runs it as a command. What the engine took without a word shows
    /// through the ledger; the rest is kept on this screen.
    pub(crate) fn converse(&mut self, line: &str, from: View) -> Reply {
        let reply = self.say(line, from);
        if reply.as_ref().map_or(true, |said| !said.is_empty()) {
            self.aside(Speaker::You, line.to_owned());
        }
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

    /// `/why` the TUI answers itself, by going to the record, and `/read`, `/history` and `/help`
    /// too; every other line goes to the bridge. `from` is the view it was typed on.
    fn say(&mut self, line: &str, from: View) -> Reply {
        if line == "/help" {
            return Ok(self.help());
        }
        if let Some(reply) = self.page_command(line, from) {
            return reply;
        }
        match line.strip_prefix("/why") {
            Some(rest) if rest.is_empty() || rest.starts_with(' ') => self.why(rest.trim()),
            _ => self.bridge.submit(line),
        }
    }

    fn help(&self) -> String {
        let mut out = String::from(
            "Type and press Enter: ask something, or say what you want done. Theseus answers here. \
             When it sees work to do it offers a task, and nothing starts until you choose Start it \
             with ← → and Enter. How the work ended comes back here.\n\nCommands\n",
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
             Ctrl+T changes the theme. Ctrl+C quits.",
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
        let choices = match rows[i] {
            DeckKey::Petition(p) => self.deck_choices(p),
            DeckKey::Exec(_) => Vec::new(),
        };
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
                self.answer = (self.answer + 1).min(choices.len() - 1);
            }
            (KeyCode::Enter, DeckKey::Petition(_)) => {
                if let Some((choice, _)) = choices.get(self.answer) {
                    self.choose_answer(*choice);
                }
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
