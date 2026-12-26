//! Commands behind the shield.
//!
//! The commands of one run share a space: one view of the files, and one space of processes, so
//! that one can end or wait for what an earlier one left running. A process of its own keeps it
//! open, the *keeper*: when the run is over, or this process ends in whatever way, the keeper ends,
//! and the system ends all that is in the space with it, a process that made itself a session of
//! its own too. A command joins it with `nsenter`.
//!
//! It takes two `bwrap`, one in the other, to make a space that holds. The outer one lays the covers
//! over the files. A command that saw these covers directly could shed them: whoever keeps a folder
//! open while the view that it is in ends finds what lay under them. The inner one makes a copy for
//! another space of users, and in such a copy the system never parts the covers from what they
//! cover. And who has a view without the covers can move a covered folder aside through a folder
//! that is open in both, so nothing in the space can make itself a view of its own: that takes a
//! space of users of its own, and the inner one ends with allowing none.
//!
//! `bwrap --die-with-parent` would not do to end it all. It follows the thread that started a
//! command, not this process.

use std::path::Path;
use std::process::{Child, Command};
#[cfg(target_os = "linux")]
use std::{
    ffi::OsString,
    fs::File,
    io::{BufRead, BufReader, Read},
    os::fd::OwnedFd,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use crate::Shield;
#[cfg(target_os = "linux")]
use crate::{cover, kept::Keep, lock, trial::Tools};

/// Ends `child`, and with it what is left in the group of processes that it leads, if it leads one.
pub fn kill(child: &mut Child) {
    #[cfg(unix)]
    if let Some(group) = group(child) {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    let _ = child.kill();
}

/// Asks the group of processes that `child` leads to end.
pub fn ask(child: &Child) {
    #[cfg(unix)]
    if let Some(group) = group(child) {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::TERM);
    }
    #[cfg(not(unix))]
    let _ = child;
}

/// Whether `child` ended, and all that it had started in its group, if it leads one.
pub fn over(child: &mut Child) -> bool {
    if !matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
        return false;
    }
    #[cfg(unix)]
    if let Some(group) = group(child) {
        return rustix::process::test_kill_process_group(group).is_err();
    }
    true
}

#[cfg(unix)]
fn group(child: &Child) -> Option<rustix::process::Pid> {
    rustix::process::Pid::from_raw(i32::try_from(child.id()).ok()?)
}

/// The space that the commands of one run share. It is made when the first command needs it.
pub struct Run {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    shield: Shield,
    /// The one that new commands join is the last.
    #[cfg(target_os = "linux")]
    keepers: Mutex<Vec<Arc<Keeper>>>,
}

/// A command that begins behind the shield.
pub struct Joined {
    pub command: Command,
    #[cfg(target_os = "linux")]
    status: std::io::PipeReader,
}

impl Run {
    pub fn with(shield: &Shield) -> Run {
        Run {
            shield: shield.clone(),
            #[cfg(target_os = "linux")]
            keepers: Mutex::default(),
        }
    }
}

#[cfg(not(target_os = "linux"))]
impl Run {
    /// Nothing is shielded here.
    pub fn sh(&self, _: &str, _: &Path, _: &Path) -> Option<Result<Joined, String>> {
        None
    }
}

/// How long the keeper has to get ready.
#[cfg(target_os = "linux")]
const READY: Duration = Duration::from_secs(10);

#[cfg(target_os = "linux")]
impl Run {
    /// `sh -c cmd` in `cwd`, for a run whose work is in `home`. `None`: the shield is not up, so
    /// it is for the caller to start it plainly. `Err`: it is up, and could not be raised over this
    /// command, which must not run then.
    pub fn sh(&self, cmd: &str, cwd: &Path, home: &Path) -> Option<Result<Joined, String>> {
        let tools = self.shield.tools()?;
        let run = |space: &Space| space.command(&tools, "exec sh -c \"$1\"", &[cmd.into()], cwd);
        Some(self.space(&tools, home).and_then(|space| run(&space)))
    }

    fn space(&self, tools: &Tools, home: &Path) -> Result<Space, String> {
        let kept = lock(&self.shield.0.known).list();
        let mut keepers = lock(&self.keepers);
        // A cover goes with the file it lay on, when somebody outside takes that away or puts
        // another in its place. A space that lost one is over.
        keepers.retain(|k| k.lives() && k.covers.iter().all(|c| c.lies()));
        // There may be more to keep than there was. What was left running goes on in its space.
        if keepers.last().is_none_or(|k| k.covers != covers(&kept)) {
            keepers.push(Arc::new(Keeper::start(tools, &kept, home, READY)?));
        }
        let keeper = keepers.last().ok_or("there is no keeper")?;
        Ok(Space(keeper.clone()))
    }
}

