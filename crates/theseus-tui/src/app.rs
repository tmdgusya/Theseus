//! The TUI's state and what each key does to it. Selections are kept by identity (a concept
//! path, a Task id, an entry id), so a ledger refresh never moves the cursor onto something else.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use theseus_canon::Bundle;
use theseus_ledger::{EntryId, ExecutionId, PetitionId, Ref, TaskId};

use crate::art::{ColorMode, Ink, Palette, Renderer};
use crate::model::{self, Node, WatchGroup, WorldRow};
use crate::reader::{Cite, Reader, Signer, Snapshot, Watch};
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    pub input: String,
    /// Cursor position in chars.
    pub cursor: usize,
    pub prompt: Prompt,
    pub transcript: Vec<(Speaker, String)>,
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
}

/// The TUI without a terminal: feed it keys, let it render into any ratatui frame. [`crate::run`]
/// drives one with crossterm; tests drive one with `TestBackend`.
pub struct Tui {
    pub(crate) bridge: Box<dyn Bridge>,
    pub(crate) palette: Palette,
    pub(crate) mode: ColorMode,
    pub(crate) renderer: Renderer,
    motion: bool,
    poll: Duration,
    started: Instant,
    last_poll: Option<Instant>,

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
    pub(crate) log: LogSel,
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
                input: String::new(),
                cursor: 0,
                prompt: Prompt::Say,
                transcript: Vec::new(),
            },
            world: WorldSel::default(),
            thread: None,
            deck: None,
            log: LogSel::default(),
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

    /// Animation time. Still when motion is off.
    pub(crate) fn t(&self) -> f64 {
        if self.motion {
            self.started.elapsed().as_secs_f64() * 0.83
        } else {
            1.2
        }
    }

    /// How long the event loop may sleep: one frame (≤10 fps) while something moves, else until
    /// the next poll.
    pub fn wait(&self) -> Duration {
        let next_poll = self
            .last_poll
            .map_or(Duration::ZERO, |at| self.poll.saturating_sub(at.elapsed()));
        if self.motion {
            next_poll.min(Duration::from_millis(100))
        } else {
            next_poll
        }
    }

    pub fn refresh_if_due(&mut self) {
        if self.last_poll.is_none_or(|at| at.elapsed() >= self.poll) {
            self.refresh();
        }
    }

    /// Looks at the ledger and the Canon now.
    pub fn refresh(&mut self) {
        self.last_poll = Some(Instant::now());
        let print = fingerprint(&self.world_root);
        if print != self.world_print {
            self.world_print = print;
            match Bundle::load(&self.world_root) {
                Ok(b) => {
                    self.bundle = b;
                    self.world_error = None;
                }
                Err(e) => self.world_error = Some(e.to_string()),
            }
        }
        if let Some(snap) = self.reader.poll() {
            self.snap = snap;
            self.reopen_why();
        }
        for news in self.bridge.news() {
            self.hear(news);
        }
    }

    // ── keys ────────────────────────────────────────────────────────────────────

    /// Handles one key. `false`: the operator quit.
    pub fn key(&mut self, k: KeyEvent) -> bool {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && k.code == KeyCode::Char('c') {
            return false;
        }
        if self.splash {
            self.splash = false;
            return true;
        }
        if let KeyCode::F(n @ 1..=4) = k.code {
            self.view = VIEWS[usize::from(n - 1)].0;
            return true;
        }
        match self.focus {
            Focus::Console => self.console_key(k),
            Focus::View => return self.view_key(k),
        }
        true
    }

    fn view_key(&mut self, k: KeyEvent) -> bool {
        match k.code {
            KeyCode::Char('q') => return false,
            KeyCode::Char(c @ '1'..='4') => self.view = VIEWS[c as usize - '1' as usize].0,
            KeyCode::Char('p') => self.palette = self.palette.next(),
            KeyCode::Char(':' | 'i') => self.ask(Prompt::Say, ""),
            KeyCode::Char('/') => self.ask(Prompt::Say, "/"),
            _ => match self.view {
                View::World => self.world_key(k),
                View::Thread => self.thread_key(k),
                View::Deck => self.deck_key(k),
                View::Log => self.log_key(k),
            },
        }
        true
    }

    fn ask(&mut self, prompt: Prompt, prefill: &str) {
        self.focus = Focus::Console;
        self.console.prompt = prompt;
        self.console.input = prefill.to_owned();
        self.console.cursor = prefill.chars().count();
    }

    fn console_key(&mut self, k: KeyEvent) {
        let c = &mut self.console;
        let at = |s: &String, n: usize| s.char_indices().nth(n).map_or(s.len(), |(i, _)| i);
        match k.code {
            KeyCode::Esc => {
                self.focus = Focus::View;
                if c.prompt != Prompt::Say {
                    c.input.clear();
                    c.cursor = 0;
                }
                c.prompt = Prompt::Say;
            }
            KeyCode::Enter => self.submit(),
            KeyCode::Backspace if c.cursor > 0 => {
                c.cursor -= 1;
                let i = at(&c.input, c.cursor);
                c.input.remove(i);
            }
            KeyCode::Delete if c.cursor < c.input.chars().count() => {
                let i = at(&c.input, c.cursor);
                c.input.remove(i);
            }
            KeyCode::Left => c.cursor = c.cursor.saturating_sub(1),
            KeyCode::Right => c.cursor = (c.cursor + 1).min(c.input.chars().count()),
            KeyCode::Home => c.cursor = 0,
            KeyCode::End => c.cursor = c.input.chars().count(),
            KeyCode::Char(ch) if !k.modifiers.contains(KeyModifiers::CONTROL) => {
                let i = at(&c.input, c.cursor);
                c.input.insert(i, ch);
                c.cursor += 1;
            }
            _ => {}
        }
    }

    fn submit(&mut self) {
        let text = self.console.input.trim().to_owned();
        if text.is_empty() {
            return;
        }
        let prompt = self.console.prompt;
        let (said, reply) = match prompt {
            Prompt::Say => (text.clone(), self.say(&text)),
            Prompt::Answer(p) => (
                format!("{p} answer: {text}"),
                self.bridge.answer_petition(p, &text),
            ),
            Prompt::Correct(e) => (
                format!("{e} correction request: {text}"),
                self.bridge.request_correction(e, &text),
            ),
        };
        self.console.transcript.push((Speaker::You, said));
        self.hear(reply);
        let c = &mut self.console;
        c.input.clear();
        c.cursor = 0;
        c.prompt = Prompt::Say;
        if prompt != Prompt::Say {
            self.focus = Focus::View;
        }
        // The engine may have written already; show it now rather than at the next poll.
        self.refresh();
    }

    fn hear(&mut self, reply: Reply) {
        let t = &mut self.console.transcript;
        match reply {
            Ok(r) if r.is_empty() => {}
            Ok(r) => t.push((Speaker::Theseus, r)),
            Err(e) => t.push((Speaker::Refused, e)),
        }
    }

    /// `/why` the TUI answers itself, by going to the record; every other line goes to the
    /// bridge.
    fn say(&mut self, line: &str) -> Reply {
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
                KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                    if let Some((_, to, _)) = rels
                        .get(r)
                        .filter(|(_, to, _)| self.bundle.read(to).is_some())
                    {
                        let to = to.clone();
                        if let Some(from) = self.selected_concept() {
                            self.world.back.push(from);
                        }
                        self.go_to_concept(&to);
                    }
                }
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
                    if !self.relations(id).is_empty() {
                        self.world.rel = Some(0);
                    }
                }
            },
            KeyCode::Backspace | KeyCode::Char('b') => self.world_back(),
            _ => {}
        }
    }

    fn world_back(&mut self) {
        if let Some(id) = self.world.back.pop() {
            self.go_to_concept(&id);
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
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => self.deck = Some(rows[i.saturating_sub(1)]),
            KeyCode::Down | KeyCode::Char('j') => {
                self.deck = Some(rows[(i + 1).min(rows.len() - 1)])
            }
            KeyCode::Enter | KeyCode::Char('a') => {
                if let DeckKey::Petition(p) = rows[i] {
                    self.ask(Prompt::Answer(p), "");
                }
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
                self.ask(Prompt::Correct(id), "");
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
