//! What reaches the terminal. A frame is drawn in memory and compared with the one on screen. What
//! changed goes out in one piece, so that nothing tears; a frame that changed nothing is not sent.
//! A thread of its own writes it: a terminal that is slow to take a frame holds up the next frame,
//! and never a key.

use std::io::{self, Write};
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ratatui::backend::{Backend, ClearType, CrosstermBackend, WindowSize};
use ratatui::buffer::Cell;
use ratatui::crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};
use ratatui::layout::{Position, Size};

use crate::meter;
use crate::woke::{Woke, worker};

/// The thread that writes frames. Without it the bridge cannot go on.
pub(crate) const SCREEN: &str = "screen";

/// The longest a frame waits for its turn, on the slowest of terminals.
pub(crate) const SLOWEST: Duration = Duration::from_millis(250);

/// The terminal as ratatui sees it.
pub(crate) struct Screen {
    /// What there is to send of the frame being drawn.
    frame: Vec<u8>,
    /// Cells were drawn in it, which leaves the cursor somewhere.
    drew: bool,
    /// Where the cursor is on screen, `Some(None)` while it is hidden. `None`: nobody knows.
    cursor: Option<Option<Position>>,
    /// A frame is shown when it is whole, on terminals that can. tmux takes what is for the
    /// terminal behind it apart from what it draws itself, and would hold back all but a picture.
    whole: bool,
    /// The thread that writes, and what it is given.
    to: Option<Sender<Vec<u8>>>,
    writer: JoinHandle<()>,
    /// Frames sent that the terminal has not taken yet.
    pub waits: usize,
}

impl Screen {
    /// `told` hears of every frame once the terminal has it.
    pub fn new(
        mut out: impl Write + Send + 'static,
        whole: bool,
        told: Sender<Woke>,
    ) -> io::Result<Screen> {
        let (to, frames) = channel::<Vec<u8>>();
        let writer = worker(SCREEN, told.clone(), move || {
            while let Ok(frame) = frames.recv() {
                let from = Instant::now();
                let sent = out.write_all(&frame).and_then(|()| out.flush());
                let sent = sent.map(|()| Sent {
                    bytes: frame.len(),
                    took: from.elapsed(),
                    at: meter::now(),
                });
                if told.send(Woke::Sent(sent)).is_err() {
                    return;
                }
            }
        })?;
        Ok(Screen {
            frame: Vec::new(),
            drew: false,
            cursor: None,
            whole,
            to: Some(to),
            writer,
            waits: 0,
        })
    }

    /// Begins the next frame with `takes`: others wrote to the terminal meanwhile.
    pub fn anew(&mut self, takes: Vec<u8>) {
        self.frame = takes;
        self.cursor = None;
    }

    fn out(&mut self) -> CrosstermBackend<&mut Vec<u8>> {
        CrosstermBackend::new(&mut self.frame)
    }
}

/// A frame that the terminal has taken.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sent {
    pub bytes: usize,
    pub took: Duration,
    /// On the clock of `meter.rs`.
    pub at: u64,
}

impl Backend for Screen {
    type Error = io::Error;

