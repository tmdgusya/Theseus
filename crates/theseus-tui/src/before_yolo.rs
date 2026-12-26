//! The question before yolo (`spec/BeforeYolo.tla`). Shift+Tab goes to the next mode at once, but
//! yolo starts work by itself, so there the key only asks. The question says what yolo does, in the
//! words of the card that offers it, and stands above the box on every view, since the key works
//! there too. Until it is answered nothing changes, and what is in the box stays as it is:
//!
//! - only a pick enters yolo, and it counts only once all of the question was on the screen: an
//!   Enter pressed before that was meant for something else;
//! - Shift+Tab goes on to the mode after yolo, so the way round is never stuck there; Esc and "Not
//!   now" leave the mode as it was;
//! - who types goes on with the box, and the question goes away. A "yes" typed into the empty box
//!   was meant for it, though, and for no other card: the question comes back with its button lit,
//!   and the pick is still theirs to make.
//!
//! Who names yolo (`/autonomy yolo`, `--autonomy yolo`, their own configuration, a card in the
//! talk) has said it, and is not asked again.

use std::cell::Cell;
use std::time::Instant;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use theseus_lang::Phrase;
use theseus_ledger::{ActOption, Mode};

use crate::aim::REACTS;
use crate::app::Tui;
use crate::questions::agrees;

#[derive(Default)]
pub(crate) struct BeforeYolo {
    pub asking: Option<Asking>,
    /// The words in the box were begun while it was open.
    spoken: bool,
    /// When it was answered.
    over: Option<Instant>,
}

/// The question, while it is open.
pub(crate) struct Asking {
    /// The mode it was asked in, which stays until it is answered.
    pub mode: Mode,
    /// The words of the card that offers yolo.
    pub words: ActOption,
    /// What is lit: to switch, or "Not now".
    pub pick: Option<bool>,
    /// Whether the last frame had all of it; `None`: it is in no frame yet.
    pub whole: Cell<Option<bool>>,
    /// Since when all of it is on the screen.
    shown: Option<Instant>,
}

impl BeforeYolo {
    /// An Enter pressed at `at` can be an answer to the question.
    fn was_read(&self, at: Instant) -> bool {
        let shown = self.asking.as_ref().and_then(|a| a.shown);
        shown.is_some_and(|shown| at >= shown + REACTS)
    }
}

/// What it says of an engine that has no words for it.
fn words() -> ActOption {
    ActOption {
        name: "autonomy.yolo".into(),
        line: "/autonomy yolo".into(),
        button: Phrase::of(|l| l.can.autonomy_yolo_button),
        says: Phrase::of(|l| l.can.autonomy_yolo_says),
        note: Phrase::default(),
        look: false,
        keeps: None,
        tells: None,
    }
}

impl Tui {
    /// Shift+Tab: the next autonomy mode, and on the footer what it means. Before yolo it asks.
    pub(crate) fn next_mode(&mut self) {
        match self.bridge.mode() {
            Some(mode) if mode.next() == Mode::Yolo => self.ask_before_yolo(mode, None),
            Some(mode) => self.go_to_mode(mode.next()),
            None => {}
        }
    }

    fn go_to_mode(&mut self, mode: Mode) {
        let set = self.has_engine(move |b| b.set_mode(mode, "Shift+Tab"));
        self.notice = Some(match set {
            Ok(said) => (self.lang.app.explains(&said.is(self.lang)), false),
            Err(why) => (format!("✗ {}", why.is(self.lang)), true),
        });
    }

    fn ask_before_yolo(&mut self, mode: Mode, pick: Option<bool>) {
        self.before_yolo.spoken = false;
        self.lit = None;
        self.before_yolo.asking = Some(Asking {
            mode,
            words: self.bridge.yolo().unwrap_or_else(words),
            pick,
            whole: Cell::new(None),
            shown: None,
        });
    }

    /// Lets go of a question that is about nothing any more: the mode is another by now, or
    /// `/models` has the keys.
    pub(crate) fn still_before_yolo(&mut self) {
        let mode = self.bridge.mode();
        let moot = |a: &Asking| Some(a.mode) != mode || self.connect.is_open();
        if self.before_yolo.asking.as_ref().is_some_and(moot) {
            self.before_yolo.asking = None;
        }
    }

