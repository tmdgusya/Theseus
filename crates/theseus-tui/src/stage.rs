//! The terminal and all that wakes the bridge. One turn of the loop waits for something to come,
//! takes it in, and draws one frame for all of it. While the engine is waited for, the turns go on
//! without taking keys: those stay in their order and are read when it has answered.

use std::collections::VecDeque;
use std::io;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};

use crate::app::Tui;
use crate::connect::Typed;
use crate::engine::ENGINE;
use crate::look::LEDGER;
use crate::meter::{self, Meter};
use crate::pages::PAGES;
use crate::screen::{Pace, SLOWEST, Screen, Sent};
use crate::signals;
use crate::woke::Woke;

/// Something that is due and cannot be done yet is not looked at more often than this.
const LEAST: Duration = Duration::from_millis(2);

pub(crate) struct Stage {
    pub terminal: Terminal<Screen>,
    woke: Receiver<Woke>,
    /// What came and was not taken in yet, oldest first, and how many keys at its beginning are
    /// on screen already ([`Tui::foresees`]).
    later: VecDeque<Woke>,
    seen: u32,
    pace: Pace,
    /// When the operator last did something.
    touched: Instant,
    pub meter: Meter,
    /// Something waits to be seen that is not a step of a movement.
    pub soon: bool,
    /// The next frame has to be the whole screen.
    anew: bool,
}

/// How long the opening scene moves at its best after the last key.
const LOOKS: Duration = Duration::from_secs(60);

impl Stage {
    pub fn new(terminal: Terminal<Screen>, woke: Receiver<Woke>, pace: Pace) -> Stage {
        Stage {
            terminal,
            woke,
            later: VecDeque::new(),
            seen: 0,
            pace,
            touched: Instant::now(),
            meter: Meter::new(),
            soon: true,
            anew: true,
        }
    }

    /// The first thing that waits, without waiting for one.
    pub fn first(&mut self) -> Option<Woke> {
        let first = self.later.pop_front()?;
        let key = first.is_key();
        let seen = key && self.seen > 0;
        self.seen -= u32::from(seen);
        self.meter.turn.keys += u32::from(key && !seen);
        Some(first)
    }

    /// The terminal took a frame.
    fn sent(&mut self, sent: io::Result<Sent>) -> io::Result<()> {
        let sent = sent?;
        self.terminal.backend_mut().waits -= 1;
        self.pace.read(sent.took);
        self.meter.sent(&sent);
        Ok(())
    }

    /// Waits until the terminal has all that was sent to it, unless it takes nothing.
    pub fn settle(&mut self) -> io::Result<()> {
        const MOST: Duration = Duration::from_millis(500);
        let until = Instant::now() + MOST;
        while self.terminal.backend().waits > 0 {
            let left = until.saturating_duration_since(Instant::now());
            match self.woke.recv_timeout(left) {
                Ok(Woke::Sent(sent)) => self.sent(sent)?,
                Ok(w) => self.later.push_back(w),
                Err(_) => break,
            }
        }
        Ok(())
    }

    /// The next frame is the whole screen, after `takes`.
    pub fn anew(&mut self, takes: Vec<u8>) -> io::Result<()> {
        self.terminal.backend_mut().anew(takes);
        self.whole()
    }

    /// The next frame is the whole screen. ratatui does that by itself only where the window is of
    /// another size than at the last frame, but one that was made smaller and as large again may
    /// have lost what stood in it. Not `Terminal::clear`: it asks the terminal for the cursor, and
    /// one that never answers would end the bridge.
    pub fn whole(&mut self) -> io::Result<()> {
        self.anew = true;
        let area = self.terminal.get_frame().area();
        self.terminal.resize(area)
    }