    fn draw<'a, I>(&mut self, cells: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        let mut cells = cells.peekable();
        // without this an empty frame would still set the colours back
        if cells.peek().is_none() {
            return Ok(());
        }
        self.drew = true;
        self.out().draw(cells)
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        if self.cursor.replace(None) == Some(None) {
            return Ok(());
        }
        self.out().hide_cursor()
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        if matches!(self.cursor, Some(Some(_))) {
            return Ok(());
        }
        self.cursor = None;
        self.out().show_cursor()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, at: P) -> io::Result<()> {
        let at = at.into();
        if self.cursor.replace(Some(at)) == Some(Some(at)) && !self.drew {
            return Ok(());
        }
        self.out().set_cursor_position(at)
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        self.out().get_cursor_position()
    }

    fn clear(&mut self) -> io::Result<()> {
        self.clear_region(ClearType::All)
    }

    fn clear_region(&mut self, what: ClearType) -> io::Result<()> {
        self.out().clear_region(what)
    }

    fn size(&self) -> io::Result<Size> {
        CrosstermBackend::new(io::empty()).size()
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        self.out().window_size()
    }

    /// The frame is drawn: sends what changed, if anything did.
    fn flush(&mut self) -> io::Result<()> {
        self.drew = false;
        if self.frame.is_empty() {
            return Ok(());
        }
        let mut frame = std::mem::take(&mut self.frame);
        if self.whole {
            let mut all = Vec::with_capacity(frame.len() + 16);
            ratatui::crossterm::queue!(all, BeginSynchronizedUpdate)?;
            all.append(&mut frame);
            ratatui::crossterm::queue!(all, EndSynchronizedUpdate)?;
            frame = all;
        }
        self.waits += 1;
        let gone = || io::Error::other("nothing writes to the terminal any more");
        let to = self.to.as_ref().ok_or_else(gone)?;
        to.send(frame).map_err(|_| gone())
    }
}

