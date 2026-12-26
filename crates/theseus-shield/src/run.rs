//! Commands behind the shield.
//!
//! The commands of one run share a space of processes, so that one can end or wait for what an
//! earlier one left running. A process of its own keeps that space open, the *keeper*: when the
//! run is over, or this process ends in whatever way, the keeper ends, and the system ends all
//! that is in the space with it, a process that made itself a session of its own too.
//!
//! `bwrap --die-with-parent` would not do. It follows the thread that started a command, not this
//! process, and it ends with a command what the command left in the background.

use std::path::Path;
use std::process::{Child, Command};
#[cfg(target_os = "linux")]
use std::{
    ffi::OsString,
    fs::File,
    io::{BufRead, BufReader, Read},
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
    #[cfg(target_os = "linux")]
    keeper: Mutex<Option<Arc<Keeper>>>,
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
            keeper: Mutex::new(None),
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
        let mut keeper = lock(&self.keeper);
        // a command may have ended it, and with it what the run had left running
        if keeper.as_ref().is_none_or(|k| !k.lives()) {
            *keeper = None;
            *keeper = Some(Arc::new(Keeper::start(tools, &self.kept(), READY)?));
        }
        let keeper = keeper.as_ref().ok_or("there is no keeper")?;
        Ok(Space {
            keeper: keeper.clone(),
            kept: self.kept(),
            home: home.to_path_buf(),
        })
    }

    fn kept(&self) -> Vec<Keep> {
        lock(&self.shield.0.known).list()
    }

    /// The space of a run by itself, for the trial.
    pub(crate) fn start(self, tools: &Tools, limit: Duration) -> Result<Space, String> {
        let kept = self.kept();
        Ok(Space {
            keeper: Arc::new(Keeper::start(tools, &kept, limit)?),
            kept,
            home: std::env::current_dir().unwrap_or_default(),
        })
    }
}

/// The spaces of one run, as its next command finds them.
#[cfg(target_os = "linux")]
pub(crate) struct Space {
    keeper: Arc<Keeper>,
    kept: Vec<Keep>,
    home: PathBuf,
}

/// Opens the spaces that a command joins, for `bwrap` alone.
#[cfg(target_os = "linux")]
const JOIN: &str = "exec \"$@\" 4<\"$OUTER\" 5<\"$INNER\" 6<\"$PIDS\" 7>&0 </dev/null";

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
        let said = |e: std::io::Error| e.to_string();
        let whom = cover::For::Command(&self.keeper.folder);
        let work = [self.home.clone(), std::env::current_dir().map_err(said)?];
        let covers = cover::args(tools, &self.kept, &work, whom).map_err(said)?;
        let (status, tells) = std::io::pipe().map_err(said)?;
        let mut command = Command::new(&tools.setsid);
        command
            .arg(&tools.sh)
            .args(["-c", &self.keeper.spaces.open(JOIN), "sh"])
            .arg(&tools.bwrap)
            .args(["--userns", "4", "--userns2", "5", "--pidns", "6"])
            .args(["--json-status-fd", "7"])
            .args(covers)
            .arg("--chdir")
            .arg(called(cwd))
            .args(["--", "sh", "-c"])
            .arg(format!("exec 4<&- 5<&- 6<&-; {script}"))
            .arg("sh")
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
    /// Whether the command began at all, once it is over; else `bwrap` said on its standard error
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

/// `bwrap` tells how a command ended only if it could start it.
#[cfg(target_os = "linux")]
fn began(status: std::io::PipeReader) -> bool {
    Told::by(Some(status))
        .text(Duration::from_secs(1))
        .contains("\"exit-code\"")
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
    /// The folders that the commands of the run find where others are hidden.
    folder: PathBuf,
}

/// The spaces of a run, held open. There are two of users, one in the other: only in the outer one,
/// where the user is root, can a command be given terminals of its own. It runs in the inner one,
/// as the user.
#[cfg(target_os = "linux")]
struct Spaces {
    outer: File,
    inner: File,
    pids: File,
}

