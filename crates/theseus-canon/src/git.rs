//! Running git for the Canon. A commit runs what the user's repository says: hooks that may test
//! for minutes, signing that may want a passphrase. Theseus may have its screen on the terminal,
//! so git gets a session without one: whatever would ask there fails and says so. And it gets a
//! time limit, so nothing waits for ever.

use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::Error;

/// How long a commit may take: its hooks may run the project's tests.
pub(crate) const COMMIT: Duration = Duration::from_secs(600);
/// How long anything else may take.
const LIMIT: Duration = Duration::from_secs(60);
/// How long git has to put its locks away when it is told to end, and how long to read on when
/// something it left behind holds its output open.
const GRACE: Duration = Duration::from_secs(2);
/// Most of what git said that is told on, in characters from its end.
const SAID: usize = 400;

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String, Error> {
    git_within(dir, args, LIMIT)
}

/// Runs git in `dir` for at most `limit`. What it had started by then is ended too.
pub(crate) fn git_within(dir: &Path, args: &[&str], limit: Duration) -> Result<String, Error> {
    let mut child = spawn(dir, args)?;
    let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let until = Instant::now() + limit;
    let mut pause = Duration::from_millis(1);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= until {
            end(&mut child);
            break None;
        }
        thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    };
    let what = args.first().copied().unwrap_or_default();
    let err = err.text();
    match status {
        Some(status) if status.success() => Ok(out.text()),
        Some(_) => Err(failed(what, &err)),
        None => Err(Error::Slow(what.to_owned(), took(limit))),
    }
}

fn command(program: &str, dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    if program != "git" {
        command.arg("git");
    }
    command
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        // gpg tells its agent where to ask for a passphrase; here there is no such place
        .env("GPG_TTY", "/dev/null")
        // the messages are read below
        .env("LANGUAGE", "en")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// In a session of its own, which has no terminal: `/dev/tty` cannot be opened there. Where there
/// is no `setsid`, in a process group of its own, which may write to the terminal and not read it.
#[cfg(unix)]
fn spawn(dir: &Path, args: &[&str]) -> Result<Child, Error> {
    use std::os::unix::process::CommandExt;
    match command("setsid", dir, args).spawn() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        spawned => return Ok(spawned?),
    }
    Ok(command("git", dir, args).process_group(0).spawn()?)
}

#[cfg(not(unix))]
fn spawn(dir: &Path, args: &[&str]) -> Result<Child, Error> {
    Ok(command("git", dir, args).spawn()?)
}

/// Asks git and what it started to end, so that it removes its lock files, then makes them.
fn end(child: &mut Child) {
    #[cfg(unix)]
    {
        let group = format!("-{}", child.id());
        let signal = |name: &str| {
            let _ = Command::new("kill")
                .args([name, "--", &group])
                .stderr(Stdio::null())
                .status();
        };
        signal("-TERM");
        let until = Instant::now() + GRACE;
        while matches!(child.try_wait(), Ok(None)) && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        signal("-KILL");
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// What one of git's pipes said so far.
struct Said {
    bytes: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
}

fn drain(pipe: Option<impl Read + Send + 'static>) -> Said {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let into = bytes.clone();
    let reader = thread::spawn(move || {
        let Some(mut pipe) = pipe else { return };
        let mut some = [0; 8192];
        while let Ok(n @ 1..) = pipe.read(&mut some) {
            let mut into = into.lock().unwrap_or_else(PoisonError::into_inner);
            into.extend_from_slice(&some[..n]);
        }
    });
    Said { bytes, reader }
}

impl Said {
    /// All of it. A process that a hook left running may keep the pipe open; it is not waited for.
    fn text(self) -> String {
        let until = Instant::now() + GRACE;
        while !self.reader.is_finished() && Instant::now() < until {
            thread::sleep(Duration::from_millis(1));
        }
        let bytes = self.bytes.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

fn failed(what: &str, said: &str) -> Error {
    let has = |words: &str| said.contains(words);
    let signing = has("failed to sign") || has("signing failed");
    if signing || (has("passphrase") && has("failed to write commit object")) {
        Error::Unsigned(short(said))
    } else if what == "commit" && has("/dev/tty") {
        Error::Terminal(short(said))
    } else {
        Error::Git(format!("{what}: {}", short(said)))
    }
}

/// The end of what git and its hooks said, on one line.
fn short(said: &str) -> String {
    let lines: Vec<&str> = (said.lines().map(str::trim))
        .filter(|l| !l.is_empty())
        .collect();
    let said = lines.join(" · ");
    match said.char_indices().rev().nth(SAID) {
        Some((at, _)) => format!("…{}", &said[at..]),
        None => said,
    }
}

fn took(limit: Duration) -> String {
    match limit.as_secs() {
        s if s >= 120 => format!("{} minutes", s / 60),
        1 => "1 second".into(),
        s => format!("{s} seconds"),
    }
}
