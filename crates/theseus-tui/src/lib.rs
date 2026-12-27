//! The bridge the owner talks from: a conversation with Theseus, and behind it the Canon and the
//! Ledger. It opens on the black sail across the moon, with a thread that runs from the ship to
//! the box the owner types in.
//!
//! The TUI only reads. It opens the ledger file read-only and polls it, reloads the Canon when its
//! files change, and shares no state with the engine. Everything the operator asks for (a goal or
//! a command from the box, an answer to a petition, a logbook correction) goes out through a
//! [`Bridge`]; its effect comes back through the ledger the TUI polls, and what the engine has to
//! say about it later through [`Bridge::news`]. `/why`, `/open`, `/read`, `/history` and `/help`
//! stay in the TUI: they only read. The World's history comes from git, read on threads of its
//! own. `/models` is a flow of its own (`spec/Connect.tla`): the TUI walks it over the
//! [`Roster`] the bridge hands it, and the bridge signs in, stores keys and names models.
//!
//! ```no_run
//! # use theseus_tui::{Bridge, Reply, TuiOptions};
//! # use theseus_ledger::{EntryId, PetitionId};
//! struct Engine;
//! impl Bridge for Engine {
//!     fn submit(&mut self, line: &str) -> Reply { Ok(format!("heard: {line}").into()) }
//!     fn answer_petition(&mut self, _: PetitionId, _: &str) -> Reply { Ok("".into()) }
//!     fn request_correction(&mut self, _: EntryId, _: &str) -> Reply { Ok("".into()) }
//! }
//! theseus_tui::run(TuiOptions::new(".theseus/ledger.db", "world", Box::new(Engine)))?;
//! # Ok::<(), std::io::Error>(())
//! ```

mod acts;
mod aim;
mod app;
pub mod art;
mod ask;
mod attach;
mod before_yolo;
mod behind;
mod changed;
mod connect;
mod engine;
mod entry;
mod film;
mod fonts;
mod genesis;
mod git;
mod globe;
mod ground;
mod header;
mod keys;
mod light;
mod look;
mod meter;
mod mode;
mod model;
mod opener;
mod pages;
mod parts;
mod pictures;
mod proposals;
mod questions;
mod reader;
mod record;
mod roster;
mod rules;
mod screen;
mod sea;
mod session;
mod sheet;
mod signals;
mod speech;
mod stage;
mod started;
mod steps;
mod story;
mod svg;
mod table;
mod talk;
mod ui;
mod underway;
mod voice;
mod waits;
#[cfg(any(test, feature = "walk"))]
pub mod walk;
pub mod when;
mod why;
mod woke;
mod worlds;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use theseus_genesis::{Event as GenesisEvent, Genesis};
use theseus_lang::{Lang, Phrase, Setting};
use theseus_ledger::{
    ActOption, EntryId, Mode, OfferId, PetitionId, ProposalId, RulePick, Seen, TaskId,
};

use engine::Engine;
use keys::{Keys, Listener};
use screen::{Pace, Place, Screen};
use signals::Heeds;
use stage::Stage;
use woke::Woke;

pub use app::{Tui, View};
pub use art::{ColorMode, Palette, Renderer};
pub use attach::{Eyes, WithPictures};
pub use connect::{Heard, Job, Question};
pub use entry::is_command;
pub use fonts::Fonts;
pub use ground::Trouble;
pub use roster::{Alias, Blocked, Filter, Hidden, Model, Provider, Roster};
pub use svg::child as draw_svg;
pub use ui::md::flat;

/// Ok: what Theseus says back, shown in the conversation (empty for nothing). Err: a refusal or a
/// failure, shown in the thread colour.
pub type Reply = Result<Phrase, Phrase>;

/// A slash command and what it does.
pub type Command = (&'static str, fn(Lang) -> &'static str);

/// Wakes the bridge ([`Bridge::live`]).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// An answer as it is being given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Speaking {
    /// The text so far.
    pub text: String,
    /// It is running a script to look something up.
    pub looking: bool,
}

/// How the scripts begin that the engine runs for the role `operator` to write down what the
/// sovereign decided: what became of a proposal, a goal, a correction. The log shows what they
/// wrote, and Work leaves them out. Other scripts of that role were run by hand.
pub const RECORDS: [&str; 9] = [
    "// What became of proposal/",
    "// The sovereign set this goal.",
    "// The sovereign said this goal is reached.",
    "// The sovereign dropped this goal.",
    "// The sovereign took up this goal again.",
    "// The sovereign holds work to this from now on",
    "// The sovereign dropped this rule.",
    "// The page of a rule reads again as the sovereign decided it",
    "// The operator asked on the bridge to correct ",
];

