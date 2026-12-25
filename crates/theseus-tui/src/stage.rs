//! The terminal and all that wakes the bridge. One turn of the loop waits for something to come,
//! takes it in, and draws one frame for all of it. While the engine is waited for, the turns go on
//! without taking keys: those stay in their order and are read when it has answered.

use std::collections::VecDeque;
use std::io;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::crossterm::event::{Event, KeyEventKind};

use crate::app::Tui;
use crate::engine::ENGINE;
use crate::look::LEDGER;
use crate::meter::{self, Meter};
use crate::screen::{Pace, SLOWEST, Screen};
use crate::woke::Woke;

/// Something that is due and cannot be done yet is not looked at more often than this.
const LEAST: Duration = Duration::from_millis(2);

pub(crate) struct Stage {
    pub terminal: Terminal<Screen>,
    woke: Receiver<Woke>,
    /// What came and was not taken in yet, oldest first.
    later: VecDeque<Woke>,
    pace: Pace,
    pub meter: Meter,
    /// Something waits to be seen that is not a step of a movement.
    pub soon: bool,
}

impl Stage {
    pub fn new(terminal: Terminal<Screen>, woke: Receiver<Woke>, pace: Pace) -> Stage {
        Stage {
            terminal,
            woke,
            later: VecDeque::new(),
            pace,
            meter: Meter::new(),
            soon: true,
        }
    }

    /// The first thing that waits, without waiting for one.
    pub fn first(&mut self) -> Option<Woke> {
        self.later.pop_front()
    }

    /// Waits until something came, the next frame may be drawn, or `rest` is over.
    pub fn wait(&mut self, tui: &mut Tui, rest: Duration) -> io::Result<()> {
        // the terminal says when it has taken the last frame
        let wait = match tui.needs_draw() {
            true if self.terminal.backend().waits == 0 => self.pace.wait(self.soon),
            true => SLOWEST,
            false => rest.max(LEAST),
        };
        let first = match wait.is_zero() {
            true => self.woke.try_recv().ok(),
            false => self.woke.recv_timeout(wait).ok(),
        };
        self.meter.begin();
        let all: Vec<Woke> = first.into_iter().chain(self.woke.try_iter()).collect();
        for w in all {
            match w {
                Woke::Sent(sent) => {
                    let sent = sent?;
                    self.terminal.backend_mut().waits -= 1;
                    self.pace.read(sent.took);
                    self.meter.sent(&sent);
                    tui.aim_shown();
                }
                w => self.later.push_back(w),
            }
        }
        Ok(())
    }

    /// Draws a frame if there is something to show and the terminal is ready for one.
    pub fn draw(&mut self, tui: &mut Tui) -> io::Result<()> {
        let ready = self.terminal.backend().waits == 0 && self.pace.wait(self.soon).is_zero();
        if !(ready && tui.needs_draw()) {
            return Ok(());
        }
        let (from, meter) = (Instant::now(), &mut self.meter);
        self.terminal.draw(|f| {
            tui.render(f);
            meter.turn.layout = meter.lap();
        })?;
        meter.turn.diff = meter.lap();
        meter.turn.sent = self.terminal.backend().waits > 0;
        if !meter.turn.sent {
            // it is what is on screen already
            meter.turn.shown = meter::now();
            tui.aim_shown();
        }
        self.pace.drew(from, from.elapsed());
        self.soon = false;
        Ok(())
    }
}

impl Tui {
    /// Takes in what woke the bridge. `false`: the operator quit.
    pub(crate) fn take_in(&mut self, woke: Woke) -> io::Result<bool> {
        match woke {
            Woke::Event(Event::Key(k), at) if k.kind != KeyEventKind::Release => {
                return Ok(self.key_at(k, at));
            }
            Woke::Event(Event::Paste(text), _) => self.paste(&text),
            Woke::Event(Event::Resize(..), _) => self.touch(),
            Woke::Deaf(e) => return Err(e),
            Woke::Died(name) if name != LEDGER && name != ENGINE => {
                return Err(io::Error::other(format!(
                    "the part of the bridge that is for the {name} broke; open Theseus again"
                )));
            }
            news => self.hear_of(news),
        }
        Ok(true)
    }

