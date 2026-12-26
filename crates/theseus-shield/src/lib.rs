//! The shield (`world/decisions/2026-12-26-shield-for-crews.md`): a crew's commands keep the user's
//! rights everywhere except over what is Theseus's own. It is off until the user turns it on, and
//! while it is off nothing here does anything but look whether the user's file still says so.
//!
//! What is Theseus's own is listed in one place ([`kept`]). Commands get it read-only or not at all
//! ([`cover`], [`run`]; Linux, through `bwrap`), and the file calls, which run inside Theseus, ask
//! [`Shield::may_write`] and [`Shield::may_read`] (every system).

#[cfg(target_os = "linux")]
mod cover;
mod kept;
#[cfg(target_os = "linux")]
mod place;
mod run;
mod setting;
#[cfg(target_os = "linux")]
mod trial;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

pub use kept::{Shielded, Way};
pub use run::{Joined, Run, ask, kill, over};
pub use setting::read as read_setting;

use kept::Known;
use setting::Setting;

/// What becomes of a command that begins now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// The user did not turn it on.
    Off,
    /// It is on, and being tried.
    Trying,
    /// Commands run behind it.
    Up,
    /// It is on, and cannot be had here: commands run as if it were off.
    Down(Why),
}

/// Why commands cannot be shielded here, and what helps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Why {
    /// A whole sentence.
    pub reason: String,
    /// The way to get it, when one is known: a sentence too.
    pub help: Option<String>,
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)?;
        match &self.help {
            Some(help) => write!(f, " {help}"),
            None => Ok(()),
        }
    }
}

/// Whether the shield can be had here.
#[derive(Clone)]
enum Trial {
    Untried,
    Running,
    #[cfg(target_os = "linux")]
    Up(Arc<trial::Tools>),
    Down(Why),
}

type Hears = Box<dyn Fn(&Why) + Send>;

/// One shield. Clones are the same one.
#[derive(Clone)]
pub struct Shield(Arc<Inner>);