/// The actions the TUI triggers. The TUI never writes the ledger or the Canon itself.
///
/// Called on the UI thread: return promptly and do long work elsewhere. What the engine does about
/// it reaches the screen through the ledger.
pub trait Bridge {
    /// A message, or a slash command the TUI does not answer itself (`/models` is one it does). A
    /// message the engine took shows in the conversation through the ledger, and so does its answer.
    fn submit(&mut self, line: &str) -> Reply;
    /// A message with pictures, or one for a model picked for it alone. Like any message, it shows
    /// in the conversation through the ledger.
    fn say_with(&mut self, _said: WithPictures) -> Reply {
        Err(Phrase::of(|l| l.cannot.send_pictures))
    }
    /// Which model would answer now, and whether it takes pictures. `None`: nothing would, or
    /// nobody knows.
    fn eyes(&self) -> Option<Eyes> {
        None
    }
    /// The sovereign talks an open petition over. It is a message like any other: the petition
    /// stays open.
    fn discuss(&mut self, _petition: PetitionId, _text: &str) -> Reply {
        Err(Phrase::of(|l| l.cannot.answer))
    }
    /// The sovereign starts a Task offered in the conversation, or (`false`) not yet. `plans`: the
    /// card they picked it on said that it also starts what it plans (Parts.tla `Start`).
    fn decide(&mut self, _offer: TaskId, _start: bool, _plans: bool) -> Reply {
        Err(Phrase::of(|l| l.cannot.start))
    }
    /// The sovereign has `work`, which ended, tried again. `plans`: the card they picked it on said
    /// that this also starts what it plans (Parts.tla `Again`).
    fn again(&mut self, _work: TaskId, _plans: bool) -> Reply {
        Err(Phrase::of(|l| l.cannot.start))
    }
    /// The crew that `offer` is for plans work and does none itself, so its card may say that it
    /// starts what it plans. Asked once for each offer, and for work to be tried again.
    fn plans(&self, _offer: TaskId) -> bool {
        false
    }
    /// The sovereign picked `option` of a card Theseus put in the conversation, or (`None`) not
    /// now. Only their own key press comes here (ConversationActs.tla `Choose`). What came of it
    /// shows on the card, through the ledger.
    fn choose(&mut self, _offer: OfferId, _option: Option<usize>) -> Reply {
        Err(Phrase::of(|l| l.cannot.do_it))
    }
    /// Why a command line makes no sense now, such as switching on what is on; `None`: it can be
    /// chosen. Asked at every poll while a card offers it.
    fn moot(&self, _line: &str) -> Option<Phrase> {
        None
    }
    /// What Theseus is saying right now, before the ledger has it. `None`: it is not answering.
    fn speaking(&self) -> Option<Speaking> {
        None
    }
    /// What can be asked at any moment, also while this engine is busy with something else.
    /// `wake` is for the engine to call, from any thread, whenever [`Live::speaking`] says
    /// something else. `None`: nothing, and then the screen waits for all that the engine does.
    fn live(&mut self, _wake: Wake) -> Option<Arc<dyn Live>> {
        None
    }
    /// Stops the answer being given. `false`: there was none.
    fn hush(&mut self) -> bool {
        false
    }
    /// The slash commands [`Bridge::submit`] takes, each with what it does, for the list `/`
    /// opens. A name that ends in a space wants an argument.
    fn commands(&self) -> &'static [Command] {
        &[]
    }
    /// Where a record came from that the engine keeps and the TUI does not read: a plank, as
    /// `procedure/guard@v1`. `None`: `target` names no such record.
    fn trace(&mut self, _target: &str) -> Option<Reply> {
        None
    }
    /// The sovereign answers an open petition.
    fn answer_petition(&mut self, petition: PetitionId, answer: &str) -> Reply;
    /// The sovereign decides a change a crew proposes: `approve`, `reject`, `reject <why>`, or
    /// `try again` for one that is approved and did not reach the World.
    fn decide_proposal(&mut self, _proposal: ProposalId, _answer: &str) -> Reply {
        Err(Phrase::of(|l| l.cannot.decide_change))
    }
    /// The sovereign picked, on one card, what is to become of pages that say a rule they did not
    /// decide (Canon.tla `HeldTo`). What comes of it is news.
    fn settle_rules(&mut self, _picks: &[(Seen, RulePick)]) -> Reply {
        Err(Phrase::of(|l| l.cannot.keep_rules))
    }
    /// The sovereign talks a proposed change over with Theseus. It stays open.
    fn discuss_proposal(&mut self, _proposal: ProposalId, _text: &str) -> Reply {
        Err(Phrase::of(|l| l.cannot.talk_over))
    }
    /// A crew ended without a word about what the sovereign had said to it, so Theseus has the
    /// message now and gives the answer. Called once for each. Why it cannot is news.
    fn answer_left(&mut self) {}
    /// The sovereign says something to a piece of work: to its crew while one can hear it
    /// ([`theseus_ledger::takes_words`]), else to Theseus, who answers.
    fn discuss_work(&mut self, _work: TaskId, _text: &str) -> Reply {
        Err(Phrase::of(|l| l.cannot.answer))
    }
    /// The sovereign asks for a logbook entry to be corrected. Entries are never edited; the
    /// engine appends a correction that points back at `entry`. It is never signed by the Captain
    /// (Logbook.tla: a correction is a crew entry, and the Captain signs only decisions).
    fn request_correction(&mut self, entry: EntryId, note: &str) -> Reply;
    /// What the engine has to say since the last call, oldest first: how work it took up earlier
    /// ended. Asked at every poll. Most of that shows in the ledger too, but work that failed
    /// before writing anything shows only here.
    fn news(&mut self) -> Vec<Reply> {
        Vec::new()
    }
    /// How much Theseus may do by itself now, shown beside the box. Asked for every frame, so it
    /// must not touch the ledger. `None`: this engine has no such modes.
    fn mode(&self) -> Option<Mode> {
        None
    }
    /// The language the user set for the bridge. Asked at every poll. `None`: this engine keeps no
    /// such setting, and what [`TuiOptions`] says holds.
    fn language(&self) -> Option<Setting> {
        None
    }
    /// The bridge speaks `lang` from now on, for what Theseus says of its buttons.
    fn speaks(&mut self, _lang: Lang) {}
    /// Whether the commands of crews are kept from what is Theseus's own, shown beside the mode while
    /// it is so. Asked for every frame, like the mode.
    fn shield(&self) -> bool {
        false
    }
    /// The sovereign sets the mode; `how` says what they did, for the record. Ok: what it means,
    /// in a line.
    fn set_mode(&mut self, _mode: Mode, _how: &str) -> Reply {
        Err(Phrase::of(|l| l.cannot.set))
    }
    /// Whether what is under way may stand beside the talk where the window is wide enough. Asked
    /// for every frame, as the mode is.
    fn panel(&self) -> bool {
        true
    }
    /// The words of the card that offers yolo, for the question Shift+Tab asks before it. `None`:
    /// there are none, and the TUI has its own.
    fn yolo(&self) -> Option<ActOption> {
        None
    }
    /// Where the first goal stands (`spec/Genesis.tla`); `None` before one was stated. Asked at
    /// every poll.
    fn genesis(&mut self) -> Option<Genesis> {
        None
    }
    /// Why nothing can start, when the branch checked out does not have the project's World.
    /// Asked when the World's files change and none is there.
    fn adrift(&mut self) -> Option<Phrase> {
        None
    }
    /// What is wrong with the World besides files that cannot be read, each with the page it is
    /// about: Theseus goes on without it. Asked when the World's files change.
    fn trouble(&mut self) -> Vec<(String, Phrase)> {
        Vec::new()
    }
    /// What the sovereign does about the first goal: an answer, a changed line, an agreement.
    fn first_goal(&mut self, _event: GenesisEvent) -> Reply {
        Err(Phrase::of(|l| l.cannot.first_goal))
    }
    /// Why started work has no crew, where this engine knows: "it could not start: …". Asked at
    /// every poll.
    fn refused(&self) -> BTreeMap<TaskId, Phrase> {
        BTreeMap::new()
    }
    /// Those of them that nothing is wrong with: they go on as soon as there is a place for them.
    fn queued(&self) -> BTreeSet<TaskId> {
        BTreeSet::new()
    }
    /// Whether Theseus dreams right now: in the ledger a dream that gave way looks the same.
    /// `None`: this engine does not know.
    fn dreaming(&self) -> Option<bool> {
        None
    }
    /// How many voyages this engine has at sea: quitting stops them where they stand, so Ctrl+C
    /// then asks once more.
    fn at_sea(&self) -> usize {
        0
    }
    /// What has given way under the project since it was opened: its folder, its records, the disk,
    /// git. Asked at every poll, so it only looks; `doubt`: something was refused, and it may be for
    /// that. `None`: it stands. What waited for it goes on by itself then.
    fn ground(&mut self, _doubt: bool) -> Option<Trouble> {
        None
    }
    /// What there is to say about fonts under the box of the opening screen. Asked at every poll,
    /// so it must not go looking. `None`: nothing, as when every character has one.
    fn fonts(&mut self) -> Option<Fonts> {
        None
    }
    /// The sovereign picked that line, or (`false`) “Not now” on it. Ok: what to tell them in the
    /// conversation, if anything.
    fn pick_fonts(&mut self, _yes: bool) -> Reply {
        Err(Phrase::of(|l| l.cannot.fonts))
    }
    /// The models as they stand, if that changed since the last call. Asked at every poll.
    fn roster(&mut self) -> Option<Arc<Roster>> {
        None
    }
    /// What the background jobs below have to say since the last call, oldest first. A job's last
    /// word is `SignInEnded` or `KeyStored`, and the roster shows its outcome by then.
    fn heard(&mut self) -> Vec<(Job, Heard)> {
        Vec::new()
    }
    /// Signs in to `provider` in the background.
    fn sign_in(&mut self, _job: Job, _provider: &str) {}
    /// Answers what `job` last asked.
    fn answer(&mut self, _job: Job, _answer: Hidden) {}
    /// Stores a key for `provider` in the background, with the settings that belong to it.
    fn store_key(
        &mut self,
        _job: Job,
        _provider: &str,
        _key: Hidden,
        _settings: Vec<(String, String)>,
    ) {
    }
    /// Stops `job`. It may still be heard of, and what a provider has already granted is kept.
    fn cancel(&mut self, _job: Job) {}
    /// Lets `alias` name `model` (`provider/id`), if its provider can be called right now.
    fn set_alias(&mut self, _alias: &str, _model: &str) -> Reply {
        Err(Phrase::of(|l| l.cannot.models))
    }
}