    /// A key while the question is open. `false`: it does what it always does.
    pub(crate) fn before_yolo_key(&mut self, k: KeyEvent) -> bool {
        self.still_before_yolo();
        let Some(asking) = &mut self.before_yolo.asking else {
            return false;
        };
        match k.code {
            KeyCode::BackTab => {
                self.before_yolo.asking = None;
                self.go_to_mode(Mode::Yolo.next());
            }
            _ if !(k.modifiers - KeyModifiers::SHIFT).is_empty() => return false,
            KeyCode::Esc => self.before_yolo.asking = None,
            KeyCode::Left | KeyCode::Up => {
                asking.pick = Some(asking.pick.is_some());
                self.lit = None;
            }
            KeyCode::Right | KeyCode::Down => {
                asking.pick = Some(asking.pick.is_none());
                self.lit = None;
            }
            KeyCode::Enter if k.modifiers.is_empty() => self.answer_before_yolo(),
            _ => return false,
        }
        true
    }

    fn answer_before_yolo(&mut self) {
        let Some(asking) = &self.before_yolo.asking else {
            return;
        };
        match (asking.whole.get(), asking.pick) {
            (None, _) => {
                self.missed();
            }
            (Some(false), _) => {
                self.notice = Some((self.lang.before_yolo.no_room.into(), false));
            }
            (_, None) => self.notice = Some((self.lang.before_yolo.pick_first.into(), false)),
            (_, Some(true)) if !self.seen_lit() => {}
            (_, Some(yes)) => {
                self.before_yolo.asking = None;
                if yes {
                    self.go_to_mode(Mode::Yolo);
                }
                self.before_yolo.over = Some(Instant::now());
            }
        }
    }

    /// An Enter pressed at `at` is for a screen that nobody had seen yet, and does nothing: the
    /// question was not there, or was there until just now and the words in the box are no answer.
    pub(crate) fn too_soon_for_yolo(&mut self, at: Instant) -> bool {
        if self.before_yolo.asking.is_some() {
            return !self.before_yolo.was_read(at) && self.missed();
        }
        self.before_yolo.over.is_some_and(|over| at < over + REACTS)
    }

    /// The last frame drawn is with the terminal.
    pub(crate) fn before_yolo_shown(&mut self) {
        if let Some(a) = &mut self.before_yolo.asking
            && a.whole.get() == Some(true)
        {
            a.shown.get_or_insert_with(Instant::now);
        }
    }

    /// What is in the box, to see whether a key or a paste changes it.
    pub(crate) fn box_before_yolo(&self) -> Option<String> {
        let asking = self.before_yolo.asking.is_some();
        asking.then(|| self.console.line.text.clone())
    }

    /// The question gives way to who types. `was`: what was in the box ([`Tui::box_before_yolo`]).
    pub(crate) fn before_yolo_follows(&mut self, was: Option<String>) {
        let line = &self.console.line.text;
        if let Some(was) = was.filter(|was| was != line)
            && self.before_yolo.asking.take().is_some()
        {
            self.before_yolo.spoken = was.is_empty() && self.console.prompt.is_open();
        }
        if line.is_empty() {
            self.before_yolo.spoken = false;
        }
    }

    /// A "yes" that answers the question: it is back, and Enter picks what is lit.
    pub(crate) fn nods_to_yolo(&mut self, text: &str) -> bool {
        let spoken = std::mem::take(&mut self.before_yolo.spoken);
        let mode = self.bridge.mode().filter(|m| m.next() == Mode::Yolo);
        let Some(mode) = mode.filter(|_| spoken && agrees(text)) else {
            return false;
        };
        self.clear_box();
        self.ask_before_yolo(mode, Some(true));
        self.lit = Some(Instant::now());
        let button = self.before_yolo.asking.as_ref().map(|a| &a.words.button);
        let button = button.map_or("", |b| b.is(self.lang));
        self.notice = Some((self.lang.before_yolo.enter_picks(&button), false));
        true
    }
}
