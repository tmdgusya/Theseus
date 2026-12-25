//! The TUI's state and what each key does to it. Selections are kept by identity (a concept
//! path, a Task id, an entry id), so a ledger refresh never moves the cursor onto something else.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use theseus_canon::Bundle;
use theseus_ledger::{EntryId, ExecutionId, PetitionId, Ref, TaskId};

use crate::art::{ColorMode, Ink, Palette, Renderer};
use crate::connect::{Connect, Effect, Event, Step, Typed, Way};
use crate::model::{self, Node, WatchGroup, WorldRow};
use crate::reader::{Cite, Exec, Health, Reader, Signer, Snapshot, Watch};
use crate::roster::{Alias, Filter, Model, Provider, Roster};
use crate::why;
use crate::{Bridge, Reply, TuiOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    World,
    Thread,
    Deck,
    /// The Log (logbook) view.
    Log,
}

pub(crate) const VIEWS: [(View, &str); 4] = [
    (View::World, "World"),
    (View::Thread, "Thread"),
    (View::Deck, "Deck"),
    (View::Log, "Log"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Focus {
    View,
    Console,
}

/// What Enter in the Console sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Prompt {
    Say,
    Answer(PetitionId),
    Correct(EntryId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Speaker {
    You,
    Theseus,
    Refused,
}

pub(crate) struct Console {
    pub line: Typed,
    pub prompt: Prompt,
    pub transcript: Vec<(Speaker, String)>,
}

/// A row of the `/models` list on screen.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Choice<'a> {
    Alias(&'a Alias),
    Provider(&'a Provider),
    Way(Way),
    Model(&'a Model),
    /// An answer to a sign-in's question, and its label.
    Answer(&'a str, &'a str),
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

/// The header's sea: its clock runs only while the crew rows, and stops where it stands.
struct Sea {
    t: f64,
    since: Option<Instant>,
}

impl Sea {
    fn row(&mut self, on: bool) {
        match (on, self.since) {
            (true, None) => self.since = Some(Instant::now()),
            (false, Some(at)) => {
                self.t += at.elapsed().as_secs_f64();
                self.since = None;
            }
            _ => {}
        }
    }

    fn t(&self) -> f64 {
        1.2 + 0.83 * (self.t + self.since.map_or(0.0, |at| at.elapsed().as_secs_f64()))
    }
}

/// Unix seconds now.
pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[derive(Default)]
pub(crate) struct LogSel {
    /// `None`: the default watch (the last night watch, the morning report).
    pub watch: Option<(String, Watch)>,
    pub entry: Option<EntryId>,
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
    sea: Sea,
    /// A readable ledger has been seen: what changes after that is news.
    loaded: bool,
    pub(crate) fresh: BTreeMap<Fresh, Instant>,
    /// Marks drawn in the last frame.
    pub(crate) shown: RefCell<BTreeSet<Fresh>>,
    /// One line on the footer until the next key: why a key did nothing, or what it did.
    /// `true`: in the thread colour.
    pub(crate) notice: Option<(String, bool)>,
    /// `q` was pressed with voyages at sea; a second `q` quits.
    quitting: bool,

    world_root: PathBuf,
    world_print: (usize, u64, Option<SystemTime>),
    pub(crate) bundle: Bundle,
    pub(crate) world_error: Option<String>,
    pub(crate) reader: Reader,
    pub(crate) snap: Snapshot,

    pub(crate) splash: bool,
    pub(crate) view: View,
    pub(crate) focus: Focus,
    pub(crate) console: Console,
    pub(crate) world: WorldSel,
    pub(crate) thread: Option<Node>,
    pub(crate) deck: Option<DeckKey>,
    /// The petition whose why chain is unfolded on the Deck.
    pub(crate) deck_open: Option<PetitionId>,
    /// Petitions answered from this Deck: they stay as receipts until the Deck is left.
    pub(crate) answered: Vec<PetitionId>,
    /// What was typed for each prompt and set aside with Esc.
    pub(crate) drafts: BTreeMap<Prompt, String>,
    pub(crate) log: LogSel,
    /// The models as the engine last said they stand; `None`: it has not said yet.
    pub(crate) roster: Option<Arc<Roster>>,
    /// What a filter looks at in each of its models, made once: there are many.
    searched: Vec<String>,
    /// `/models`. While it is open it has the keys and the views' place.
    pub(crate) connect: Connect,
}

impl Tui {
    pub fn new(opts: TuiOptions) -> io::Result<Tui> {
        let bundle = Bundle::load(&opts.world).map_err(|e| {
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
            sea: Sea {
                t: 0.0,
                since: None,
            },
            loaded: false,
            fresh: BTreeMap::new(),
            shown: RefCell::default(),
            notice: None,
            quitting: false,
            world_print: fingerprint(&opts.world),
            world_root: opts.world,
            bundle,
            world_error: None,
            reader: Reader::new(&opts.ledger),
            snap: Snapshot::default(),
            splash: opts.splash,
            view: View::Log,
            focus: Focus::View,
            console: Console {
                line: Typed::default(),
                prompt: Prompt::Say,
                transcript: Vec::new(),
            },
            world: WorldSel::default(),
            thread: None,
            deck: None,
            deck_open: None,
            answered: Vec::new(),
            drafts: BTreeMap::new(),
            log: LogSel::default(),
            roster: None,
            searched: Vec::new(),
            connect: Connect::new(),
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

    /// Animation time for the splash. Still when motion is off.
    pub(crate) fn t(&self) -> f64 {
        if self.motion {
            self.started.elapsed().as_secs_f64() * 0.83
        } else {
            1.2
        }
    }

    /// The header's sea: it moves only while the crew rows, and stays where it stopped.
    pub(crate) fn sea_t(&mut self) -> f64 {
        let rowing = self.motion && self.rowing();
        self.sea.row(rowing);
        self.sea.t()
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

    /// Something moves on screen: the splash, the sea while the crew rows, an arrival settling
    /// (and the one frame after, which clears its last step).
    pub fn animating(&self) -> bool {
        self.motion
            && (self.splash
                || self.rowing()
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
        if self.animating() || self.connect.job().is_some() {
            next_poll.min(FRAME)
        } else {
            next_poll
        }
    }

    pub fn refresh_if_due(&mut self) {
        if self.last_poll.is_none_or(|at| at.elapsed() >= self.poll) {
            self.refresh();
        } else if self.connect.job().is_some() {
            self.listen();
        }
    }

    /// Hears how the models stand and what the background jobs of `/models` say.
    fn listen(&mut self) {
        if let Some(roster) = self.bridge.roster() {
            if self.roster.is_none()
                && let Some(why) = &roster.blocked
            {
                self.hear(Err(why.clone()));
            }
            self.searched = roster.models.iter().map(Model::searched).collect();
            self.roster = Some(roster);
            self.dirty = true;
        }
        for (job, heard) in self.bridge.heard() {
            self.drive(Event::Heard(job, heard));
            self.dirty = true;
        }
    }

    /// Looks at the ledger and the Canon now.
    pub fn refresh(&mut self) {
        self.last_poll = Some(Instant::now());
        let print = fingerprint(&self.world_root);
        if print != self.world_print {
            self.world_print = print;
            self.dirty = true;
            match Bundle::load(&self.world_root) {
                Ok(b) => {
                    self.bundle = b;
                    self.world_error = None;
                }
                Err(e) => self.world_error = Some(e.to_string()),
            }
        }
        let health = self.reader.health.clone();
        if let Some(snap) = self.reader.poll()
            && snap != self.snap
        {
            if self.loaded {
                self.arrivals(&snap);
            }
            let tail = self.log_tail();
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
        for news in self.bridge.news() {
            self.hear(news);
            self.dirty = true;
        }
        self.listen();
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
        (self.entry_index(g)? == *g.entries.last()?).then(|| (g.day.clone(), g.watch))
    }

    fn follow(&mut self, (day, watch): &(String, Watch)) {
        let last = self
            .watches()
            .into_iter()
            .find(|g| &g.day == day && g.watch == *watch)
            .and_then(|g| g.entries.last().copied());
        if let Some(i) = last {
            self.select_entry(i);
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
        if self.splash {
            self.splash = false;
            if matches!(k.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Char(' ')) {
                return true;
            }
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let q = !ctrl
            && k.code == KeyCode::Char('q')
            && self.focus == Focus::View
            && !self.connect.is_open();
        if q || (ctrl && k.code == KeyCode::Char('c')) {
            return self.quit(quitting);
        }
        if let KeyCode::F(n @ 1..=4) = k.code {
            self.drive(Event::Cancel);
            self.view = VIEWS[usize::from(n - 1)].0;
        } else if self.connect.is_open() {
            self.connect_key(k);
        } else {
            match self.focus {
                Focus::Console => self.console_key(k),
                Focus::View => self.view_key(k),
            }
        }
        if self.view != View::Deck {
            self.answered.clear();
        }
        true
    }

    /// `false` quits. With voyages at sea, the first press only says what quitting does.
    fn quit(&mut self, confirmed: bool) -> bool {
        let n = self.bridge.at_sea();
        if n == 0 || confirmed {
            return false;
        }
        let what = if n == 1 {
            "1 voyage at sea stops".to_owned()
        } else {
            format!("{n} voyages at sea stop")
        };
        self.notice = Some((
            format!("{what} where it stands if you quit · q again to quit"),
            true,
        ));
        self.quitting = true;
        true
    }

    fn view_key(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Char(c @ '1'..='4') => self.view = VIEWS[c as usize - '1' as usize].0,
            KeyCode::Char('p') => {
                self.palette = self.palette.next();
                self.notice = Some((
                    format!("theme {} · p for the next", self.palette.name),
                    false,
                ));
            }
            KeyCode::Char(':' | 'i') => self.ask(Prompt::Say, None),
            KeyCode::Char('/') => {
                self.ask(Prompt::Say, None);
                if self.console.line.text.is_empty() {
                    self.console.line.edit(KeyCode::Char('/'));
                }
            }
            _ => match self.view {
                View::World => self.world_key(k),
                View::Thread => self.thread_key(k),
                View::Deck => self.deck_key(k),
                View::Log => self.log_key(k),
            },
        }
    }

    /// Opens the Console on `prompt`: with `prefill`, else with what was set aside for it.
    fn ask(&mut self, prompt: Prompt, prefill: Option<&str>) {
        self.stash();
        self.console.prompt = prompt;
        self.console.line = Typed::new(match prefill {
            Some(p) => p.to_owned(),
            None => self.drafts.remove(&prompt).unwrap_or_default(),
        });
        self.focus = Focus::Console;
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

    /// Esc: the draft is set aside, not thrown away, and the Console goes back to talk.
    fn set_aside(&mut self) {
        self.stash();
        self.console.prompt = Prompt::Say;
        self.console.line = Typed::new(self.drafts.remove(&Prompt::Say).unwrap_or_default());
        self.focus = Focus::View;
    }

    fn console_key(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Esc => self.set_aside(),
            KeyCode::Enter => self.submit(),
            KeyCode::Char(_) if k.modifiers.contains(KeyModifiers::CONTROL) => {}
            code => {
                self.console.line.edit(code);
            }
        }
    }

    /// Sends the Console line. A refusal keeps the line and the prompt, to try again. An
    /// answer or a correction shows on the row it was about, not as an echo.
    fn submit(&mut self) {
        let text = self.console.line.text.trim().to_owned();
        if text.is_empty() {
            self.notice = Some(("nothing to send yet".into(), false));
            return;
        }
        let prompt = self.console.prompt;
        let reply = match prompt {
            Prompt::Say => {
                self.console.transcript.push((Speaker::You, text.clone()));
                self.say(&text)
            }
            Prompt::Answer(p) => self.bridge.answer_petition(p, &text),
            Prompt::Correct(e) => self.bridge.request_correction(e, &text),
        };
        let sent = reply.is_ok();
        self.hear(reply);
        if !sent {
            return;
        }
        self.drafts.remove(&prompt);
        self.console.prompt = Prompt::Say;
        self.console.line = Typed::new(self.drafts.remove(&Prompt::Say).unwrap_or_default());
        if prompt != Prompt::Say {
            self.focus = Focus::View;
        }
        // The engine may have written already; show it now rather than at the next poll.
        self.refresh();
        match prompt {
            Prompt::Answer(p) => {
                self.answered.push(p);
                self.deck_open = None;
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
                    self.log.entry = Some(fix.id);
                    self.log.cite = 0;
                }
            }
            Prompt::Say => {}
        }
    }

    fn hear(&mut self, reply: Reply) {
        let t = &mut self.console.transcript;
        match reply {
            Ok(r) if r.is_empty() => {}
            Ok(r) => t.push((Speaker::Theseus, r)),
            Err(e) => t.push((Speaker::Refused, e)),
        }
    }

    /// `/why` the TUI answers itself, by going to the record, and `/models` it walks itself; every
    /// other line goes to the bridge.
    fn say(&mut self, line: &str) -> Reply {
        if line == "/models" {
            self.drive(Event::Open);
            return Ok(String::new());
        }
        match line.strip_prefix("/why") {
            Some(rest) if rest.is_empty() || rest.starts_with(' ') => self.why(rest.trim()),
            _ => self.bridge.submit(line),
        }
    }

    /// Shows where `target` came from: an execution or an open petition on the Deck with its why
    /// chain, a logbook entry (or the Captain's decision on an answered petition) in the Log with
    /// its first citation unfolded, a Task on the Thread, a concept in the World.
    fn why(&mut self, target: &str) -> Reply {
        let usage = "/why <exec/N | petition/N | log/N | task/N | concept>";
        if target.is_empty() {
            return Err(usage.into());
        }
        self.refresh();
        match Cite::parse(target) {
            Cite::Ref(Ref::Exec(id) | Ref::Call(id, _)) => {
                if !self.snap.execs.iter().any(|e| e.id == id) {
                    return Err(format!("{id} is not on the Deck"));
                }
                self.view = View::Deck;
                self.deck = Some(DeckKey::Exec(id));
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
            Cite::Task(id) => self.show_task(id)?,
            Cite::Other(id) => {
                if self.bundle.read(&id).is_none() {
                    return Err(format!("{id}: no such record or concept; {usage}"));
                }
                self.view = View::World;
                self.go_to_concept(&id);
            }
        }
        self.focus = Focus::View;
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
        self.log.entry = Some(id);
        self.log.cite = cite;
        self.log.open = Some((id, cite));
        self.log.scroll = 0;
        self.reopen_why();
    }

    // ── Models ──────────────────────────────────────────────────────────────────

    /// Feeds `/models` one event and has the bridge do what it asks for.
    fn drive(&mut self, event: Event) {
        let mut next = Some(event);
        while let Some(event) = next.take() {
            match self.connect.on(event) {
                None => {}
                Some(Effect::SignIn { job, provider }) => self.bridge.sign_in(job, &provider),
                Some(Effect::StoreKey {
                    job,
                    provider,
                    key,
                    settings,
                }) => self.bridge.store_key(job, &provider, key, settings),
                Some(Effect::Answer { job, text }) => self.bridge.answer(job, text),
                Some(Effect::Cancel(job)) => self.bridge.cancel(job),
                Some(Effect::SetAlias { alias, model }) => {
                    next = Some(match self.bridge.set_alias(&alias, &model) {
                        Ok(said) => {
                            self.hear(Ok(said));
                            // What comes next is a goal.
                            self.focus = Focus::Console;
                            Event::AliasSet
                        }
                        Err(why) => Event::AliasRefused(why),
                    });
                }
            }
        }
    }

    /// The rows of the list on screen, those the typed filter leaves.
    pub(crate) fn choices(&self) -> Vec<Choice<'_>> {
        let filter = Filter::new(&self.connect.typed.text);
        let roster = self.roster.as_deref();
        match &self.connect.step {
            Step::Aliases => {
                let all = roster.iter().flat_map(|r| &r.aliases);
                all.map(Choice::Alias).collect()
            }
            Step::Providers { .. } => {
                let all = roster.iter().flat_map(|r| &r.providers);
                all.filter(|p| filter.keeps(&p.searched()))
                    .map(Choice::Provider)
                    .collect()
            }
            Step::Ways(_) => vec![Choice::Way(Way::SignIn), Choice::Way(Way::Key)],
            Step::Models(who) => {
                let all = roster.iter().flat_map(|r| &r.models).zip(&self.searched);
                let (exact, scattered): (Vec<_>, Vec<_>) = all
                    .filter(|(m, text)| m.provider == who.provider.id && filter.keeps(text))
                    .partition(|(_, text)| filter.exact(text));
                let rows = exact.into_iter().chain(scattered);
                rows.map(|(m, _)| Choice::Model(m)).collect()
            }
            Step::SigningIn { shown, .. } => {
                let options = shown.question.iter().flat_map(|q| &q.options);
                options
                    .map(|(answer, label)| Choice::Answer(answer, label))
                    .collect()
            }
            Step::Closed | Step::Settings { .. } | Step::Key { .. } | Step::Storing { .. } => {
                Vec::new()
            }
        }
    }

    fn connect_key(&mut self, k: KeyEvent) {
        let choices = self.choices();
        let last = choices.len().saturating_sub(1);
        let at = self.connect.pick.min(last);
        let event = match k.code {
            KeyCode::Esc => Event::Back,
            KeyCode::Up => Event::Moved(at.saturating_sub(1)),
            KeyCode::Down => Event::Moved((at + 1).min(last)),
            KeyCode::PageUp => Event::Moved(at.saturating_sub(10)),
            KeyCode::PageDown => Event::Moved((at + 10).min(last)),
            KeyCode::Enter | KeyCode::Tab => {
                let again = k.code == KeyCode::Tab;
                match (choices.get(at), &self.connect.step) {
                    (Some(Choice::Provider(p)), _) => Event::ProviderChosen {
                        provider: (*p).clone(),
                        again,
                    },
                    _ if again => return,
                    (Some(Choice::Alias(a)), _) => Event::AliasChosen(a.name.clone()),
                    (Some(Choice::Way(way)), _) => Event::WayChosen(*way),
                    (Some(Choice::Model(m)), _) => {
                        Event::ModelChosen(format!("{}/{}", m.provider, m.id))
                    }
                    (Some(Choice::Answer(answer, _)), _) => {
                        Event::Answered(Some((*answer).to_owned()))
                    }
                    (None, Step::Settings { .. }) => Event::SettingGiven,
                    (None, Step::Key { .. }) => Event::KeyGiven,
                    (None, Step::SigningIn { .. }) => Event::Answered(None),
                    (None, _) => return,
                }
            }
            KeyCode::Char(_) if k.modifiers.contains(KeyModifiers::CONTROL) => return,
            code => Event::Typed(code),
        };
        self.drive(event);
        // What the engine did at once shows now rather than at the next poll.
        self.listen();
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
        if let Some(r) = self.world.rel {
            let rels = self
                .selected_concept()
                .map(|id| self.relations(&id))
                .unwrap_or_default();
            match k.code {
                KeyCode::Up | KeyCode::Char('k') => self.world.rel = Some(r.saturating_sub(1)),
                KeyCode::Down | KeyCode::Char('j') => {
                    self.world.rel = Some((r + 1).min(rels.len().saturating_sub(1)));
                }
                KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => self.world.rel = None,
                KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => match rels.get(r) {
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
                KeyCode::Backspace | KeyCode::Char('b') => self.world_back(),
                _ => {}
            }
            return;
        }
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.world.at = Some(world_key(&rows[i.saturating_sub(1)]))
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.world.at = Some(world_key(&rows[(i + 1).min(rows.len() - 1)]))
            }
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l' | ' ') => match &rows[i] {
                WorldRow::Group { ty, .. } => {
                    if !self.world.closed.remove(ty) {
                        self.world.closed.insert(ty.clone());
                    }
                }
                WorldRow::Concept { id } => {
                    if self.relations(id).is_empty() {
                        let title = self.bundle.read(id).map_or(id.as_str(), why::title);
                        self.notice = Some((format!("{title} has no relations to follow"), false));
                    } else {
                        self.world.rel = Some(0);
                    }
                }
            },
            KeyCode::Backspace | KeyCode::Char('b') => self.world_back(),
            _ => {}
        }
    }

    fn world_back(&mut self) {
        match self.world.back.pop() {
            Some(id) => self.go_to_concept(&id),
            None => self.notice = Some(("nothing to go back to".into(), false)),
        }
    }

    fn go_to_concept(&mut self, id: &str) {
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
        let rows = model::thread_rows(&self.bundle, &self.snap);
        if rows.is_empty() {
            return;
        }
        let i = rows
            .iter()
            .position(|r| Some(&r.node) == self.thread.as_ref())
            .unwrap_or(0);
        let j = match k.code {
            KeyCode::Up | KeyCode::Char('k') => i.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => (i + 1).min(rows.len() - 1),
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
        let rows = self.deck_rows();
        if rows.is_empty() {
            return;
        }
        let i = rows.iter().position(|r| Some(*r) == self.deck).unwrap_or(0);
        match (k.code, rows[i]) {
            (KeyCode::Up | KeyCode::Char('k'), _) => self.deck = Some(rows[i.saturating_sub(1)]),
            (KeyCode::Down | KeyCode::Char('j'), _) => {
                self.deck = Some(rows[(i + 1).min(rows.len() - 1)])
            }
            (KeyCode::Char(c @ ('y' | 'n' | 'e' | 'd')), DeckKey::Petition(p)) => {
                // a key starts an answer; an answer set aside comes back instead, whole
                let kept = self.drafts.contains_key(&Prompt::Answer(p));
                let prefill = match c {
                    _ if kept => None,
                    'y' => Some("approve"),
                    'n' => Some("reject"),
                    'e' => Some("amend: "),
                    _ => Some("discuss: "),
                };
                self.deck = Some(rows[i]);
                self.ask(Prompt::Answer(p), prefill);
            }
            (KeyCode::Char('y' | 'n' | 'e' | 'd'), DeckKey::Exec(e)) => {
                self.notice = Some((
                    format!("{e} is an execution: y n e d answer a ⚑ petition"),
                    false,
                ));
            }
            (KeyCode::Enter, DeckKey::Petition(p)) => {
                self.deck = Some(rows[i]);
                self.deck_open = (self.deck_open != Some(p)).then_some(p);
            }
            _ => {}
        }
    }

    // ── Log ─────────────────────────────────────────────────────────────────────

    pub(crate) fn watches(&self) -> Vec<WatchGroup> {
        model::watches(&self.snap.log)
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

    /// Index into the snapshot log of the selected entry within `group`.
    pub(crate) fn entry_index(&self, group: &WatchGroup) -> Option<usize> {
        let chosen = self.log.entry.and_then(|id| {
            group
                .entries
                .iter()
                .copied()
                .find(|&i| self.snap.log[i].id == id)
        });
        chosen.or_else(|| group.entries.first().copied())
    }

    fn log_key(&mut self, k: KeyEvent) {
        let watches = self.watches();
        let Some(w) = self.watch_index(&watches) else {
            return;
        };
        let group = &watches[w];
        let Some(e) = self.entry_index(group) else {
            return;
        };
        let pos = group.entries.iter().position(|&i| i == e).unwrap_or(0);
        let entry = &self.snap.log[e];
        let shift_watch = |to: usize| (watches[to].day.clone(), watches[to].watch);
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.select_entry(group.entries[pos.saturating_sub(1)])
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.select_entry(group.entries[(pos + 1).min(group.entries.len() - 1)]);
            }
            KeyCode::End | KeyCode::Char('G') => {
                if let Some(&last) = group.entries.last() {
                    self.select_entry(last);
                }
            }
            KeyCode::Left | KeyCode::Char('h') => self.log.cite = self.log.cite.saturating_sub(1),
            KeyCode::Right | KeyCode::Char('l') => {
                self.log.cite = (self.log.cite + 1).min(entry.cites.len().saturating_sub(1));
            }
            KeyCode::Enter => {
                let here = (
                    entry.id,
                    self.log.cite.min(entry.cites.len().saturating_sub(1)),
                );
                if self.log.open == Some(here) {
                    self.log.open = None;
                    self.log.why.clear();
                } else {
                    self.log.entry = Some(entry.id);
                    self.log.open = Some(here);
                    self.reopen_why();
                }
            }
            KeyCode::Esc => {
                self.log.open = None;
                self.log.why.clear();
            }
            KeyCode::Char('c') => {
                let id = entry.id;
                self.ask(Prompt::Correct(id), None);
            }
            KeyCode::Tab | KeyCode::Char(']') => {
                self.log.watch = Some(shift_watch((w + 1) % watches.len()));
                self.log.entry = None;
                self.log.scroll = 0;
            }
            KeyCode::BackTab | KeyCode::Char('[') => {
                self.log.watch = Some(shift_watch((w + watches.len() - 1) % watches.len()));
                self.log.entry = None;
                self.log.scroll = 0;
            }
            _ => {}
        }
    }

    fn select_entry(&mut self, i: usize) {
        self.log.entry = Some(self.snap.log[i].id);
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

pub(crate) fn world_key(r: &WorldRow) -> WorldKey {
    match r {
        WorldRow::Group { ty, .. } => WorldKey::Group(ty.clone()),
        WorldRow::Concept { id } => WorldKey::Concept(id.clone()),
    }
}

/// Count, total size and newest mtime of the World's visible files: enough to notice an edit
/// without reading them.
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