/// The part of a [`Bridge`] that never waits: the screen asks it whenever it likes. Each is what the
/// method of that name says there.
pub trait Live: Send + Sync {
    fn speaking(&self) -> Option<Speaking>;
    fn hush(&self) -> bool;
    fn mode(&self) -> Option<Mode>;
    fn panel(&self) -> bool;
    fn shield(&self) -> bool {
        false
    }
    fn at_sea(&self) -> usize;
}

pub struct TuiOptions {
    /// The ledger file (SQLite). It may not exist yet; the TUI waits for it.
    pub ledger: PathBuf,
    /// The World: the Canon's root directory.
    pub world: PathBuf,
    bridge: Engine,
    pub palette: Palette,
    /// How the opening screen draws the scene.
    pub renderer: Renderer,
    /// `None`: truecolor when `COLORTERM` says so, 256 colours otherwise.
    pub color: Option<ColorMode>,
    /// The opening scene moves, the oars row while a crew works, arrivals settle in four steps,
    /// and an answer flows in. Off: still pictures, arrivals keep a mark until seen, and an answer
    /// is there as it comes.
    pub motion: bool,
    /// The name of the project the ship was found in, for the opening screen.
    pub project: Option<String>,
    /// Run the thread from the ship to the box when the TUI opens. Off: it is there at once.
    pub splash: bool,
    /// How long that takes.
    pub opening: Duration,
    /// How often to look at the ledger and the Canon for changes.
    pub poll: Duration,
    /// The language the user chose, where the engine keeps none ([`Bridge::language`]).
    pub language: Setting,
    /// The language of their locale, until they wrote something.
    pub locale: Lang,
}

