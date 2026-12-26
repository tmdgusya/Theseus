//! What there is to see beside the engine: the World's files, the ledger, and who works. Looking
//! takes as long as there is much on record, so the bridge has it done on a thread of its own and
//! is handed what changed. A [`Tui`] that nobody runs on a terminal, as in tests, looks by itself.
//!
//! [`Tui`]: crate::Tui

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use theseus_canon::{Bundle, Head, History};

use crate::app::Fresh;
use crate::changed::Changed;
use crate::reader::{Health, Reader, Snapshot};
use crate::rules::Weighed;
use crate::sea::Sea;
use crate::session::{self, Doing};
use crate::woke::{Woke, worker};

/// How often to ask whether there is something new. Asking costs next to nothing.
const ASK: Duration = Duration::from_millis(50);
/// How often to look at what does not say that it changed: the World's files, and who works.
const ROUND: Duration = Duration::from_millis(500);

/// The files of the World as far as it takes to see that they changed: how many, how large
/// together, and when the last was written.
pub(crate) type Print = (usize, u64, Option<SystemTime>);

/// What was seen, and what of it is new.
pub(crate) struct Look {
    /// The World, when its files changed.
    pub world: Option<(Print, Result<Bundle, String>)>,
    pub health: Health,
    /// Something was committed to the ledger. What is said in a piece of work shows on its page
    /// only, not in [`Look::ledger`].
    pub wrote: bool,
    /// The ledger, when it changed, and what is new in it.
    pub ledger: Option<Read>,
    /// What each piece of work is at, when that changed. A call that begins may change nothing
    /// else here: [`Snapshot`] knows of calls by the second, and of their number.
    pub doing: Option<Doing>,
    /// How the rules stand, when the World or the ledger changed.
    pub rules: Option<Weighed>,
    pub sea: Sea,
    /// Where the World's repository stands. `None`: it is in none.
    pub head: Option<Head>,
    /// Another process is answering the sovereign.
    pub elsewhere: bool,
    /// The last question it answers ([`Aside::ask`]).
    pub answers: u64,
}

pub(crate) struct Read {
    pub snap: Arc<Snapshot>,
    pub fresh: Vec<Fresh>,
    pub changed: Changed,
}

/// Looks, and remembers what it saw.
pub(crate) struct Eyes {
    world: PathBuf,
    history: History,
    print: Print,
    /// The World as it was when it could last be read.
    bundle: Bundle,
    reader: Reader,
    snap: Arc<Snapshot>,
    changed: Changed,
    doing: Doing,
}

impl Eyes {
    /// `print` and `bundle`: the World as it was last seen.
    pub fn new(world: &Path, print: Print, bundle: Bundle, ledger: &Path) -> Eyes {
        Eyes {
            world: world.to_owned(),
            history: History::new(world.to_owned()),
            print,
            bundle,
            reader: Reader::new(ledger),
            snap: Arc::default(),
            changed: Changed::default(),
            doing: Doing::new(),
        }
    }

    pub fn look(&mut self) -> Look {
        let mut print = fingerprint(&self.world);
        if print.0 == 0 && std::env::current_dir().is_err() {
            // a World that went away with its folder is not an empty one
            print = self.print;
        }
        let world = (print != self.print).then(|| {
            self.print = print;
            (print, load(&self.world).map_err(|e| e.to_string()))
        });
        if let Some((_, Ok(bundle))) = &world {
            self.bundle = bundle.clone();
        }
        let polled = self.reader.poll();
        let wrote = polled.is_some();
        let weigh = world.is_some() || wrote;
        let ledger = self.read(polled);
        let doing = wrote.then(|| self.goes_on()).flatten();
        let rules = (self.reader.conn().filter(|_| weigh))
            .and_then(|conn| Weighed::read(conn, &self.bundle));
        let path = self.reader.path();
        Look {
            world,
            health: self.reader.health.clone(),
            wrote,
            ledger,
            doing,
            rules,
            sea: Sea::look(path, &self.snap),
            head: self.history.head(),
            elsewhere: self.reader.answered_elsewhere(),
            answers: 0,
        }
    }

    fn read(&mut self, polled: Option<Snapshot>) -> Option<Read> {
        let snap = polled.filter(|snap| *snap != *self.snap)?;
        let fresh = arrivals(&self.snap, &snap);
        self.snap = Arc::new(snap);
        if let Some(conn) = self.reader.conn() {
            self.changed.read(conn, &self.snap.talk);
        }
        Some(Read {
            snap: self.snap.clone(),
            fresh,
            changed: self.changed.clone(),
        })
    }

