//! What the system and the shell tell the bridge: to end, to stand still, or that it goes on.
//! Either way the terminal is as it should be: the shell has its own back, and the bridge draws
//! the whole screen anew.

use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;

use ratatui::crossterm::cursor::Show;
use ratatui::crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, KeyCode, KeyEvent, KeyModifiers,
};
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::crossterm::{execute, queue};
use rustix::process::{Pid, Signal, getpgid, getppid, getsid, kill_current_process_group};
use signal_hook::consts::{SIGCONT, SIGINT, SIGTERM, SIGTSTP};
use signal_hook::flag::register_conditional_default;
use signal_hook::iterator::{Handle, Signals};

use crate::app::Tui;
use crate::woke::{Woke, worker};

/// The thread that hears signals.
pub(crate) const SIGNALS: &str = "signals";

/// SIGTSTP stops this process, as it does any other: while no bridge has the terminal, and when
/// the bridge has given it back. Else it is heard, for the shell must get its screen first.
fn stops_now() -> io::Result<&'static AtomicBool> {
    static STOPS: OnceLock<Arc<AtomicBool>> = OnceLock::new();
    if STOPS.get().is_none() {
        let stops = Arc::new(AtomicBool::new(true));
        // before the thread that hears it is told of it, which takes the word back
        register_conditional_default(SIGTSTP, stops.clone())?;
        let _ = STOPS.set(stops);
    }
    Ok(STOPS.get().expect("set above"))
}

/// Hears signals on a thread of its own, until it is dropped.
pub(crate) struct Heeds {
    handle: Handle,
    thread: Option<JoinHandle<()>>,
}

impl Heeds {
    pub fn new(told: Sender<Woke>) -> io::Result<Heeds> {
        let stops = stops_now()?;
        stops.store(false, SeqCst);
        let mut signals = Signals::new([SIGTERM, SIGINT, SIGTSTP, SIGCONT])?;
        let handle = signals.handle();
        let to = told.clone();
        let hear = move || {
            for signal in signals.forever() {
                let heard = match signal {
                    SIGCONT => Woke::Back,
                    // the bridge asked for this one, and it has stood still
                    SIGTSTP if stops.swap(false, SeqCst) => continue,
                    SIGTSTP => Woke::Stop,
                    _ => Woke::End,
                };
                if to.send(heard).is_err() {
                    return;
                }
            }
        };
        Ok(Heeds {
            handle,
            thread: Some(worker(SIGNALS, told, hear)?),
        })
    }
}

impl Drop for Heeds {
    fn drop(&mut self) {
        self.handle.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if let Ok(stops) = stops_now() {
            stops.store(true, SeqCst);
        }
    }
}

/// `Ctrl+Z`, which a terminal without raw mode turns into a signal.
pub(crate) fn stops(k: &KeyEvent) -> bool {
    k.code == KeyCode::Char('z') && k.modifiers == KeyModifiers::CONTROL
}

/// Somebody can bring this process back after it stopped: a shell with jobs. Without one the
/// window would stand still for good.
fn shell_waits() -> bool {
    let parent = getppid();
    let session = |of: Option<Pid>| getsid(of).ok();
    parent.is_some() && session(parent) == session(None) && getpgid(parent).is_ok()
}

impl Tui {
    /// Stops the bridge and all that works in it, as the shell does with any program, until the
    /// shell brings it back.
    pub(crate) fn steps_aside(&mut self) -> io::Result<()> {
        if !shell_waits() {
            let why = "there is no shell here to go back to · Ctrl+C quits";
            self.notice = Some((why.into(), false));
            self.touch();
            return Ok(());
        }
        let Some(stage) = &mut self.stage else {
            return Ok(());
        };
        stage.settle()?;
        let mut out = io::stdout();
        execute!(out, DisableBracketedPaste, LeaveAlternateScreen, Show)?;
        disable_raw_mode()?;
        writeln!(
            out,
            "Theseus stands still, and so does all it was doing. `fg` goes on."
        )?;
        stops_now()?.store(true, SeqCst);
        kill_current_process_group(Signal::TSTP)?;
        // the shell brought it back, or nobody could stop it
        self.comes_back()
    }

    /// Takes the terminal again, whatever others did with it, and draws all of it.
    pub(crate) fn comes_back(&mut self) -> io::Result<()> {
        // crossterm believes that raw mode is still on
        disable_raw_mode()?;
        enable_raw_mode()?;
        if let Some(stage) = &mut self.stage {
            let mut takes = Vec::new();
            queue!(takes, EnterAlternateScreen, EnableBracketedPaste)?;
            stage.anew(takes)?;
        }
        self.touch();
        Ok(())
    }
}
