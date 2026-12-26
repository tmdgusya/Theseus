//! The bridge on a terminal whose window changes. A terminal may cut off, or move, what stood in a
//! window that was made smaller, so all of the screen is drawn again, also when the window is as
//! large as before by the time the bridge looks.
#![cfg(target_os = "linux")]

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::fd::OwnedFd;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Winsize, tcsetwinsize};

const LARGE: (u16, u16) = (156, 40);
const SMALL: (u16, u16) = (100, 30);

/// A terminal that answers nothing it is asked, and what the bridge wrote to it.
struct Window {
    pty: OwnedFd,
    wrote: Arc<Mutex<Vec<u8>>>,
    bridge: Child,
    _dir: tempfile::TempDir,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.bridge.kill();
        let _ = self.bridge.wait();
    }
}

impl Window {
    fn open() -> Window {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        for folder in ["home", "project"] {
            std::fs::create_dir(at.join(folder)).unwrap();
        }
        let pty = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&pty).unwrap();
        unlockpt(&pty).unwrap();
        let name = ptsname(&pty, Vec::new()).unwrap().into_string().unwrap();
        let side = || OpenOptions::new().read(true).write(true).open(&name);
        let (stdin, stdout) = (side().unwrap(), side().unwrap());
        // it opens in a window of this size
        size(&pty, LARGE);
        let mut bridge = Command::new("setsid");
        bridge
            .args(["--ctty", env!("CARGO_BIN_EXE_theseus"), "tui"])
            .arg("--no-splash")
            .current_dir(at.join("project"))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", at.join("home"))
            .env("THESEUS_HOME", at.join("ship"))
            .env("LANG", "C.UTF-8")
            .env("TERM", "xterm-256color")
            .stdin(stdin)
            .stdout(stdout)
            .stderr(File::create(at.join("stderr")).unwrap());
        let child = bridge.spawn().unwrap();
        // the terminal's end stays open only as long as the bridge has it
        drop(bridge);
        let wrote = Arc::new(Mutex::new(Vec::new()));
        let (mut from, to) = (File::from(pty.try_clone().unwrap()), wrote.clone());
        thread::spawn(move || {
            let mut some = [0; 1 << 14];
            while let Ok(n @ 1..) = from.read(&mut some) {
                to.lock().unwrap().extend(&some[..n]);
            }
        });
        Window {
            pty,
            wrote,
            bridge: child,
            _dir: dir,
        }
    }

    fn wrote(&self) -> usize {
        self.wrote.lock().unwrap().len()
    }

    /// Whether all of a screen was written after the first `from` bytes, within `most`: the frame
    /// of the box stands in every one, and is drawn once.
    fn draws_all(&self, from: usize, most: Duration) -> bool {
        let until = Instant::now() + most;
        while Instant::now() < until {
            let wrote = String::from_utf8_lossy(&self.wrote.lock().unwrap()[from..]).into_owned();
            if wrote.contains("Talk to Theseus") && wrote.contains("quit") {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }
}

fn size(pty: impl std::os::fd::AsFd, (cols, rows): (u16, u16)) {
    let size = Winsize {
        ws_col: cols,
        ws_row: rows,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    tcsetwinsize(pty, size).unwrap();
}

#[test]
fn a_window_that_is_made_smaller_and_as_large_again_is_drawn_anew() {
    let window = Window::open();
    assert!(window.draws_all(0, Duration::from_secs(20)), "it opens");

    // the bridge waits for what the terminal can do, and hears of nothing else meanwhile
    let from = window.wrote();
    size(&window.pty, SMALL);
    thread::sleep(Duration::from_millis(100));
    size(&window.pty, LARGE);
    assert!(
        window.draws_all(from, Duration::from_secs(20)),
        "while it opens"
    );

    // and now it does, but the window is as large as ever when it looks
    thread::sleep(Duration::from_secs(1));
    let from = window.wrote();
    size(&window.pty, SMALL);
    size(&window.pty, LARGE);
    assert!(
        window.draws_all(from, Duration::from_secs(20)),
        "once it is open"
    );
}