impl TuiOptions {
    /// [`TuiOptions::new`] for an engine that [`run`] may put on a thread of its own ([`Bridge::live`]), so
    /// that the screen goes on while it works.
    pub fn aside(
        ledger: impl Into<PathBuf>,
        world: impl Into<PathBuf>,
        bridge: Box<dyn Bridge + Send>,
    ) -> TuiOptions {
        TuiOptions {
            bridge: Engine::Free(bridge),
            ..TuiOptions::new(ledger, world, Box::new(engine::Gone))
        }
    }

    pub fn new(
        ledger: impl Into<PathBuf>,
        world: impl Into<PathBuf>,
        bridge: Box<dyn Bridge>,
    ) -> TuiOptions {
        TuiOptions {
            ledger: ledger.into(),
            world: world.into(),
            bridge: Engine::Here(bridge),
            palette: Palette::default(),
            renderer: Renderer::default(),
            color: None,
            motion: true,
            project: None,
            splash: true,
            opening: Duration::from_millis(1400),
            poll: Duration::from_millis(500),
            language: Setting::Always(Lang::En),
            locale: Lang::En,
        }
    }
}

/// Runs the TUI in the current terminal until the operator quits. Fails if the World cannot be
/// read or the terminal cannot be driven; a missing or unreadable ledger is shown, not fatal.
pub fn run(opts: TuiOptions) -> io::Result<()> {
    let mut tui = Tui::new(opts)?;
    if !io::stdout().is_terminal() {
        return Err(io::Error::other(NO_TERMINAL));
    }
    ratatui::try_init().map_err(|e| io::Error::other(format!("{NO_TERMINAL} ({e})")))?;
    // a panic hands the terminal back, but one that a thread keeps to itself ends nothing: the
    // screen says what is missing
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or_default();
        if name != pictures::THREAD && !name.starts_with(woke::WORKER) {
            hook(info);
        }
    }));
    let result = bridge(&mut tui);
    let _ = execute!(io::stdout(), DisableBracketedPaste);
    ratatui::try_restore()?;
    result
}