impl Drop for Screen {
    /// The terminal has all that was sent before anyone else writes to it. One that takes nothing
    /// is not waited for.
    fn drop(&mut self) {
        const MOST: Duration = Duration::from_millis(500);
        let _ = self.flush();
        self.to = None;
        let since = Instant::now();
        while !self.writer.is_finished() && since.elapsed() < MOST {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// How often frames may follow each other.
pub(crate) struct Pace {
    /// Between two frames of something that moves, on this terminal at its best.
    least: Duration,
    last: Option<Instant>,
    /// What a frame costs here, and what the terminal takes to read one, on average.
    cost: Duration,
    reads: Duration,
    /// Nobody seems to look at what moves.
    pub alone: bool,
}

/// Between two frames when nobody seems to look.
const ALONE: Duration = Duration::from_millis(100);

/// Where the bridge runs, as far as it matters for how often it draws.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Place {
    pub remote: bool,
    pub tmux: bool,
    pub battery: bool,
}

impl Place {
    pub fn here() -> Place {
        let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
        Place {
            remote: set("SSH_CONNECTION") || set("SSH_TTY"),
            tmux: set("TMUX") || set("STY"),
            battery: on_battery(),
        }
    }

    /// Frames a second for what moves. Displays that show more than 120 are common, but only a
    /// terminal that answers at once is sure to keep up with them.
    fn rate(self, answered: Option<Duration>) -> u32 {
        const AT_ONCE: Duration = Duration::from_millis(5);
        match self {
            Place { remote: true, .. } => 30,
            // tmux gathers what it is told and draws it when it sees fit
            Place { tmux: true, .. } | Place { battery: true, .. } => 60,
            _ if answered.is_some_and(|d| d < AT_ONCE) => 240,
            _ => 120,
        }
    }
}

/// The computer runs down its battery. `false` where nobody can tell.
fn on_battery() -> bool {
    let supplies = std::fs::read_dir("/sys/class/power_supply");
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    supplies.is_ok_and(|all| {
        all.flatten().any(|s| {
            // a mouse has a battery too
            read(s.path().join("type")).trim() == "Battery"
                && read(s.path().join("scope")).trim() != "Device"
                && read(s.path().join("status")).trim() == "Discharging"
        })
    })
}

impl Pace {
    /// `answered`: how long the terminal took to answer the first question, if it did.
    pub fn new(place: Place, answered: Option<Duration>) -> Pace {
        Pace {
            least: Duration::from_secs(1) / place.rate(answered),
            last: None,
            cost: Duration::ZERO,
            reads: Duration::ZERO,
            alone: false,
        }
    }

    /// Between two frames of something that moves: the terminal has time to spare, and most of a
    /// core stays free for the work itself.
    pub fn between(&self) -> Duration {
        let least = if self.alone { ALONE } else { self.least };
        (least.max(self.cost * 4).max(self.reads * 2)).min(SLOWEST)
    }

    /// How long the next frame has to wait. One that shows a key waits only as long as nobody can
    /// tell from none.
    pub fn wait(&self, key: bool) -> Duration {
        let between = match key {
            true => self.between().min(Duration::from_millis(4)),
            false => self.between(),
        };
        self.last.map_or(Duration::ZERO, |last| {
            between.saturating_sub(last.elapsed())
        })
    }

    /// A frame was drawn, which took `cost`.
    pub fn drew(&mut self, at: Instant, cost: Duration) {
        self.last = Some(at);
        self.cost = (self.cost * 7 + cost) / 8;
    }

    /// The terminal took `took` to read a frame.
    pub fn read(&mut self, took: Duration) {
        self.reads = (self.reads * 7 + took) / 8;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use ratatui::layout::Rect;
    use ratatui::{Terminal, TerminalOptions, Viewport};

    use super::*;

    /// A terminal that keeps what it is sent.
    #[derive(Clone, Default)]
    struct Kept(Arc<Mutex<Vec<u8>>>);

    impl Write for Kept {
        fn write(&mut self, some: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend(some);
            Ok(some.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_frame_goes_out_whole_and_one_that_changes_nothing_does_not() {
        let (told, hears) = channel();
        let out = Kept::default();
        let screen = Screen::new(out.clone(), true, told).unwrap();
        let fixed = TerminalOptions {
            viewport: Viewport::Fixed(Rect::new(0, 0, 40, 5)),
        };
        let mut terminal = Terminal::with_options(screen, fixed).unwrap();
        let mut draw = |text: &str| {
            let from = out.0.lock().unwrap().len();
            terminal
                .draw(|f| {
                    f.render_widget(text, f.area());
                    f.set_cursor_position((3, 0));
                })
                .unwrap();
            if std::mem::take(&mut terminal.backend_mut().waits) == 0 {
                return None;
            }
            assert!(matches!(hears.recv().unwrap(), Woke::Sent(Ok(_))));
            Some(String::from_utf8(out.0.lock().unwrap()[from..].to_vec()).unwrap())
        };
        let first = draw("one").expect("the first frame");
        assert!(
            first.starts_with("\x1b[?2026h") && first.ends_with("\x1b[?2026l"),
            "{first:?}"
        );
        assert!(first.contains("one"));
        assert_eq!(draw("one"), None, "nothing is written for nothing");
        let next = draw("ore").expect("a letter is another");
        assert!(
            next.contains('r') && next.len() < 100,
            "only what changed: {next:?}"
        );
        assert_eq!(draw("ore"), None);
    }

    #[test]
    fn frames_come_as_often_as_the_terminal_takes_them() {
        let ms = Duration::from_millis;
        let at_once = Some(Duration::from_micros(400));
        let here = Place::default();
        assert_eq!(
            Pace::new(here, at_once).between(),
            Duration::from_secs(1) / 240
        );
        assert_eq!(
            Pace::new(here, None).between(),
            Duration::from_secs(1) / 120
        );
        let remote = Place {
            remote: true,
            tmux: true,
            ..here
        };
        assert_eq!(
            Pace::new(remote, at_once).between(),
            Duration::from_secs(1) / 30
        );

        let mut pace = Pace::new(here, at_once);
        for _ in 0..50 {
            pace.read(ms(40));
        }
        assert!(pace.between() > ms(70), "one that reads slowly gets fewer");
        pace.drew(Instant::now(), ms(1));
        assert!(
            pace.wait(true) <= ms(4),
            "a key is shown at once all the same"
        );
        for _ in 0..50 {
            pace.read(Duration::ZERO);
        }
        assert!(pace.between() < ms(9), "and more again when it keeps up");
        pace.alone = true;
        assert_eq!(pace.between(), ms(100), "nobody looks");
        assert!(pace.wait(true) <= ms(4), "a key brings them back");
    }
}