#[cfg(target_os = "linux")]
impl Spaces {
    /// Those of the space whose first process is `first`: the inner one has the process that the
    /// `bwrap` in there started.
    fn of(first: u32) -> std::io::Result<Spaces> {
        let children = |of: u32| {
            let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
            let numbers = all.filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok());
            numbers.filter(move |n| parent(*n) == Some(of))
        };
        let inner = children(first).flat_map(children).next();
        let inner = inner.ok_or_else(|| std::io::Error::other("the keeper is gone"))?;
        let space = |of: u32, what: &str| File::open(format!("/proc/{of}/ns/{what}"));
        Ok(Spaces {
            outer: space(first, "user")?,
            inner: space(inner, "user")?,
            pids: space(first, "pid")?,
        })
    }

    /// `script` with the ways to the three in it.
    fn open(&self, script: &str) -> String {
        use std::os::fd::AsRawFd;
        let way = |f: &File| format!("/proc/{}/fd/{}", std::process::id(), f.as_raw_fd());
        script
            .replace("$OUTER", &way(&self.outer))
            .replace("$INNER", &way(&self.inner))
            .replace("$PIDS", &way(&self.pids))
    }
}

#[cfg(target_os = "linux")]
fn parent(of: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{of}/stat")).ok()?;
    // the name before it may hold anything
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// A shell beside the keeper waits on a pipe from this process, which the system closes however
/// this process ends, and then ends the keeper's group. Nothing in the space can see that shell.
/// It is there before the space is.
#[cfg(target_os = "linux")]
const GUARD: &str = "exec 3<&0 </dev/null
{ trap '' HUP INT QUIT TERM; read -r _ <&3; kill -KILL 0; } >/dev/null 2>&1 &
exec \"$@\" 3<&- 7>&1";

#[cfg(target_os = "linux")]
impl Keeper {
    fn start(tools: &Tools, kept: &[Keep], limit: Duration) -> Result<Keeper, String> {
        let said = |e: std::io::Error| e.to_string();
        let covers = cover::args(tools, kept, &[], cover::For::Keeper).map_err(said)?;
        let folder = tools.place.folder().map_err(said)?;
        let ids = [
            rustix::process::getuid().as_raw(),
            rustix::process::getgid().as_raw(),
        ];
        let [user, group] = ids.map(|id| id.to_string());
        let mut command = Command::new(&tools.setsid);
        command
            .arg(&tools.sh)
            .args(["-c", GUARD, "sh"])
            .arg(&tools.bwrap)
            .args(["--unshare-user", "--uid", "0", "--gid", "0"])
            // the user of the inner space is root of the outer one, and that takes this to say
            .args(["--cap-add", "CAP_SETFCAP"])
            .args(["--unshare-pid", "--json-status-fd", "7"])
            .args(covers)
            .args(["--chdir", "/", "--"])
            .arg(&tools.bwrap)
            .args(["--unshare-user", "--uid", &user, "--gid", &group])
            .args(["--dev-bind", "/", "/", "--", "sh", "-c"])
            // as long as anyone has ever waited
            .arg("echo ready; exec sleep 2147483647 >/dev/null 2>&1")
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
                folder,
            }),
            Err(why) => {
                end(&mut process, None);
                let _ = std::fs::remove_dir_all(&folder);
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
        let _ = std::fs::remove_dir_all(&self.folder);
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
    let covers = cover::args(tools, &kept, &[here, at.clone()], cover::For::Alone);
    let mut command = Command::new(&tools.setsid);
    command
        .arg(&tools.bwrap)
        .args(["--unshare-user", "--unshare-pid"])
        .args(tied.then_some("--die-with-parent"))
        // only the folders of a run are made for it, so nothing can fail for one alone
        .args(covers.unwrap_or_default())
        .arg("--chdir")
        .arg(called(&at))
        .arg("--")
        .arg(program);
    command
}