const NO_TERMINAL: &str = "the bridge needs a terminal to draw on, and there is none here; `theseus --help` lists what works without one";

/// Runs `tui` on the terminal until it is quit. This thread takes what comes in and draws, and
/// waits for nothing else: keys are read, frames written, the ledger looked at and the engine
/// asked on others.
fn bridge(tui: &mut Tui) -> io::Result<()> {
    let (told, woke) = channel();
    let place = Place::here();
    let screen = Screen::new(io::stdout(), !place.tmux, told.clone())?;
    let mut terminal = ratatui::Terminal::new(screen)?;
    // asked before any key is read: the terminal answers where keys come from
    let mut typed = Vec::new();
    let mut answered = None;
    if let Some(mut asked) = ask::Asked::new() {
        let since = Instant::now();
        // most answer at once; where none comes, there is something to look at meanwhile
        if asked.listen(Duration::from_millis(150)) {
            answered = Some(since.elapsed());
        } else {
            tui.refresh_if_due();
            terminal.draw(|f| tui.render(f))?;
            asked.listen(Duration::from_secs(2));
        }
        let (picker, early) = asked.end();
        typed = early;
        if let Some(picker) = picker {
            tui.draw_with(picker);
        }
    }
    execute!(io::stdout(), EnableBracketedPaste)?;
    let _keys = Listener::new(Keys::after(&typed), told.clone())?;
    let _signals = Heeds::new(told.clone())?;
    tui.go_aside(told)?;
    let mut stage = Stage::new(terminal, woke, Pace::new(place, answered));
    // nobody has heard until now whether the window changed under what stands there already
    stage.whole()?;
    tui.stage = Some(Box::new(stage));
    let result = turns(tui);
    // the terminal has the last frame before anything else is written to it
    tui.stage = None;
    result
}

/// The loop: all that waits, in the order in which it came, and then one frame for it.
fn turns(tui: &mut Tui) -> io::Result<()> {
    // `Tui` has the stage whenever the engine may be asked, which waits on it
    let lost = || io::Error::other("the terminal is lost");
    loop {
        let mut stage = tui.stage.take().ok_or_else(lost)?;
        let rest = tui.wait();
        stage.wait(tui, rest)?;
        tui.stage = Some(stage);
        while let Some(w) = tui.stage.as_mut().and_then(|s| s.first()) {
            let keys = w.is_key();
            if let Some(stage) = &mut tui.stage {
                stage.soon |= !matches!(w, Woke::Engine);
            }
            let goes_on = tui.take_in(w)?;
            if let Some(stage) = &mut tui.stage {
                stage.meter.lap_of(keys);
            }
            if !goes_on {
                return Ok(());
            }
        }
        tui.refresh_if_due();
        let mut stage = tui.stage.take().ok_or_else(lost)?;
        stage.meter.lap_of(false);
        stage.draw(tui)?;
        stage.meter.end();
        tui.stage = Some(stage);
    }
}

/// Reads a line from the terminal without showing it. `None`: Ctrl-C, Ctrl-D or Esc.
pub fn read_hidden() -> io::Result<Option<String>> {
    enable_raw_mode()?;
    let mut line = connect::Typed::default();
    let read = loop {
        let key = match event::read() {
            Ok(Event::Key(key)) if key.kind != KeyEventKind::Release => key,
            Ok(_) => continue,
            Err(e) => break Err(e),
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Enter => break Ok(Some(line.text)),
            KeyCode::Esc | KeyCode::Char('c' | 'd') if ctrl || key.code == KeyCode::Esc => {
                break Ok(None);
            }
            KeyCode::Char(_) if ctrl => {}
            code => {
                line.edit(code);
            }
        }
    };
    disable_raw_mode()?;
    eprintln!();
    read
}