struct Inner {
    setting: Mutex<Setting>,
    /// What the setting last said, for a screen: to look at the file anew can take a moment.
    on: AtomicBool,
    known: Mutex<Known>,
    trial: Mutex<Trial>,
    settled: Condvar,
    hears: Mutex<Option<Hears>>,
    /// Why it cannot be had, for whoever comes to hear of it.
    untold: Mutex<Option<Why>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shield {
    /// The one of this process. It is off until [`Shield::follow`] says where the user decides.
    pub fn ours() -> Shield {
        static OURS: OnceLock<Shield> = OnceLock::new();
        OURS.get_or_init(|| Shield::fixed(false)).clone()
    }

    /// One that is on or off whatever any file says.
    pub fn fixed(on: bool) -> Shield {
        Shield::over(on, Known::here())
    }

    /// The same for settings that are in `folders` and not where this process has its own.
    pub fn with_settings(on: bool, folders: Vec<PathBuf>) -> Shield {
        Shield::over(on, Known::with(folders))
    }

    fn over(on: bool, known: Known) -> Shield {
        Shield(Arc::new(Inner {
            setting: Mutex::new(Setting::fixed(on)),
            on: AtomicBool::new(on),
            known: Mutex::new(known),
            trial: Mutex::new(Trial::Untried),
            settled: Condvar::new(),
            hears: Mutex::new(None),
            untold: Mutex::new(None),
        }))
    }

    /// From now on `file`, the user's own configuration, decides, and is looked at again before
    /// each command. `Err`: what it says about the shield cannot be read.
    pub fn follow(&self, file: &Path) -> Result<(), String> {
        let mut setting = lock(&self.0.setting);
        *setting = Setting::follow(file)?;
        self.0.on.store(setting.last(), SeqCst);
        Ok(())
    }

    /// Names another ledger that is Theseus's own.
    pub fn ledger(&self, db: &Path) {
        lock(&self.0.known).ledger(db);
    }

    /// Names a folder that is Theseus's own and in which no crew of this ship has work.
    pub fn folder(&self, dir: &Path) {
        lock(&self.0.known).folder(dir);
    }

    /// `hears` is told each time that the shield is wanted and cannot be had, also of the last time
    /// if nobody was there to hear it.
    pub fn when_down(&self, hears: impl Fn(&Why) + Send + 'static) {
        let mut place = lock(&self.0.hears);
        if let Some(why) = lock(&self.0.untold).take() {
            hears(&why);
        }
        *place = Some(Box::new(hears));
    }

    /// Whether the user has it on. Looks at their file again if it changed.
    pub fn wanted(&self) -> bool {
        let (on, turned) = {
            let mut setting = lock(&self.0.setting);
            let now = setting.now();
            self.0.on.store(now.0, SeqCst);
            now
        };
        if turned && on {
            self.forget();
        }
        on
    }

    /// A trial that failed is worth another one: something may have been installed.
    fn forget(&self) {
        let mut trial = lock(&self.0.trial);
        if matches!(*trial, Trial::Down(_)) {
            *trial = Trial::Untried;
        }
    }

    /// How it stands, without waiting or looking anywhere: a screen may ask while it is drawn.
    pub fn state(&self) -> State {
        if !self.0.on.load(SeqCst) {
            return State::Off;
        }
        match &*lock(&self.0.trial) {
            Trial::Untried | Trial::Running => State::Trying,
            #[cfg(target_os = "linux")]
            Trial::Up(_) => State::Up,
            Trial::Down(why) => State::Down(why.clone()),
        }
    }

    /// How it stands, tried first if nobody has. This may take a moment, the first time.
    pub fn settle(&self) -> State {
        if self.wanted() {
            self.tried(true);
        }
        self.state()
    }

    /// Looks whether the user has it on, and tries it on a thread of its own if nobody has. For a
    /// screen that goes on meanwhile.
    pub fn settle_aside(&self) {
        if self.wanted() && matches!(*lock(&self.0.trial), Trial::Untried) {
            let shield = self.clone();
            std::thread::spawn(move || shield.settle());
        }
    }

    /// The same for who asks because the user did, and tells them the answer: nobody else hears
    /// that it cannot be had. A trial that failed is made again.
    pub fn settle_unheard(&self) -> State {
        if self.wanted() {
            self.forget();
            self.tried(false);
        }
        self.state()
    }

    fn tried(&self, heard: bool) -> Trial {
        let mut trial = lock(&self.0.trial);
        loop {
            match &*trial {
                Trial::Untried => break,
                Trial::Running => {
                    trial = (self.0.settled.wait(trial)).unwrap_or_else(PoisonError::into_inner);
                }
                done => return done.clone(),
            }
        }
        *trial = Trial::Running;
        drop(trial);
        let found = self.attempt();
        *lock(&self.0.trial) = found.clone();
        self.0.settled.notify_all();
        if let (Trial::Down(why), true) = (&found, heard) {
            match &*lock(&self.0.hears) {
                Some(hears) => hears(why),
                None => *lock(&self.0.untold) = Some(why.clone()),
            }
        }
        found
    }

    #[cfg(target_os = "linux")]
    fn attempt(&self) -> Trial {
        match trial::attempt(self) {
            Ok(tools) => Trial::Up(Arc::new(tools)),
            Err(why) => Trial::Down(why),
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn attempt(&self) -> Trial {
        let here = match std::env::consts::OS {
            "macos" => "macOS",
            other => other,
        };
        Trial::Down(Why {
            reason: format!(
                "On {here} I can keep only the file calls of a crew away from what is mine, not \
                 its commands."
            ),
            help: None,
        })
    }

    #[cfg(target_os = "linux")]
    fn tools(&self) -> Option<Arc<trial::Tools>> {
        match self.wanted().then(|| self.tried(true)) {
            Some(Trial::Up(tools)) => Some(tools),
            _ => None,
        }
    }

    /// `program`, to be started in `dir` by Theseus itself where a crew could have a say in what it
    /// does: git runs the hooks of a repository. It has a session of its own, so [`ask`] and
    /// [`kill`] reach all that it started. `None`: the shield is not up, or there is no such
    /// program, and it is for the caller to start it plainly.
    pub fn behind(&self, program: &str, dir: &Path) -> Option<Command> {
        #[cfg(target_os = "linux")]
        if let Some(tools) = self.tools()
            && let Some(program) = trial::find(program, dir)
        {
            return Some(run::alone(self, &tools, &program, dir, false));
        }
        #[cfg(not(target_os = "linux"))]
        let _ = (program, dir);
        None
    }

    /// `git` in the working directory, behind the shield when that is up, else plainly.
    pub fn git(&self) -> Command {
        let behind = self.behind("git", Path::new("."));
        behind.unwrap_or_else(|| Command::new("git"))
    }

    /// `git` in `dir`, in the same way.
    pub fn git_in(&self, dir: &Path) -> Command {
        self.behind("git", dir).unwrap_or_else(|| {
            let mut git = Command::new("git");
            git.current_dir(dir);
            git
        })
    }

    /// `program` in `dir`, in the same way, for one that is waited for by the thread that starts it
    /// and has no reason to leave anything running: it ends with that thread, whatever ends that.
    pub fn check(&self, program: &Path, dir: &Path) -> Command {
        #[cfg(target_os = "linux")]
        if let Some(tools) = self.tools()
            && let Some(program) = trial::find(program, dir)
        {
            return run::alone(self, &tools, &program, dir, true);
        }
        let mut command = Command::new(program);
        command.current_dir(dir);
        command
    }

    /// Makes what is kept and is not there yet, while the shield is on. Whoever looks what a command
    /// changes calls this first: these files are not of its making.
    pub fn make_ready(&self) {
        if self.wanted() {
            lock(&self.0.known).list();
        }
    }

    /// Whether a crew may write the file at `path`, by a call that runs inside Theseus. `Err`: it
    /// is one of Theseus's own, whatever links lead there.
    pub fn may_write(&self, path: &Path) -> Result<Way, Shielded> {
        match self.wanted() {
            true => Way::to(path, &lock(&self.0.known).list()),
            false => Ok(Way::plain(path)),
        }
    }

    /// Whether a crew may read what it opened as `path`: all but the sign-ins.
    pub fn may_read(&self, path: &Path, file: &std::fs::File) -> Result<(), Shielded> {
        match self.wanted() {
            true => kept::readable(path, file, &lock(&self.0.known).list()),
            false => Ok(()),
        }
    }

    /// What is left open although the shield is up, in whole sentences: links on the way to what is
    /// kept, and second names of it.
    pub fn gaps(&self) -> Vec<String> {
        lock(&self.0.known).gaps()
    }

    /// Everything that is kept, for the user to read.
    pub fn kept(&self) -> Vec<PathBuf> {
        (lock(&self.0.known).list().iter())
            .map(|k| k.path().to_path_buf())
            .collect()
    }
}