    /// Waits until something came, the next frame may be drawn, or `rest` is over.
    pub fn wait(&mut self, tui: &mut Tui, rest: Duration) -> io::Result<()> {
        // the opening scene moves for whoever looks at it, not for an empty chair
        self.pace.alone = tui.at_home() && self.touched.elapsed() > LOOKS;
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
                    self.sent(sent)?;
                    tui.aim_shown();
                }
                w => {
                    if matches!(w, Woke::Event(..)) {
                        self.touched = Instant::now();
                        self.pace.alone = false;
                    }
                    self.later.push_back(w);
                }
            }
        }
        Ok(())
    }

    /// Has the box show what waits here for it.
    fn foresee(&mut self, tui: &mut Tui) {
        let shown = tui.foresees(&self.later);
        if shown > self.seen {
            self.meter.turn.keys += shown - self.seen;
            self.soon = true;
            self.seen = shown;
        }
    }

    /// Draws a frame if there is something to show and the terminal is ready for one.
    pub fn draw(&mut self, tui: &mut Tui) -> io::Result<()> {
        let ready = self.terminal.backend().waits == 0 && self.pace.wait(self.soon).is_zero();
        if !(ready && tui.needs_draw()) {
            return Ok(());
        }
        let (from, meter) = (Instant::now(), &mut self.meter);
        meter.turn.light = !self.anew && tui.only_glints();
        if meter.turn.light {
            let cells = tui.light_moves();
            meter.turn.layout = meter.lap();
            let screen = self.terminal.backend_mut();
            screen.draw(cells.iter().map(|(x, y, cell)| (*x, *y, cell)))?;
            if let Some(cursor) = tui.light.cursor {
                screen.set_cursor_position(cursor)?;
            }
            Backend::flush(screen)?;
        } else {
            self.anew = false;
            self.terminal.draw(|f| {
                tui.render(f);
                meter.turn.layout = meter.lap();
            })?;
        }
        meter.turn.diff = meter.lap();
        meter.turn.said = tui.says() as u64;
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
                if signals::stops(&k) {
                    self.steps_aside()?;
                    return Ok(true);
                }
                return Ok(self.key_at(k, at));
            }
            Woke::End => return Ok(false),
            Woke::Stop => self.steps_aside()?,
            Woke::Back => self.comes_back()?,
            Woke::Event(Event::Paste(text), _) => self.paste(&text),
            Woke::Event(Event::Resize(..), _) => {
                if let Some(stage) = &mut self.stage {
                    stage.whole()?;
                }
                self.touch();
            }
            Woke::Deaf(e) => return Err(e),
            Woke::Died(name) if ![LEDGER, ENGINE, PAGES].contains(&name) => {
                return Err(io::Error::other(self.lang.note.part_broke(&name)));
            }
            news => self.hear_of(news),
        }
        Ok(true)
    }

    /// While something is waited for, the box shows what is typed meanwhile: of the next message
    /// if it is this one that is on its way. Those keys still wait in `later`, and do what they
    /// do once the wait is over. How many they are.
    fn foresees(&mut self, later: &VecDeque<Woke>) -> u32 {
        if self.connect.is_open() {
            return 0;
        }
        let mut next = match self.sending {
            true => Typed::default(),
            false => self.console.line.clone(),
        };
        let mut keys = 0;
        for w in later.iter().filter(|w| matches!(w, Woke::Event(..))) {
            match w {
                Woke::Event(Event::Key(k), _) if k.kind == KeyEventKind::Release => {}
                Woke::Event(Event::Key(k), _)
                    if (k.modifiers - KeyModifiers::SHIFT).is_empty()
                        && matches!(k.code, KeyCode::Char(_) | KeyCode::Backspace) =>
                {
                    next.edit(k.code);
                    keys += 1;
                }
                _ => break,
            }
        }
        if keys > 0 && self.ahead.as_ref() != Some(&next) {
            self.ahead = Some(next);
            self.touch();
        }
        keys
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
            let turned = stage.wait(self, rest).and_then(|()| {
                stage.foresee(self);
                stage.draw(self)
            });
            stage.meter.end();
            if let Err(e) = turned {
                stage.later.push_back(Woke::Deaf(e));
                break None;
            }
        };
        stage.meter.begin();
        self.ahead = None;
        self.stage = Some(stage);
        // whoever waited goes on now, and what they do was not in the frames drawn meanwhile
        self.dirty = true;
        found
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::thread;

    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::KeyEvent;
    use ratatui::layout::Rect;
    use ratatui::{TerminalOptions, Viewport};
    use rusqlite::Connection;
    use theseus_ledger::{
        CallKey, EntryId, EntryKind, ExecutionId, Grade, Ledger, Mode, NewChange, NewExecution,
        NewRun, NewTask, Origin, PetitionId, PlankSet, Ref, RunId, TaskId, TaskStatus,
    };

    use super::*;
    use crate::app::View;
    use crate::ground::Trouble;
    use crate::screen::Place;
    use crate::sheet::Page;
    use crate::{Bridge, Live, Reply, Speaking, TuiOptions, Wake, turns};

    const LONG: Duration = Duration::from_millis(400);

    /// An engine that takes its time for each message, and breaks at one.
    #[derive(Clone, Default)]
    struct Slow {
        took: Arc<Mutex<Vec<String>>>,
        /// What the terminal got before the first message was taken, and what it has to have got
        /// by then.
        frames: Arc<Mutex<String>>,
        until: &'static str,
        /// How often it is asked closely how the ground stands before it can write again.
        full: Arc<Mutex<Option<u32>>>,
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
        fn panel(&self) -> bool {
            true
        }
        fn at_sea(&self) -> usize {
            0
        }
    }

    impl Bridge for Slow {
        fn submit(&mut self, line: &str) -> Reply {
            assert!(line != "break", "as it was told to");
            if self.full.lock().unwrap().is_some() {
                return Err("ledger: the disk is full".into());
            }
            thread::sleep(LONG);
            // on a busy machine the screen may take longer than that
            let since = Instant::now();
            let seen = |all: &str| self.until.chars().all(|c| all.contains(c));
            while !seen(&self.frames.lock().unwrap()) && since.elapsed() < LONG * 25 {
                thread::sleep(Duration::from_millis(5));
            }
            self.took.lock().unwrap().push(line.to_owned());
            Ok(format!("took {line}").into())
        }
        fn answer_petition(&mut self, _: PetitionId, _: &str) -> Reply {
            Ok("".into())
        }
        fn request_correction(&mut self, _: EntryId, _: &str) -> Reply {
            Ok("".into())
        }
        fn ground(&mut self, doubt: bool) -> Option<Trouble> {
            let mut left = self.full.lock().unwrap();
            // found out only where something was refused, and still there for a while
            let n = left.as_mut().filter(|n| doubt || **n < 3)?;
            *n = n.saturating_sub(1);
            if *n == 0 {
                *left = None;
                return None;
            }
            Some(Trouble::Full("/a".into()))
        }
        fn live(&mut self, _: Wake) -> Option<Arc<dyn Live>> {
            Some(Arc::new(self.clone()))
        }
    }

    /// A terminal that notes what it gets until the engine has taken a message.
    struct Notes(Slow);

    impl io::Write for Notes {
        fn write(&mut self, some: &[u8]) -> io::Result<usize> {
            if self.0.took.lock().unwrap().is_empty() {
                let some = String::from_utf8_lossy(some);
                self.0.frames.lock().unwrap().push_str(&some);
            }
            Ok(some.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// The bridge in `dir`, as on a terminal, and what wakes it.
    fn staged(dir: &Path, engine: &Slow) -> (Tui, Sender<Woke>) {
        let db = dir.join("ledger.sqlite");
        let l = Ledger::open(&db).unwrap();
        l.open_conversation("Talk", "world.md").unwrap();
        let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
        let mut tui = Tui::new(TuiOptions::aside(&db, world, Box::new(engine.clone()))).unwrap();
        let (told, woke) = channel();
        let notes = Notes(engine.clone());
        let screen = Screen::new(notes, false, told.clone()).unwrap();
        let fixed = TerminalOptions {
            viewport: Viewport::Fixed(Rect::new(0, 0, 100, 30)),
        };
        let terminal = Terminal::with_options(screen, fixed).unwrap();
        tui.go_aside(told.clone()).unwrap();
        let pace = Pace::new(Place::default(), None);
        tui.stage = Some(Box::new(Stage::new(terminal, woke, pace)));
        (tui, told)
    }

    /// The bridge in `dir`, run as on a terminal, while `plays` presses keys. How it looks at the
    /// end, and what went out to the terminal before the engine had taken a message.
    fn run(
        dir: &Path,
        engine: &Slow,
        plays: impl FnOnce(&Sender<Woke>) + Send + 'static,
    ) -> (String, String) {
        let (mut tui, told) = staged(dir, engine);
        let keys = thread::spawn(move || {
            plays(&told);
            // the first press may only say what quitting loses
            for _ in 0..2 {
                press(&told, KeyCode::Char('c'), KeyModifiers::CONTROL);
            }
        });
        turns(&mut tui).unwrap();
        keys.join().unwrap();
        // what the screen comes to, and not the ship on its way out
        tui.cast_off = None;
        let mut seen = Terminal::new(TestBackend::new(100, 30)).unwrap();
        seen.draw(|f| tui.render(f)).unwrap();
        let frames = engine.frames.lock().unwrap().clone();
        (seen.backend().to_string(), frames)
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
        let (dir, mut engine) = (tempfile::tempdir().unwrap(), Slow::default());
        engine.until = "~";
        let (seen, frames) = run(dir.path(), &engine, |told| {
            types(told, "one\ntw~\nthree");
        });
        assert_eq!(
            *engine.took.lock().unwrap(),
            ["one", "tw~"],
            "in their order"
        );
        assert!(
            seen.contains("took one") && seen.contains("took tw~"),
            "{seen}"
        );
        assert!(
            seen.contains("› three"),
            "what was typed meanwhile is in the box: {seen}"
        );
        assert!(frames.contains('~'), "the next is seen meanwhile");
    }

    /// A key that waits for something in the middle of its work, such as `/changes` for the
    /// ledger, has a frame drawn then. What it does afterwards has to come on the screen too.
    #[test]
    fn what_a_key_does_after_it_waited_is_drawn_without_another_key() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (mut tui, _told) = staged(dir.path(), &engine);
        tui.dirty = true;
        let waited = tui.meanwhile(Some(Instant::now() + LONG), |_| false);
        assert!(waited.is_none());
        assert!(!engine.frames.lock().unwrap().is_empty(), "it drew then");
        assert!(tui.dirty);
    }

    /// Work with `steps` steps, in the ledger of `dir`, and its run.
    fn work(dir: &Path, steps: usize) -> (TaskId, RunId) {
        let l = Ledger::open(&dir.join("ledger.sqlite")).unwrap();
        let task = NewTask {
            title: "Tidy the export".into(),
            serves: "goals/hygiene.md".into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        };
        let task = l.create_task(&task).unwrap();
        let run = l.create_run(&sails(task)).unwrap();
        for n in 0..steps {
            self::steps(dir, run, n);
        }
        (task, run)
    }

    /// A run of a crew that sets out for `task`.
    fn sails(task: TaskId) -> NewRun {
        NewRun {
            task,
            origin: Origin::Waking,
            role: "shipwright".into(),
            model: "deep".into(),
            plank_set: PlankSet::default(),
            world: None,
        }
    }

    /// The crew of `run` begins its `n`th step.
    fn steps(dir: &Path, run: RunId, n: usize) -> ExecutionId {
        let l = Ledger::open(&dir.join("ledger.sqlite")).unwrap();
        let script = NewExecution {
            run_id: None,
            code: "tidy".into(),
            origin: Origin::Waking,
            plank_set: PlankSet::default(),
            role: "shipwright".into(),
            model: None,
        };
        l.create_call_execution(run, &format!("c{n}"), &script)
            .unwrap()
    }

    /// Takes in what the threads say until `done`.
    fn hears(tui: &mut Tui, done: impl Fn(&Tui) -> bool) {
        let until = Instant::now() + LONG * 25;
        while !done(tui) {
            let news = tui.meanwhile(Some(until), |w| !w.is_key());
            tui.hear_of(news.expect("it comes in time"));
        }
    }

    #[test]
    fn the_screen_goes_on_while_a_page_is_read_and_the_next_keys_are_for_that_page() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (mut tui, told) = staged(dir.path(), &engine);
        let (task, _) = work(dir.path(), 3);
        tui.refresh();
        engine.frames.lock().unwrap().clear();
        // whoever reads pages is at another one, until what was typed is on screen
        let frames = engine.frames.clone();
        let busy = move |_: Option<&Connection>| {
            let since = Instant::now();
            while !frames.lock().unwrap().contains('~') && since.elapsed() < LONG * 25 {
                thread::sleep(Duration::from_millis(5));
            }
        };
        tui.read_aside(busy, |_, ()| {});
        types(&told, "~\n");
        tui.open_work(task);
        assert!(engine.frames.lock().unwrap().contains('~'));
        assert_eq!(tui.work_open(), Some(task));
        let next = || tui.stage.as_mut().unwrap().first();
        let keys = std::iter::from_fn(next).filter(Woke::is_key).count();
        assert_eq!(keys, 2, "they wait for the page");
    }

    #[test]
    fn a_command_that_opens_a_page_does_not_flash_the_talk() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (mut tui, _told) = staged(dir.path(), &engine);
        let (task, run) = work(dir.path(), 0);
        let step = steps(dir.path(), run, 0);
        let l = Ledger::open(&dir.path().join("ledger.sqlite")).unwrap();
        let key = CallKey {
            name: "fs.write".into(),
            args_hash: String::new(),
        };
        l.commit_intent(step, 1, &key, Grade::Safe).unwrap();
        let change = NewChange {
            path: "a.md",
            new: true,
            was: None,
            becomes: "a line",
            left_out: None,
        };
        l.record_change(step, 1, &change).unwrap();
        let ok = serde_json::json!({ "ok": null });
        l.commit_done(step, 1, &ok).unwrap();
        let talk = l.open_conversation("Talk", "world.md").unwrap();
        l.say(talk, "~~~", None).unwrap();
        tui.refresh();
        tui.go(View::Deck);
        tui.dirty = true;
        tui.meanwhile(Some(Instant::now() + LONG / 4), |_| false);
        engine.frames.lock().unwrap().clear();
        // whoever reads pages is at another one for a while
        tui.read_aside(|_| thread::sleep(LONG / 4), |_, ()| {});
        tui.console.line = Typed::new(format!("/changes {task}"));
        let enter = Event::Key(KeyEvent::from(KeyCode::Enter));
        tui.take_in(Woke::Event(enter, Instant::now())).unwrap();
        let frames = engine.frames.lock().unwrap().clone();
        assert!(!frames.contains('~'), "{frames}");
        let page = tui.sheet().map(|s| &s.page);
        assert!(matches!(page, Some(Page::Changes { .. })));
    }

    #[test]
    fn another_talks_result_waits_outside_the_draft() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (mut tui, _told) = staged(dir.path(), &engine);
        let l = Ledger::open(&dir.path().join("ledger.sqlite")).unwrap();
        let source = l.conversation().unwrap().unwrap();
        let start = |talk| {
            let task = l
                .order_task(talk, "Homepage 홈페이지 확인", "world.md", "crew")
                .unwrap();
            (task, l.create_run(&sails(task)).unwrap())
        };
        let finish = |(task, run)| {
            let report = serde_json::json!({"status":"done", "summary":"The ship is visible."});
            let stop = serde_json::json!({"reason":"concluded", "value":{"report":report}});
            l.append_session(run, &[(EntryKind::End, stop)]).unwrap();
            l.set_task_status(task, TaskStatus::Done).unwrap();
        };
        let away = start(source);
        let here = l.open_conversation("Philosophy", "world.md").unwrap();
        for _ in 0..15 {
            l.say(here, "What is our philosophy?", None).unwrap();
        }
        tui.refresh();
        tui.go(View::Chat);
        tui.console.line = Typed::new("draft".into());
        tui.chat.top = Some(2);
        let show = |tui: &mut Tui| {
            let mut seen = Terminal::new(TestBackend::new(40, 12)).unwrap();
            seen.draw(|f| tui.render(f)).unwrap();
            seen.backend().to_string()
        };
        show(&mut tui);
        let before = (tui.chat.top, tui.console.line.cursor, tui.console.prompt);
        finish(away);
        tui.refresh();
        let seen = show(&mut tui);
        assert!(seen.contains("Other talk · done · Homepage"), "{seen}");
        assert!(!seen.contains("ship is visible"));
        assert_eq!(seen.matches("Homepage").count(), 1, "{seen}");
        assert_eq!(
            before,
            (tui.chat.top, tui.console.line.cursor, tui.console.prompt)
        );
        tui.key(KeyCode::F(6).into());
        assert_eq!(tui.report_source(), Some(source));
        let seen = show(&mut tui);
        assert!(seen.contains("The ship is visible."), "{seen}");
        tui.key(KeyCode::Esc.into());
        assert_eq!(tui.console.line.text, "draft");
        assert_eq!(tui.chat.top, before.0);
        assert_eq!(l.conversation().unwrap(), Some(here));
        finish(start(here));
        tui.refresh();
        assert!(tui.results.is_empty());
        finish(start(source));
        tui.refresh();
        assert_eq!(tui.results.len(), 1);
        finish(start(source));
        tui.refresh();
        assert_eq!(tui.results.len(), 2);
        tui.key(KeyCode::F(6).into());
        assert!(show(&mut tui).contains("open original talk"));
        tui.key(KeyCode::F(7).into());
        assert_eq!(
            engine.took.lock().unwrap().last(),
            Some(&format!("/back {source}"))
        );
        assert_eq!(tui.console.line.text, "draft");
        assert_eq!(tui.results.len(), 1);
        l.reopen_conversation(source).unwrap();
        tui.refresh();
        assert!(tui.results.is_empty());
        l.reopen_conversation(here).unwrap();
        tui.refresh();
        assert!(tui.results.is_empty());
    }

    #[test]
    fn an_open_page_reads_on_and_back_beside_the_rest() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (mut tui, _told) = staged(dir.path(), &engine);
        let (task, run) = work(dir.path(), 300);
        tui.refresh();
        tui.open_work(task);
        let entries = move |tui: &Tui| tui.sessions[&task].entries.len() - 1;
        let had = entries(&tui);
        assert!(had < 300, "the newest first: {had}");
        steps(dir.path(), run, 300);
        hears(&mut tui, |tui| entries(tui) == had + 1);
        let up = KeyEvent::from(KeyCode::Home);
        while entries(&tui) < 301 {
            let had = entries(&tui);
            assert!(tui.session_key(task, up));
            hears(&mut tui, |tui| entries(tui) > had);
        }
        let places = tui.sessions[&task].entries.iter().map(|e| &e.place);
        assert!(places.is_sorted_by(|a, b| a < b), "in order, and each once");
    }

    #[test]
    fn a_result_is_not_shown_before_what_was_said_right_after_it_was_read() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (mut tui, _told) = staged(dir.path(), &engine);
        let (task, run) = work(dir.path(), 3);
        let l = Ledger::open(&dir.path().join("ledger.sqlite")).unwrap();
        let report = serde_json::json!({ "status": "done", "summary": "All sorted" });
        let stop = serde_json::json!({ "reason": "concluded", "value": { "report": report } });
        l.append_session(run, &[(EntryKind::End, stop)]).unwrap();
        l.set_task_status(task, TaskStatus::Done).unwrap();
        thread::sleep(Duration::from_millis(3));
        let talk = l.conversation().unwrap().unwrap();
        for _ in 0..130 {
            l.say(talk, "And now?", Some(Ref::Task(task))).unwrap();
        }
        tui.refresh();
        tui.open_work(task);
        let result = move |tui: &Tui| {
            let mut entries = tui.sessions[&task].entries.iter();
            entries.position(|e| matches!(e.what, crate::session::What::Ended))
        };
        assert!(tui.sessions[&task].older && result(&tui).is_none());
        tui.session_key(task, KeyEvent::from(KeyCode::Home));
        hears(&mut tui, |tui| !tui.sessions[&task].older);
        let after = tui.sessions[&task].entries.len() - 1 - result(&tui).unwrap();
        assert_eq!(after, 130);
    }

    /// What a crew hears and says is on its page only: nothing else of the ledger changes.
    #[test]
    fn an_open_page_shows_what_its_crew_hears_and_says_as_it_comes() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (mut tui, _told) = staged(dir.path(), &engine);
        let l = Ledger::open(&dir.path().join("ledger.sqlite")).unwrap();
        let talk = l.conversation().unwrap().unwrap();
        let task = l.order_task(talk, "Tidy the export", "goals/hygiene.md", "crew");
        let task = task.unwrap();
        let run = l.create_run(&sails(task)).unwrap();
        tui.refresh();
        tui.go(View::Deck);
        tui.open_work(task);
        tui.key(KeyCode::End.into());
        let shows = |tui: &mut Tui, words: &str| {
            let until = Instant::now() + LONG * 25;
            loop {
                let mut seen = Terminal::new(TestBackend::new(100, 30)).unwrap();
                seen.draw(|f| tui.render(f)).unwrap();
                let seen = seen.backend().to_string();
                if seen.contains(words) {
                    return;
                }
                let news = tui.meanwhile(Some(until), |w| !w.is_key());
                tui.hear_of(news.unwrap_or_else(|| panic!("no {words:?} in {seen}")));
            }
        };
        let said = |role: &str, text: &str| {
            let text = serde_json::json!([{ "type": "text", "text": text }]);
            serde_json::json!({ "role": role, "content": text })
        };
        shows(&mut tui, "To the crew of");
        l.say_to(task, "keep the old names", &[]).unwrap();
        shows(&mut tui, "keep the old names");
        shows(&mut tui, "sent · it hears this");
        let heard = l.append_session_heard(run, &[], None, |_| said("user", "keep them"));
        assert!(heard.unwrap().is_some());
        shows(&mut tui, "│  heard");
        let answer = said("assistant", "I keep them.");
        l.append_session(run, &[(EntryKind::Message, answer)])
            .unwrap();
        shows(&mut tui, "I keep them.");
        l.stop_task(task).unwrap();
        shows(&mut tui, "To Theseus, about");
    }

    #[test]
    fn a_page_opens_after_the_thread_that_reads_them_broke() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (mut tui, _told) = staged(dir.path(), &engine);
        let (task, run) = work(dir.path(), 3);
        tui.refresh();
        tui.open_work(task);
        let read: Option<()> = tui.read_now(|_| panic!("as it was told to"));
        assert!(read.is_none());
        hears(&mut tui, |tui| tui.pages.is_none());
        steps(dir.path(), run, 3);
        hears(&mut tui, |tui| tui.sessions[&task].entries.len() == 5);
        tui.sheet_key(KeyEvent::from(KeyCode::Esc));
        assert_eq!(tui.work_open(), None);
        tui.open_work(task);
        assert_eq!(tui.work_open(), Some(task));
    }

    #[test]
    fn what_is_typed_while_a_message_goes_out_is_seen_at_once() {
        let (dir, mut engine) = (tempfile::tempdir().unwrap(), Slow::default());
        engine.until = "~#";
        let (seen, frames) = run(dir.path(), &engine, |told| types(told, "one\n~#"));
        assert!(frames.contains('~') && frames.contains('#'), "{frames}");
        assert!(seen.contains("› ~#"), "{seen}");
        assert_eq!(*engine.took.lock().unwrap(), ["one"]);
    }

    #[test]
    fn the_bridge_ends_when_the_system_asks_it_to() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (seen, _) = run(dir.path(), &engine, |told| {
            types(told, "ab");
            told.send(Woke::End).unwrap();
            let _ = told.send(Woke::Event(Event::Paste("cd".into()), Instant::now()));
        });
        assert!(seen.contains("› ab") && !seen.contains("abcd"), "{seen}");
    }

    #[test]
    fn an_engine_that_breaks_is_said_and_the_words_stay() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        let (seen, _) = run(dir.path(), &engine, |told| types(told, "break\n"));
        assert!(seen.contains("broke. Open Theseus again"), "{seen}");
        assert!(seen.contains("› break"), "{seen}");
    }

    #[test]
    fn words_wait_for_a_ground_that_only_the_engines_thread_can_see() {
        let (dir, engine) = (tempfile::tempdir().unwrap(), Slow::default());
        *engine.full.lock().unwrap() = Some(3);
        let took = engine.took.clone();
        let (seen, _) = run(dir.path(), &engine, move |told| {
            types(told, "one\n");
            let since = Instant::now();
            while took.lock().unwrap().is_empty() && since.elapsed() < LONG * 25 {
                thread::sleep(Duration::from_millis(5));
            }
        });
        assert_eq!(*engine.took.lock().unwrap(), ["one"], "{seen}");
        assert!(!seen.contains("ledger:"), "{seen}");
    }

    #[test]
    fn a_window_made_smaller_while_the_ship_sails_off_is_drawn() {
        let dir = tempfile::tempdir().unwrap();
        let world = concat!(env!("CARGO_MANIFEST_DIR"), "/../../world");
        let engine = Box::new(Slow::default());
        let mut tui = Tui::new(TuiOptions::new(dir.path().join("l"), world, engine)).unwrap();
        tui.refresh();
        for (w, h) in [(144, 29), (60, 12), (1, 1)] {
            tui.cast_off = None;
            tui.console.asides.clear();
            let mut large = Terminal::new(TestBackend::new(131, 90)).unwrap();
            large.draw(|f| tui.render(f)).unwrap();
            tui.cast_off = Some(Instant::now());
            tui.aside(crate::app::Speaker::You, "hello".into());
            let mut small = Terminal::new(TestBackend::new(w, h)).unwrap();
            small.draw(|f| tui.render(f)).unwrap();
        }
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