/// The space of a run by itself, for the trial.
#[cfg(target_os = "linux")]
pub(crate) fn space(tools: &Tools, kept: &[Keep], limit: Duration) -> Result<Space, String> {
    let home = std::env::current_dir().unwrap_or_default();
    Keeper::start(tools, kept, &home, limit).map(|k| Space(Arc::new(k)))
}

#[cfg(target_os = "linux")]
fn covers(kept: &[Keep]) -> Vec<Cover> {
    kept.iter().map(|k| Cover::over(k.path())).collect()
}

/// What a cover was laid over: the path, and the file or folder that was there. That is held, or
/// the next one could get its number. It is held by its path only: to close a file of the ledger
/// that was opened to be read would take away SQLite's locks on it.
#[cfg(target_os = "linux")]
struct Cover {
    path: PathBuf,
    was: Option<(OwnedFd, [u64; 2])>,
}

#[cfg(target_os = "linux")]
impl Cover {
    fn over(path: &Path) -> Cover {
        use rustix::fs::{Mode, OFlags, fstat, open};
        let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let held = open(path, flags, Mode::empty()).ok();
        Cover {
            path: path.to_path_buf(),
            was: held.and_then(|fd| {
                let is = fstat(&fd).ok()?;
                Some((fd, [is.st_dev, is.st_ino]))
            }),
        }
    }

    fn lies(&self) -> bool {
        *self == Cover::over(&self.path)
    }
}

#[cfg(target_os = "linux")]
impl PartialEq for Cover {
    fn eq(&self, other: &Cover) -> bool {
        let is = |c: &Cover| c.was.as_ref().map(|(_, is)| *is);
        self.path == other.path && is(self) == is(other)
    }
}

/// The space of one run, as its next command finds it.
#[cfg(target_os = "linux")]
pub(crate) struct Space(Arc<Keeper>);

/// Goes to the folder and says that the command begins. The pipe for that comes in place of the
/// standard input.
#[cfg(target_os = "linux")]
const BEGIN: &str = "exec 7>&0 </dev/null
cd -- \"$1\" || exit
shift
unset OLDPWD
echo begins >&7
exec 7>&-
";

#[cfg(target_os = "linux")]
impl Space {
    /// The shell's `script` with `args`, in `cwd`.
    fn command(
        &self,
        tools: &Tools,
        script: &str,
        args: &[OsString],
        cwd: &Path,
    ) -> Result<Joined, String> {
        let (status, tells) = std::io::pipe().map_err(|e| e.to_string())?;
        let mut command = Command::new(&tools.setsid);
        command
            .arg(&tools.nsenter)
            .args(self.0.spaces.ways())
            // The folder it starts in is one of the space's: one from outside would lead around the
            // covers.
            .args(["--preserve-credentials", "--"])
            .arg(&tools.setpriv)
            .args(["--no-new-privs", "--"])
            .arg(&tools.sh)
            .args(["-c", &format!("{BEGIN}{script}"), "sh"])
            .arg(called(cwd))
            .args(args)
            .stdin(tells);
        Ok(Joined { command, status })
    }

    /// What a command says that must be done within `limit`.
    pub(crate) fn tries(
        &self,
        tools: &Tools,
        script: &str,
        args: &[OsString],
        cwd: &Path,
        limit: Duration,
    ) -> Result<String, String> {
        let Joined {
            mut command,
            status,
        } = self.command(tools, script, args, cwd)?;
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        drop(command);
        let (out, err) = (Told::by(child.stdout.take()), Told::by(child.stderr.take()));
        let until = Instant::now() + limit;
        while !over(&mut child) {
            if Instant::now() > until {
                kill(&mut child);
                let _ = child.wait();
                return Err(late(limit));
            }
            thread::sleep(Duration::from_millis(1));
        }
        match began(status) {
            true => Ok(out.text(limit)),
            false => Err(err.text(limit)),
        }
    }
}

#[cfg(target_os = "linux")]
fn late(limit: Duration) -> String {
    format!("it did not answer within {} seconds", limit.as_secs())
}

/// `cwd` as a shell that starts there by itself would call it: by the name it was given if that is
/// still right, else by its real one.
#[cfg(target_os = "linux")]
fn called(cwd: &Path) -> PathBuf {
    let real = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
    let given = std::env::var_os("PWD").map(PathBuf::from);
    let same = |p: &PathBuf| p.is_absolute() && p.canonicalize().is_ok_and(|p| p == real);
    given.filter(same).unwrap_or(real)
}