    /// Goes on drawing until something comes that `wanted` takes, or until `until`. All else stays
    /// for the loop, in its order.
    pub(crate) fn meanwhile(
        &mut self,
        until: Option<Instant>,
        wanted: impl Fn(&Woke) -> bool,
    ) -> Option<Woke> {
        let mut stage = self.stage.take()?;
        stage.meter.end();
        let found = loop {
            if let Some(at) = stage.later.iter().position(&wanted) {
                break stage.later.remove(at);
            }
            let left = until.map_or(Duration::MAX, |u| {
                u.saturating_duration_since(Instant::now())
            });
            if left.is_zero() {
                break None;
            }
            self.flow();
            let rest = left.min(self.next_step());
            let turned = stage.wait(self, rest).and_then(|()| stage.draw(self));
            stage.meter.end();
            if let Err(e) = turned {
                stage.later.push_back(Woke::Deaf(e));
                break None;
            }
        };
        stage.meter.begin();
        self.stage = Some(stage);
        found
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::thread;

    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::layout::Rect;
    use ratatui::{TerminalOptions, Viewport};
    use theseus_ledger::{EntryId, Ledger, Mode, PetitionId};

    use super::*;
    use crate::screen::Place;
    use crate::{Bridge, Live, Reply, Speaking, TuiOptions, Wake, turns};

    const LONG: Duration = Duration::from_millis(400);

    /// An engine that takes its time for each message, and breaks at one.
    #[derive(Clone, Default)]
    struct Slow {
        took: Arc<Mutex<Vec<String>>>,
        busy: Arc<AtomicUsize>,
    }

    impl Live for Slow {
        fn speaking(&self) -> Option<Speaking> {
            None
        }
        fn hush(&self) -> bool {
            false
        }
        fn mode(&self) -> Option<Mode> {
            None
        }
        fn at_sea(&self) -> usize {
            0
        }
    }

    impl Bridge for Slow {
        fn submit(&mut self, line: &str) -> Reply {
            assert!(line != "break", "as it was told to");
            self.busy.fetch_add(1, SeqCst);
            thread::sleep(LONG);
            self.busy.fetch_sub(1, SeqCst);
            self.took.lock().unwrap().push(line.to_owned());
            Ok(format!("took {line}"))
        }
        fn answer_petition(&mut self, _: PetitionId, _: &str) -> Reply {
            Ok(String::new())
        }
        fn request_correction(&mut self, _: EntryId, _: &str) -> Reply {
            Ok(String::new())
        }
        fn live(&mut self, _: Wake) -> Option<Arc<dyn Live>> {
            Some(Arc::new(self.clone()))
        }
    }

    /// A terminal that notes what the engine was at whenever it got a frame.
    struct Notes(Arc<AtomicUsize>, Arc<AtomicUsize>);

    impl io::Write for Notes {
        fn write(&mut self, some: &[u8]) -> io::Result<usize> {
            if self.0.load(SeqCst) > 0 {
                self.1.fetch_add(1, SeqCst);
            }
            Ok(some.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// The bridge in `dir`, run as on a terminal, while `plays` presses keys. How it looks at the
    /// end, and how many frames went out while the engine was busy.
    fn run(
        dir: &Path,
        engine: &Slow,
        plays: impl FnOnce(&Sender<Woke>) + Send + 'static,
    ) -> (String, usize) {
        let db = dir.join("ledger.sqlite");
        let l = Ledger::open(&db).unwrap();
        l.open_conversation("Talk", "world.md").unwrap();
        let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
        let mut tui = Tui::new(TuiOptions::aside(&db, world, Box::new(engine.clone()))).unwrap();
        let (told, woke) = channel();
        let frames = Arc::new(AtomicUsize::new(0));
        let notes = Notes(engine.busy.clone(), frames.clone());
        let screen = Screen::new(notes, false, told.clone()).unwrap();
        let fixed = TerminalOptions {
            viewport: Viewport::Fixed(Rect::new(0, 0, 100, 30)),
        };
        let terminal = Terminal::with_options(screen, fixed).unwrap();
        tui.go_aside(told.clone()).unwrap();
        let pace = Pace::new(Place::default(), None);
        tui.stage = Some(Box::new(Stage::new(terminal, woke, pace)));
        let keys = thread::spawn(move || {
            plays(&told);
            // the first press may only say what quitting loses
            for _ in 0..2 {
                press(&told, KeyCode::Char('c'), KeyModifiers::CONTROL);
            }
        });
        turns(&mut tui).unwrap();
        keys.join().unwrap();
        let mut seen = Terminal::new(TestBackend::new(100, 30)).unwrap();
        seen.draw(|f| tui.render(f)).unwrap();
        (seen.backend().to_string(), frames.load(SeqCst))
    }

    fn press(told: &Sender<Woke>, code: KeyCode, with: KeyModifiers) {
        let key = Event::Key(KeyEvent::new(code, with));
        // the bridge may be gone after the first Ctrl+C
        let _ = told.send(Woke::Event(key, Instant::now()));
    }

    fn types(told: &Sender<Woke>, text: &str) {
        for c in text.chars() {
            let code = if c == '\n' {
                KeyCode::Enter
            } else {
                KeyCode::Char(c)
            };
            press(told, code, KeyModifiers::NONE);
        }
    }

    #[test]
    fn the_screen_goes_on_while_the_engine_works_and_no_key_is_lost() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (seen, frames) = run(dir.path(), &engine, |told| {
            types(told, "one\ntwo\nthree");
        });
        assert_eq!(
            *engine.took.lock().unwrap(),
            ["one", "two"],
            "in their order"
        );
        assert!(
            seen.contains("took one") && seen.contains("took two"),
            "{seen}"
        );
        assert!(
            seen.contains("› three"),
            "what was typed meanwhile is in the box: {seen}"
        );
        assert!(frames > 0, "the box says that it is on its way");
    }

    #[test]
    fn an_engine_that_breaks_is_said_and_the_words_stay() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (seen, _) = run(dir.path(), &engine, |told| types(told, "break\n"));
        assert!(seen.contains("broke. Open Theseus again"), "{seen}");
        assert!(seen.contains("› break"), "{seen}");
    }

    #[test]
    fn a_ledger_nobody_reads_any_more_is_said() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (seen, _) = run(dir.path(), &engine, |told| {
            told.send(Woke::Died(LEDGER)).unwrap();
            types(told, "still here");
        });
        assert!(seen.contains("reads them broke"), "{seen}");
        assert!(seen.contains("› still here"), "{seen}");
    }

    #[test]
    fn without_the_keys_the_bridge_ends_and_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
        let engine = Box::new(Slow::default());
        let mut tui = Tui::new(TuiOptions::aside(dir.path().join("l"), world, engine)).unwrap();
        let died = tui.take_in(Woke::Died("keys")).unwrap_err().to_string();
        assert!(died.contains("for the keys broke"), "{died}");
    }
}
