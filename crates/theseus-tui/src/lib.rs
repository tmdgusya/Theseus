//! The bridge the owner looks through: the Canon and the Ledger in a terminal, under the black
//! sail across the moon.
//!
//! The TUI only reads. It opens the ledger file read-only and polls it, reloads the Canon when its
//! files change, and shares no state with the engine. Everything the operator asks for (a goal or
//! a command from the Console, an answer to a petition, a logbook correction) goes out through a
//! [`Bridge`]; its effect comes back through the ledger the TUI polls, and what the engine has to
//! say about it later through [`Bridge::news`]. `/why` stays in the TUI: it only reads. `/models`
//! is a flow of its own (`spec/Connect.tla`): the TUI walks it over the [`Roster`] the bridge hands
//! it, and the bridge signs in, stores keys and names models.
//!
//! ```no_run
//! # use theseus_tui::{Bridge, Reply, TuiOptions};
//! # use theseus_ledger::{EntryId, PetitionId};
//! struct Engine;
//! impl Bridge for Engine {
//!     fn submit(&mut self, line: &str) -> Reply { Ok(format!("heard: {line}")) }
//!     fn answer_petition(&mut self, _: PetitionId, _: &str) -> Reply { Ok(String::new()) }
//!     fn request_correction(&mut self, _: EntryId, _: &str) -> Reply { Ok(String::new()) }
//! }
//! theseus_tui::run(TuiOptions::new(".theseus/ledger.db", "world", Box::new(Engine)))?;
//! # Ok::<(), std::io::Error>(())
//! ```

mod app;
pub mod art;
mod connect;
mod model;
mod reader;
mod roster;
mod ui;
mod why;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use theseus_ledger::{EntryId, PetitionId};

pub use app::{Tui, View};
pub use art::{ColorMode, Palette, Renderer};
pub use connect::{Heard, Job, Question};
pub use roster::{Alias, Filter, Hidden, Model, Provider, Roster};

/// Ok: what Theseus says back, shown in the Console (empty for nothing). Err: a refusal or a
/// failure, shown in the thread colour.
pub type Reply = Result<String, String>;

/// The actions the TUI triggers. The TUI never writes the ledger or the Canon itself.
///
/// Called on the UI thread: return promptly and do long work elsewhere. What the engine does about
/// it reaches the screen through the ledger.
pub trait Bridge {
    /// A line typed in the Console: a goal, or a slash command other than `/why` and `/models`.
    fn submit(&mut self, line: &str) -> Reply;
    /// The sovereign answers an open petition.
    fn answer_petition(&mut self, petition: PetitionId, answer: &str) -> Reply;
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
    /// How many voyages this engine has at sea: quitting stops them where they stand, so `q`
    /// then asks once more.
    fn at_sea(&self) -> usize {
        0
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
        Err("this bridge names no models".into())
    }
}

pub struct TuiOptions {
    /// The ledger file (SQLite). It may not exist yet; the TUI waits for it.
    pub ledger: PathBuf,
    /// The World: the Canon's root directory.
    pub world: PathBuf,
    pub bridge: Box<dyn Bridge>,
    pub palette: Palette,
    /// How the departure splash draws the scene. The header always uses blocks.
    pub renderer: Renderer,
    /// `None`: truecolor when `COLORTERM` says so, 256 colours otherwise.
    pub color: Option<ColorMode>,
    /// The splash's sea moves, the header's while the crew rows, and arrivals settle in four
    /// steps (at most 10 frames a second). Off: still pictures, and arrivals keep a mark until
    /// seen.
    pub motion: bool,
    /// Open on the departure splash. It is skipped anyway below 80×24.
    pub splash: bool,
    /// How often to look at the ledger and the Canon for changes.
    pub poll: Duration,
}

impl TuiOptions {
    pub fn new(
        ledger: impl Into<PathBuf>,
        world: impl Into<PathBuf>,
        bridge: Box<dyn Bridge>,
    ) -> TuiOptions {
        TuiOptions {
            ledger: ledger.into(),
            world: world.into(),
            bridge,
            palette: Palette::default(),
            renderer: Renderer::default(),
            color: None,
            motion: true,
            splash: true,
            poll: Duration::from_millis(500),
        }
    }
}

/// Runs the TUI in the current terminal until the operator quits. Fails if the World cannot be
/// read or the terminal cannot be driven; a missing or unreadable ledger is shown, not fatal.
pub fn run(opts: TuiOptions) -> io::Result<()> {
    let mut tui = Tui::new(opts)?;
    let mut terminal = ratatui::try_init()?;
    let result = (|| -> io::Result<()> {
        loop {
            tui.refresh_if_due();
            if tui.needs_draw() {
                terminal.draw(|f| tui.render(f))?;
            }
            if !event::poll(tui.wait())? {
                continue;
            }
            match event::read()? {
                Event::Key(k) if k.kind != KeyEventKind::Release => {
                    if !tui.key(k) {
                        return Ok(());
                    }
                }
                Event::Resize(..) => tui.touch(),
                _ => {}
            }
        }
    })();
    ratatui::try_restore()?;
    result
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
