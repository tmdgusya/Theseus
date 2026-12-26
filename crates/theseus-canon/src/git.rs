//! Running git for the Canon. A commit runs what the user's repository says: hooks that may test
//! for minutes, signing that may want a passphrase. Theseus may have its screen on the terminal,
//! so git gets a session without one: whatever would ask there fails and says so. And it gets a
//! time limit, so nothing waits for ever.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use theseus_ledger::files;
use theseus_shield::Shield;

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

/// The World at `root` has a repository of its own: Theseus made one, for the project had none.
pub fn own_repository(root: &Path) -> bool {
    root.join(".git").exists()
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String, Error> {
    git_within(dir, args, LIMIT)
}

/// Runs git in `dir` for at most `limit`. What it had started by then is ended too.
pub(crate) fn git_within(dir: &Path, args: &[&str], limit: Duration) -> Result<String, Error> {
    let (mut child, behind) = spawn(dir, args)?;
    let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let until = Instant::now() + limit;
    let mut pause = Duration::from_millis(1);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= until {
            end(&mut child, behind);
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

fn command(mut git: Command, dir: &Path, args: &[&str]) -> Command {
    git.arg("-C")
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
    git
}

/// In a session of its own, which has no terminal: `/dev/tty` cannot be opened there. Where there
/// is no `setsid`, in a process group of its own, which may write to the terminal and not read it.
/// Tells whether it is behind the shield: a crew may have written the hooks it runs.
fn spawn(dir: &Path, args: &[&str]) -> Result<(Child, bool), Error> {
    if let Some(git) = Shield::ours().behind("git", Path::new(".")) {
        return Ok((command(git, dir, args).spawn()?, true));
    }
    let git = || command(Command::new("git"), dir, args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let mut away = Command::new("setsid");
        away.arg("git");
        match command(away, dir, args).spawn() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            spawned => return Ok((spawned?, false)),
        }
        Ok((git().process_group(0).spawn()?, false))
    }
    #[cfg(not(unix))]
    Ok((git().spawn()?, false))
}

/// Asks git and what it started to end, so that it removes its lock files, then makes them.
fn end(child: &mut Child, behind: bool) {
    if behind {
        theseus_shield::ask(child);
        let until = Instant::now() + GRACE;
        // the process this one knows ends at once, and git behind the shield after it
        while !theseus_shield::over(child) && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        theseus_shield::kill(child);
        let _ = child.wait();
        return;
    }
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

pub(crate) fn failed(what: &str, said: &str) -> Error {
    let has = |words: &str| said.contains(words);
    let signing = has("failed to sign") || has("signing failed");
    if signing || (has("passphrase") && has("failed to write commit object")) {
        Error::Unsigned(short(said))
    } else if what == "commit" && has("/dev/tty") {
        Error::Terminal(short(said))
    } else if let Some(lock) = lock_in(said) {
        Error::Halted(format!(
            "another git is at work in this project, or one was cut off and left {lock} behind. If no git is at work, delete that file"
        ))
    } else if has("not a git repository") {
        Error::Halted("the git records of this project (its .git folder) are not there".into())
    } else if has("No space left on device") {
        Error::Git("has no room to write: the disk is full".into())
    } else if has("Permission denied") || has("insufficient permission") || has("Read-only file") {
        Error::Git(format!("may not write here: {}", short(said)))
    } else {
        Error::Git(format!("{what}: {}", short(said)))
    }
}

/// The lock file that keeps git from writing, as in `Unable to create '/a/.git/index.lock': File
/// exists.`
fn lock_in(said: &str) -> Option<&str> {
    let (before, _) = said.split_once("': File exists")?;
    let (_, path) = before.rsplit_once('\'')?;
    path.ends_with(".lock").then_some(path)
}

/// Where the git that keeps `dir` has its records, by looking and not by asking git.
pub fn git_dir(dir: &Path) -> Option<PathBuf> {
    let from = dir.canonicalize().ok()?;
    let found = from.ancestors().map(|d| d.join(".git"));
    let git = { found }.find(|g| g.exists())?;
    if git.is_dir() {
        return Some(git);
    }
    // a worktree's `.git` is a file that says where
    let to = files::read_to_string(&git).ok()?;
    let to = to.strip_prefix("gitdir:")?.trim().to_owned();
    Some(git.parent()?.join(to))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_stops_git_is_told_plainly() {
        let lock = "fatal: Unable to create '/a b/.git/index.lock': File exists.\n\nAnother git process seems to be running";
        let told = [
            (
                lock,
                "left /a b/.git/index.lock behind. If no git is at work, delete that file",
            ),
            (
                "fatal: not a git repository (or any of the parent directories): .git",
                "are not there",
            ),
            (
                "error: unable to write file x: No space left on device",
                "the disk is full",
            ),
            (
                "error: insufficient permission for adding an object to repository",
                "git may not write here",
            ),
        ];
        for (said, plain) in told {
            let e = failed("add", said).to_string();
            assert!(e.contains(plain) && !e.contains("fatal"), "{e}");
        }
        let other = failed("commit", "hook: tests fail").to_string();
        assert_eq!(other, "git commit: hook: tests fail");
    }

    #[test]
    fn the_records_of_git_are_found_from_below_and_through_a_worktrees_file() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        let world = top.join("a/world");
        std::fs::create_dir_all(&world).unwrap();
        std::fs::create_dir(top.join(".git")).unwrap();
        assert_eq!(git_dir(&world), Some(top.join(".git")));
        std::fs::write(top.join("a/.git"), "gitdir: ../.git/worktrees/a\n").unwrap();
        assert_eq!(git_dir(&world), Some(top.join("a/../.git/worktrees/a")));
    }
}
