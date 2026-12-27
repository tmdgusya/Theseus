//! What each turn of the bridge took, for `examples/smooth.rs`. When `THESEUS_FRAMES` names a
//! file, every turn of the loop that drew something or took a key writes a line there. Times are
//! nanoseconds on the clock every process of this machine shares, so that whoever pressed the keys
//! can tell how long each one took to reach the screen.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;

use rustix::time::{ClockId, clock_gettime};

use crate::screen::Sent;

fn read(clock: ClockId) -> u64 {
    let t = clock_gettime(clock);
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

/// Now, in nanoseconds.
pub(crate) fn now() -> u64 {
    read(ClockId::Monotonic)
}

/// The columns of the file.
const COLUMNS: &str = "begin end cpu keys handle refresh layout diff write bytes shown said light";

/// One turn of the loop, from the moment that something woke it until it waits again.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Turn {
    begin: u64,
    end: u64,
    /// What this thread worked meanwhile, which other programs do not lengthen.
    cpu: u64,
    /// Keys and pastes taken.
    pub keys: u32,
    pub handle: u64,
    pub refresh: u64,
    pub layout: u64,
    pub diff: u64,
    /// What the terminal took to read the frame, on the thread that writes it.
    pub write: u64,
    pub bytes: u64,
    /// When the frame was with the terminal, or was found to be there already. 0: none was drawn.
    pub shown: u64,
    /// How many bytes of the answer that is being given are in the frame, if its end is in view.
    pub said: u64,
    /// Nothing but the light over the names of work moved in the frame.
    pub light: bool,
    /// The frame is on its way.
    pub sent: bool,
}

/// Does nothing unless it was asked for.
pub(crate) struct Meter {
    to: Option<File>,
    pub turn: Turn,
    lap: u64,
    /// Turns whose frame is on its way, and those after them.
    waits: VecDeque<Turn>,
}

impl Meter {
    pub fn new() -> Meter {
        let to = std::env::var_os("THESEUS_FRAMES").and_then(|path| File::create(path).ok());
        let mut meter = Meter {
            to,
            turn: Turn::default(),
            lap: 0,
            waits: VecDeque::new(),
        };
        if let Some(to) = &mut meter.to {
            let _ = writeln!(to, "{COLUMNS}");
        }
        meter
    }

    /// The loop is awake.
    pub fn begin(&mut self) {
        if self.to.is_some() {
            self.lap = now();
            self.turn = Turn {
                begin: self.lap,
                cpu: read(ClockId::ThreadCPUTime),
                ..Turn::default()
            };
        }
    }

    /// The time since the last lap.
    pub fn lap(&mut self) -> u64 {
        if self.to.is_none() {
            return 0;
        }
        let now = now();
        now - std::mem::replace(&mut self.lap, now)
    }

    /// What took the time since the last lap: keys, or what came from elsewhere.
    pub fn lap_of(&mut self, keys: bool) {
        let lap = self.lap();
        match keys {
            true => self.turn.handle += lap,
            false => self.turn.refresh += lap,
        }
    }

    /// The terminal has the first frame that was on its way.
    pub fn sent(&mut self, sent: &Sent) {
        if let Some(turn) = self.waits.iter_mut().find(|t| t.sent) {
            turn.sent = false;
            turn.bytes = sent.bytes as u64;
            turn.write = sent.took.as_nanos() as u64;
            turn.shown = sent.at;
        }
        self.write();
    }

    /// The loop goes to sleep.
    pub fn end(&mut self) {
        if self.to.is_none() {
            return;
        }
        let mut turn = self.turn;
        turn.end = now();
        turn.cpu = read(ClockId::ThreadCPUTime) - turn.cpu;
        // a turn that found nothing to do is told of only if it took long
        if turn.keys > 0 || turn.sent || turn.shown > 0 || turn.end - turn.begin > 500_000 {
            self.waits.push_back(turn);
        }
        self.write();
    }

    fn write(&mut self) {
        let Some(to) = &mut self.to else {
            return;
        };
        while let Some(t) = self.waits.pop_front_if(|t| !t.sent) {
            let line = format!(
                "{} {} {} {} {} {} {} {} {} {} {} {} {}\n",
                t.begin,
                t.end,
                t.cpu,
                t.keys,
                t.handle,
                t.refresh,
                t.layout,
                t.diff,
                t.write,
                t.bytes,
                t.shown,
                t.said,
                u8::from(t.light)
            );
            let _ = to.write_all(line.as_bytes());
        }
    }
}