impl Joined {
    /// Whether the command began at all, once it is over; else its standard error says
    /// why not. What it left running does not keep the answer back.
    pub fn began(self) -> bool {
        #[cfg(target_os = "linux")]
        {
            // the pipe's other end is this process's own as long as the command is
            drop(self.command);
            began(self.status)
        }
        #[cfg(not(target_os = "linux"))]
        true
    }
}

#[cfg(target_os = "linux")]
fn began(status: std::io::PipeReader) -> bool {
    !Told::by(Some(status))
        .text(Duration::from_secs(1))
        .is_empty()
}

/// What comes out of a pipe, read by a thread of its own.
#[cfg(target_os = "linux")]
struct Told {
    said: Arc<Mutex<Vec<u8>>>,
    reader: thread::JoinHandle<()>,
}

#[cfg(target_os = "linux")]
impl Told {
    fn by(pipe: Option<impl Read + Send + 'static>) -> Told {
        let said = Arc::new(Mutex::new(Vec::new()));
        let into = said.clone();
        let reader = thread::spawn(move || {
            let Some(mut pipe) = pipe else { return };
            let mut some = [0; 4096];
            while let Ok(n @ 1..) = pipe.read(&mut some) {
                lock(&into).extend_from_slice(&some[..n]);
            }
        });
        Told { said, reader }
    }

    /// All of it, or what came within `limit`.
    fn text(self, limit: Duration) -> String {
        let until = Instant::now() + limit;
        while !self.reader.is_finished() && Instant::now() < until {
            thread::sleep(Duration::from_millis(1));
        }
        String::from_utf8_lossy(&lock(&self.said)).into_owned()
    }
}

/// The process that keeps a run's space open. Dropped, it ends everything in there.
#[cfg(target_os = "linux")]
struct Keeper {
    process: Mutex<Child>,
    /// The first process of the space, by the number this process knows it by.
    first: u32,
    spaces: Spaces,
    /// What was on the list when they were laid.
    covers: Vec<Cover>,
}

/// The spaces of a run, held open: of users, of files and of processes.
#[cfg(target_os = "linux")]
struct Spaces([File; 3]);

#[cfg(target_os = "linux")]
impl Spaces {
    fn of(process: u32) -> std::io::Result<Spaces> {
        let space = |what: &str| File::open(format!("/proc/{process}/ns/{what}"));
        Ok(Spaces([space("user")?, space("mnt")?, space("pid")?]))
    }

    /// The ways to them, for `nsenter`. It finds them open in this process, so a command is given
    /// nothing that it could keep.
    fn ways(&self) -> [String; 3] {
        use std::os::fd::AsRawFd;
        let us = std::process::id();
        let [user, mount, pid] = self.0.each_ref().map(AsRawFd::as_raw_fd);
        [("user", user), ("mount", mount), ("pid", pid)]
            .map(|(what, fd)| format!("--{what}=/proc/{us}/fd/{fd}"))
    }
}

/// A shell beside the keeper waits on a pipe from this process, which the system closes however
/// this process ends, and then ends the keeper's group. Nothing in the space can see that shell.
/// It is there before the space is.
#[cfg(target_os = "linux")]
const GUARD: &str = "exec 3<&0 </dev/null
{ trap '' HUP INT QUIT TERM; read -r _ <&3; kill -KILL 0; } >/dev/null 2>&1 &
exec \"$@\" 3<&- 7>&1";

/// The first process of a space: no signal from inside ends it, and it takes in what loses its
/// parent there.
#[cfg(target_os = "linux")]
const KEEP: &str = "echo ready; exec >/dev/null 2>&1; while :; do sleep 2147483647; done";

/// From here on nothing in the space can make a space of users, and with that any other. The one
/// right that this takes is given up with it.
#[cfg(target_os = "linux")]
const LAST: &str = "echo 0 >/proc/sys/user/max_user_namespaces || exit
setpriv=$1; shift
exec \"$setpriv\" --ambient-caps=-all --inh-caps=-all -- \"$@\"";