    /// What each piece of work is at, if that is something else than when it was last looked at.
    fn goes_on(&mut self) -> Option<Doing> {
        let conn = self.reader.conn();
        let doing = conn.map_or_else(Doing::new, |conn| session::doing(conn, &self.snap));
        (doing != self.doing).then(|| {
            self.doing.clone_from(&doing);
            doing
        })
    }
}

/// The thread that looks.
pub(crate) const LEDGER: &str = "ledger";

/// Eyes on a thread of their own.
pub(crate) struct Aside {
    ask: Sender<u64>,
    asked: u64,
}

impl Aside {
    /// `told` hears of everything new.
    pub fn new(eyes: Eyes, told: Sender<Woke>) -> io::Result<Aside> {
        let (ask, asked) = channel();
        let to = told.clone();
        worker(LEDGER, told, move || watch(eyes, &asked, &to))?;
        Ok(Aside { ask, asked: 0 })
    }

    /// Has them look now. The look that answers has this number or a later one, and was begun
    /// after the question.
    pub fn ask(&mut self) -> u64 {
        self.asked += 1;
        // a thread that is gone has been told of
        let _ = self.ask.send(self.asked);
        self.asked
    }
}

fn watch(mut eyes: Eyes, asked: &Receiver<u64>, told: &Sender<Woke>) {
    // what was seen last, to say only what is new
    let mut last: Option<(Health, Sea, Option<Head>, bool)> = None;
    let mut round = Instant::now();
    let mut answers = 0;
    loop {
        let from = Instant::now();
        let mut look = eyes.look();
        look.answers = answers;
        let (health, sea, head) = (look.health.clone(), look.sea.clone(), look.head.clone());
        let now = (health, sea, head, look.elsewhere);
        let read = look.world.is_some() || look.wrote || look.rules.is_some();
        let news = read || last.as_ref() != Some(&now);
        if (news || answers > 0) && told.send(Woke::Look(Box::new(look))).is_err() {
            return;
        }
        last = Some(now);
        answers = 0;
        // a ledger that takes long to read is read less often: most of a core stays free
        let rest = ASK.max(from.elapsed() * 3);
        while answers == 0 {
            match asked.recv_timeout(rest) {
                Ok(n) => answers = asked.try_iter().last().unwrap_or(n),
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) if round.elapsed() >= ROUND => break,
                Err(RecvTimeoutError::Timeout) if eyes.reader.changed() => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        round = Instant::now();
    }
}

/// What `new` brings that `old` did not have: logbook entries, executions and runs, or ones that
/// ended, questions and changes to the World.
fn arrivals(old: &Snapshot, new: &Snapshot) -> Vec<Fresh> {
    // both newest last, or both newest first, so most are found at once
    let logged: BTreeSet<_> = old.log.iter().map(|e| e.id).collect();
    let execs: std::collections::BTreeMap<_, _> =
        old.execs.iter().map(|e| (e.id, e.status)).collect();
    let runs: std::collections::BTreeMap<_, _> =
        old.runs.iter().map(|r| (r.id, &r.ended_at)).collect();
    let mut fresh = Vec::new();
    let entries = new.log.iter().filter(|e| !logged.contains(&e.id));
    fresh.extend(entries.map(|e| Fresh::Entry(e.id)));
    let begun = new
        .execs
        .iter()
        .filter(|e| execs.get(&e.id) != Some(&e.status));
    fresh.extend(begun.map(|e| Fresh::Exec(e.id)));
    let ran = new
        .runs
        .iter()
        .filter(|r| runs.get(&r.id) != Some(&&r.ended_at));
    fresh.extend(ran.map(|r| Fresh::Run(r.id)));
    let asked = new
        .open_petitions()
        .filter(|p| old.petition(p.id).is_none());
    fresh.extend(asked.map(|p| Fresh::Petition(p.id)));
    let known = |id| old.proposals.iter().any(|o| o.id == id);
    let proposed = new.proposals.iter().filter(|p| !known(p.id));
    fresh.extend(proposed.map(|p| Fresh::Proposal(p.id)));
    fresh
}

/// The World at `root`. One that is not there yet is empty.
pub(crate) fn load(root: &Path) -> io::Result<Bundle> {
    match Bundle::load(root) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Bundle::empty(root)),
        loaded => loaded,
    }
}

pub(crate) fn fingerprint(root: &Path) -> Print {
    let mut acc = (0, 0, None);
    fn walk(dir: &Path, acc: &mut Print) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                walk(&e.path(), acc);
            } else {
                acc.0 += 1;
                acc.1 += meta.len();
                acc.2 = acc.2.max(meta.modified().ok());
            }
        }
    }
    walk(root, &mut acc);
    acc
}