/// The two `bwrap`, up to the program that is to run in the space.
#[cfg(target_os = "linux")]
fn raised(
    command: &mut Command,
    tools: &Tools,
    covers: Vec<OsString>,
    inner: &[&str],
    dir: &Path,
    tied: bool,
) {
    let ids = [
        rustix::process::getuid().as_raw(),
        rustix::process::getgid().as_raw(),
    ];
    let [user, group] = ids.map(|id| id.to_string());
    let tied = tied.then_some("--die-with-parent");
    command
        .arg(&tools.bwrap)
        .args(tied)
        // only as root is one given terminals of its own
        .args(["--unshare-user", "--uid", "0", "--gid", "0"])
        // the user of the inner space is root of the outer one, and that takes this to say
        .args(["--cap-add", "CAP_SETFCAP"])
        .args(covers)
        .args(["--chdir", "/", "--"])
        .arg(&tools.bwrap)
        .args(tied)
        .args(["--unshare-user", "--uid", &user, "--gid", &group])
        .args(["--cap-drop", "ALL", "--cap-add", "CAP_SYS_RESOURCE"])
        .args(["--unshare-pid"])
        .args(inner)
        .args(["--dev-bind", "/", "/", "--proc", "/proc", "--chdir"])
        .arg(dir)
        .arg("--")
        .arg(&tools.sh)
        .args(["-c", LAST, "sh"])
        .arg(&tools.setpriv);
}

#[cfg(target_os = "linux")]
impl Keeper {
    fn start(tools: &Tools, kept: &[Keep], home: &Path, limit: Duration) -> Result<Keeper, String> {
        let said = |e: std::io::Error| e.to_string();
        let work = [
            home.to_path_buf(),
            std::env::current_dir().unwrap_or_default(),
        ];
        // looked at before they are laid, so that a change meanwhile shows
        let covers = covers(kept);
        let laid = cover::args(tools, kept, &work);
        let mut command = Command::new(&tools.setsid);
        command.arg(&tools.sh).args(["-c", GUARD, "sh"]);
        let inner = ["--as-pid-1", "--json-status-fd", "7"];
        raised(&mut command, tools, laid, &inner, Path::new("/"), false);
        command
            .arg(&tools.sh)
            .args(["-c", KEEP])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut process = command.spawn().map_err(said)?;
        let (out, err) = (process.stdout.take(), Told::by(process.stderr.take()));
        let (tell, ready) = mpsc::channel();
        thread::spawn(move || {
            let mut first = None;
            for line in BufReader::new(out?).lines().map_while(Result::ok) {
                first = first.or_else(|| number(&line, "\"child-pid\":"));
                if line == "ready" {
                    let _ = tell.send(first?);
                    break;
                }
            }
            Some(())
        });
        let found = match ready.recv_timeout(limit) {
            Ok(first) => Spaces::of(first).map(|s| (first, s)).map_err(said),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(late(limit)),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(String::new()),
        };
        match found {
            Ok((first, spaces)) => Ok(Keeper {
                process: Mutex::new(process),
                first,
                spaces,
                covers,
            }),
            Err(why) => {
                end(&mut process, None);
                Err(match why.is_empty() {
                    true => err.text(Duration::from_secs(1)).trim().to_owned(),
                    false => why,
                })
            }
        }
    }

    fn lives(&self) -> bool {
        matches!(lock(&self.process).try_wait(), Ok(None))
    }
}

/// Ends a keeper, and waits until the space is gone whose first process is `first`.
#[cfg(target_os = "linux")]
fn end(process: &mut Child, first: Option<u32>) {
    kill(process);
    drop(process.stdin.take());
    let _ = process.wait();
    // the system ends the rest with the first process, which is not a child of this one
    let first = first.map(|n| PathBuf::from(format!("/proc/{n}")));
    let until = Instant::now() + Duration::from_secs(1);
    while first.as_ref().is_some_and(|p| p.exists()) && Instant::now() < until {
        thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(target_os = "linux")]
impl Drop for Keeper {
    fn drop(&mut self) {
        end(&mut lock(&self.process), Some(self.first));
    }
}

#[cfg(target_os = "linux")]
fn number(line: &str, after: &str) -> Option<u32> {
    let (_, rest) = line.split_once(after)?;
    let digits = rest.trim_start();
    let end = digits.find(|c: char| !c.is_ascii_digit());
    digits[..end.unwrap_or(digits.len())].parse().ok()
}

/// `program` behind a shield of its own, with a space of its own that ends when all in it are done.
#[cfg(target_os = "linux")]
pub(crate) fn alone(
    shield: &Shield,
    tools: &Tools,
    program: &Path,
    dir: &Path,
    tied: bool,
) -> Command {
    let here = std::env::current_dir().unwrap_or_default();
    let at = here.join(dir);
    let kept = lock(&shield.0.known).list();
    let covers = cover::args(tools, &kept, &[here, at.clone()]);
    let mut command = Command::new(&tools.setsid);
    raised(&mut command, tools, covers, &[], &called(&at), tied);
    command.arg(program);
    command
}
