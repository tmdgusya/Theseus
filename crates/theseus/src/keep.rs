//! Keeping the ship: the dream keeper of a ledger, the night installed, run on a thread of its
//! own by whichever process keeps the ship. `theseus tui` keeps it while the bridge is open,
//! `theseus watch` keeps it headless, and `theseus dream` keeps it for one order when neither
//! runs. One keeper per ledger: a lock file beside the ledger says which process holds it, and
//! any other process reaches that keeper through orders in the ledger file.
//!
//! What the keeper needs comes from the World and its repository: the dream thinks with
//! `dreaming.model` or the shipwright's model; the night's exam set is `keel/exam` of the
//! repository the World lives in, hull changes land on its `theseus/hull` line and are gated by
//! `cargo test --workspace` and `spec/check.sh`; the auditor is the crew's `auditor` role on a
//! model of another provider than the candidate's author. What is missing, the keeper goes
//! without, and says so.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{Local, Utc};
use theseus_crew::{Crew, Harbor, Place, canonical_spec, model_alias, resolve};
use theseus_dream::spec::Mode;
use theseus_dream::{Allowance, DreamConfig, DreamKeeper, KeeperHandle, Mind, Order, Stepped};
use theseus_fantasy::Practice;
use theseus_host::canon::Canon;
use theseus_host::ledger::{Ledger, PlankSet, TaskId, kept};
use theseus_improve::{ExamSet, Repo, ScriptExaminee, Shipyard, Store};
use theseus_night::{Auditor, RoleAuditor, Shipwright, install};
use theseus_tui::Reply;

use crate::config::Config;
use crate::{BINARY, lock, logbook};

/// The repository line hull changes land on.
pub const LINE: &str = "theseus/hull";

/// How long `theseus dream now|off|on` waits for a keeper in another process to take its order.
const PATIENCE: Duration = Duration::from_secs(30);

/// Where a keeper keeps the ship.
#[derive(Clone)]
pub struct Ship {
    pub db: PathBuf,
    pub world: PathBuf,
    /// The configuration whose `[dreaming]` table is read.
    pub config: Config,
    pub catalog: Option<PathBuf>,
}

/// This process keeps the ship while it holds this.
pub struct Helm {
    _file: File,
}

/// Who keeps the ship, from outside: `None` when nobody does.
pub fn holder(db: &Path) -> Result<Option<String>, String> {
    // looking takes nothing and makes no lock file where nobody ever kept the ship
    if !kept(db) {
        return Ok(None);
    }
    let said = std::fs::read_to_string(lock_path(db)).unwrap_or_default();
    Ok(Some(match said.is_empty() {
        true => "another process".into(),
        false => said,
    }))
}

fn lock_path(db: &Path) -> PathBuf {
    let mut name = db.file_name().unwrap_or_default().to_owned();
    name.push(".keeper");
    db.with_file_name(name)
}

/// Takes the helm for `by` (a command, said in the lock file), or says who holds it.
pub fn take(db: &Path, by: &str) -> Result<Result<Helm, String>, String> {
    let path = lock_path(db);
    let shown = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(shown)?;
    // Whoever only looks holds it for an instant (`theseus_ledger::kept`); a keeper holds on.
    let mut taken = file.try_lock();
    for _ in 0..5 {
        if !matches!(taken, Err(TryLockError::WouldBlock)) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
        taken = file.try_lock();
    }
    match taken {
        Ok(()) => {
            file.set_len(0).map_err(shown)?;
            write!(file, "theseus {by} (pid {})", std::process::id()).map_err(shown)?;
            Ok(Ok(Helm { _file: file }))
        }
        Err(TryLockError::WouldBlock) => {
            let mut said = String::new();
            let _ = file.read_to_string(&mut said);
            Ok(Err(if said.is_empty() {
                "another process".into()
            } else {
                said
            }))
        }
        Err(TryLockError::Error(e)) => Err(shown(e)),
    }
}

/// The `[dreaming]` table of the configuration; defaults where the file or a key is missing.
pub fn dream_config(config: &Config) -> Result<DreamConfig, String> {
    let (table, source) = config.read("dreaming")?;
    DreamConfig::from_toml(&table.to_string()).map_err(|e| format!("{source}: {e}"))
}

/// A model, ready for the dream. A mock is named by the provider it stands in for, so two
/// mocks of two providers stay apart in signatures and planks.
fn mind(spec: &str, catalog: Option<&Path>) -> Result<Mind, String> {
    let r = resolve(spec, catalog, 0)?;
    let alias = if spec.starts_with("mock:") {
        r.reference.clone()
    } else {
        model_alias(spec)
    };
    Ok(Mind {
        client: r.client,
        model: r.model,
        alias,
    })
}

/// A role's models, in order, each ready for the dream; one that does not resolve is left out
/// and said.
fn minds(crew: &Crew, role: &str, ship: &Ship, notes: &mut Vec<String>) -> Vec<Mind> {
    let Ok(role) = crew.role(role) else {
        notes.push(format!("there is no {role} to dream with"));
        return Vec::new();
    };
    role.chain()
        .iter()
        .filter_map(|spec| {
            canonical_spec(spec, &ship.world)
                .and_then(|spec| mind(&spec, ship.catalog.as_deref()))
                .map_err(|e| notes.push(format!("the {} cannot use {spec}: {e}", role.name)))
                .ok()
        })
        .collect()
}

/// The repository the World lives in.
fn repository(world: &Path) -> Result<PathBuf, String> {
    let out = Process::new("git")
        .arg("-C")
        .arg(world)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("{} is in no git repository", world.display()));
    }
    Ok(PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

/// The night's shipwright: practice, the shipyard on the World's repository, the auditor.
fn shipwright(ship: &Ship, crew: &Crew, notes: &mut Vec<String>) -> Result<Shipwright, String> {
    let root = repository(&ship.world)?;
    let dir = root.join("keel/exam");
    if !dir.exists() {
        return Err(format!("no exam set in {} yet", dir.display()));
    }
    let exam = ExamSet::load(&dir)
        .map_err(|e| format!("no exam set to gate improvements at {}: {e}", dir.display()))?;
    let mut base = PlankSet::default();
    base.0.insert("binary".into(), BINARY.into());
    let examinee = ScriptExaminee::open(&ship.db, base).map_err(|e| e.to_string())?;
    let store = Store::open(&ship.db).map_err(|e| e.to_string())?;
    let mut yard = Shipyard::new(store, exam, Box::new(examinee));
    let repo = Repo::new(&root, LINE);
    match repo.head() {
        Ok(_) => yard.repo = Some(repo),
        Err(_) => notes.push(format!(
            "{} has no {LINE} line, so hull changes cannot be gated (git branch {LINE} makes one)",
            root.display()
        )),
    }
    let auditor = minds(crew, "auditor", ship, notes);
    let auditor: Option<Box<dyn Auditor>> = if auditor.is_empty() {
        notes.push("no model can check changes to my own program, so they wait".into());
        None
    } else {
        Some(Box::new(RoleAuditor {
            role: "auditor".into(),
            prompt: crew.role("auditor").map_err(|e| e.0)?.prompt.clone(),
            minds: auditor,
        }))
    };
    let practice = Practice::open(&ship.db).map_err(|e| e.to_string())?;
    Ok(Shipwright::new(practice, yard, auditor))
}

/// The keeper of `ship`, its mind set and the night installed, and notes on what it goes
/// without. Its futures are not `Send`: build it on the thread that runs it.
pub fn keeper(ship: &Ship) -> Result<(DreamKeeper, Vec<String>), String> {
    let config = dream_config(&ship.config)?;
    let canon = Canon::open(&ship.world).map_err(|e| format!("{}: {e}", ship.world.display()))?;
    let crew = Crew::load(Some(canon.bundle()));
    let mut notes: Vec<String> = crew
        .problems()
        .iter()
        .map(|p| format!("left out: {p}"))
        .collect();
    let mind = match &config.model {
        Some(spec) => {
            let base = ship.config.path.parent().unwrap_or(Path::new("."));
            canonical_spec(spec, base)
                .and_then(|spec| mind(&spec, ship.catalog.as_deref()))
                .map_err(|e| notes.push(format!("dreaming.model {spec}: {e}")))
                .ok()
        }
        None => minds(&crew, "shipwright", ship, &mut notes)
            .into_iter()
            .next(),
    };
    let mut keeper =
        DreamKeeper::open(&ship.db, &ship.world, config, Utc::now()).map_err(|e| e.to_string())?;
    match mind {
        Some(mind) => keeper = keeper.with_mind(mind),
        None => notes.push("no model reads the finished work, so it is only kept".into()),
    }
    match shipwright(ship, &crew, &mut notes) {
        Ok(wright) => keeper = install(keeper, wright).map_err(|e| e.to_string())?,
        Err(why) => notes.push(format!("no change to my own program is tried: {why}")),
    }
    Ok((keeper, notes))
}

/// A keeper at work on a thread of this process.
pub struct Kept {
    pub handle: KeeperHandle,
    /// What the keeper goes without, and why.
    pub notes: Vec<String>,
    /// What the keeper has to say, oldest first, until someone hears it.
    news: Arc<Mutex<Vec<Reply>>>,
    _helm: Helm,
}

impl Kept {
    pub fn news(&self) -> Vec<Reply> {
        std::mem::take(&mut *lock(&self.news))
    }
}

/// Keeps `ship` on a thread of its own until the process ends, and takes orders other
/// processes leave in the ledger.
pub fn start(ship: &Ship, helm: Helm) -> Result<Kept, String> {
    let news: Arc<Mutex<Vec<Reply>>> = Arc::default();
    let (tx, rx) = mpsc::channel();
    let heard = news.clone();
    let s = ship.clone();
    thread::Builder::new()
        .name("keeper".into())
        .spawn(move || {
            let built = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())
                .and_then(|rt| Ok((rt, keeper(&s)?)));
            let (runtime, (keeper, notes)) = match built {
                Ok(b) => b,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return;
                }
            };
            let _ = tx.send(Ok((keeper.handle(), notes)));
            let tell = |said: Reply| lock(&heard).push(said);
            let ran = runtime.block_on(keeper.run_with(|stepped| match stepped {
                Stepped::Woke(r) => tell(Ok(format!(
                    "I looked back over the finished work. What I learned is in the logbook. ({}, {} of {} tokens)",
                    r.run, r.spent, r.cap
                ))),
                Stepped::Yielded(phase) => tell(Ok(format!(
                    "I stopped looking back over finished work, at {phase}. I go on from there the next time you are away."
                ))),
                Stepped::Awake => {}
            }));
            if let Err(e) = ran {
                tell(Err(format!("I cannot look back over finished work any more until you open me again: {e}. Work starts without it.")));
            }
        })
        .map_err(|e| e.to_string())?;
    let (handle, notes) = rx
        .recv()
        .map_err(|_| "the keeper's thread died".to_string())??;
    let orders = handle.clone();
    let db = ship.db.clone();
    let heard = news.clone();
    thread::Builder::new()
        .name("orders".into())
        .spawn(move || {
            let store = match theseus_dream::Store::open(&db) {
                Ok(s) => s,
                Err(e) => return lock(&heard).push(Err(format!("orders: {e}"))),
            };
            // An order is obeyed once: one that cannot be marked taken stops the taking.
            let taken = || -> Result<(), theseus_dream::DreamError> {
                loop {
                    thread::sleep(Duration::from_millis(300));
                    for (id, order) in store.orders()? {
                        let said = match orders.obey(order) {
                            Ok(s) => s,
                            Err(s) => format!("not done: {s}"),
                        };
                        store.took(id, &said)?;
                        lock(&heard).push(Ok(format!(
                            "/dream {}, given in another window: {said}",
                            order.as_str()
                        )));
                    }
                }
            };
            if let Err(e) = taken() {
                lock(&heard).push(Err(format!(
                    "/dream given in another window does not reach me any more: {e}"
                )));
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Kept {
        handle,
        notes,
        news,
        _helm: helm,
    })
}

/// The keeper's side of the harbor: the first crew out asks Dreaming.tla's `CrewStart`, which
/// is refused while enough experience waits for a sleep; the last one back is its `CrewEnd`.
///
/// On the bridge, work the sovereign started waits in port instead of going back: it calls the
/// dream it waits for (`Pick`), and sails when that is over. Where nobody is at the helm
/// (`theseus watch`) a refusal stands, and the next round sails what is left.
pub struct Port {
    handle: KeeperHandle,
    at_sea: Mutex<usize>,
    /// `None`: nothing waits here.
    queue: Option<Queue>,
}

/// What waits in port, by its place.
type Queue = Arc<Mutex<BTreeMap<u64, Vec<TaskId>>>>;

impl Port {
    pub fn new(handle: KeeperHandle) -> Port {
        Port {
            handle,
            at_sea: Mutex::new(0),
            queue: None,
        }
    }

    /// The port of a bridge, where work waits.
    pub fn patient(handle: KeeperHandle) -> Port {
        Port {
            queue: Some(Queue::default()),
            ..Port::new(handle)
        }
    }

    /// Calls the dream that waiting work waits for, unless it was called already.
    fn call(&self, work: &[TaskId]) {
        let work: Vec<String> = work.iter().map(TaskId::to_string).collect();
        self.handle.pick(&work.join(", "));
    }
}

/// See [`Harbor::queue`].
struct Waiting {
    queue: Queue,
    place: u64,
    handle: KeeperHandle,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut queue = lock(&self.queue);
        queue.remove(&self.place);
        if queue.is_empty() {
            self.handle.take_back();
        }
    }
}

impl Harbor for Port {
    fn depart(&self) -> Result<(), String> {
        let mut at_sea = lock(&self.at_sea);
        if *at_sea == 0 {
            self.handle.crew_start().map_err(|_| {
                let clock = self.handle.clock();
                format!(
                    "I look back over the finished work before more starts ({} steps so far). /dream now (or theseus dream now) does it at once; /dream off lets work start without it",
                    clock.vars.pressure
                )
            })?;
        }
        *at_sea += 1;
        Ok(())
    }

    fn returned(&self) {
        let mut at_sea = lock(&self.at_sea);
        *at_sea = at_sea.saturating_sub(1);
        if *at_sea == 0 {
            self.handle.crew_ended();
        }
    }

    fn voyage_closed(&self, _: &str) {
        self.handle.voyage_closed();
    }

    fn shut(&self) -> bool {
        let at_sea = lock(&self.at_sea);
        if *at_sea > 0 || !self.handle.shut() {
            return false;
        }
        // Another crew may have sailed and filled the measure again before all that waited went.
        if let Some(queue) = &self.queue
            && let Some(first) = lock(queue).values().next()
        {
            self.call(first);
        }
        true
    }

    fn queue(&self, work: &[TaskId]) -> Option<Place> {
        let queue = self.queue.as_ref()?;
        let mut waiting = lock(queue);
        let place = waiting.keys().next_back().map_or(0, |last| last + 1);
        waiting.insert(place, work.to_vec());
        self.call(work);
        Some(Box::new(Waiting {
            queue: queue.clone(),
            place,
            handle: self.handle.clone(),
        }))
    }

    fn waiting(&self) -> Vec<TaskId> {
        let queue = self.queue.as_ref().map(|q| lock(q));
        queue.map_or_else(Vec::new, |q| q.values().flatten().copied().collect())
    }

    fn talks(&self) -> Option<Place> {
        Some(Box::new(self.handle.talks()))
    }
}

/// `theseus dream now|off|on`: given to the keeper in another process when one keeps the ship,
/// else obeyed here, by a keeper kept for this order alone. `now` then sleeps to the morning
/// report and applies what the dream prepared, and says both.
pub fn order(ship: &Ship, order: Order) -> Result<String, String> {
    let helm = match take(&ship.db, &format!("dream {}", order.as_str()))? {
        Ok(helm) => helm,
        Err(holder) => return elsewhere(ship, order, &holder),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let (mut keeper, notes) = keeper(ship)?;
    let ledger = Ledger::open(&ship.db).map_err(|e| e.to_string())?;
    let before = ledger.logbook(None).map_err(|e| e.to_string())?.len();
    let said = keeper.handle().obey(order)?;
    let mut out: Vec<String> = notes.iter().map(|n| format!("note: {n}")).collect();
    out.push(said);
    runtime.block_on(async {
        // `off` and `on` are kept by a step; `now` sleeps, wakes, and once awake applies.
        let first = keeper.step(Utc::now()).await.map_err(|e| e.to_string())?;
        if let Stepped::Woke(_) = first {
            keeper.step(Utc::now()).await.map_err(|e| e.to_string())?;
        }
        if let Stepped::Yielded(phase) = first {
            out.push(format!("the dream gave way at {phase}"));
        }
        Ok::<(), String>(())
    })?;
    drop(helm);
    let fresh = ledger.logbook(None).map_err(|e| e.to_string())?;
    if fresh.len() > before {
        out.push(logbook::render(&fresh[before..]).trim_end().to_owned());
    }
    Ok(out.join("\n"))
}

/// Leaves the order for the keeper of another process, and waits a while for what it said.
fn elsewhere(ship: &Ship, order: Order, holder: &str) -> Result<String, String> {
    let store = theseus_dream::Store::open(&ship.db).map_err(|e| e.to_string())?;
    let id = store
        .order(
            order,
            &format!("theseus dream (pid {})", std::process::id()),
        )
        .map_err(|e| e.to_string())?;
    let until = Instant::now() + PATIENCE;
    while Instant::now() < until {
        if let Some(said) = store.said(id).map_err(|e| e.to_string())? {
            return Ok(format!("{holder} looks after this and took it on: {said}"));
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(format!(
        "{holder} looks after this and has not taken it on in {}s; it does so when it looks next",
        PATIENCE.as_secs()
    ))
}

/// `/dream`: the same as [`status`], told to someone who has read no docs.
pub fn told(ship: &Ship) -> Result<String, String> {
    let e = |e: theseus_dream::DreamError| e.to_string();
    let config = dream_config(&ship.config)?;
    let ledger = Ledger::open_existing(&ship.db)
        .map_err(|e| e.to_string())?
        .ok_or("nothing has been started here yet")?;
    let clock = theseus_dream::clock(&ship.db, &config, Utc::now()).map_err(e)?;
    let v = &clock.vars;
    let store = theseus_dream::Store::open_read_only(&ship.db).map_err(e)?;
    let mut out = Vec::new();
    if v.off {
        out.push("Dreaming is off. /dream on turns it on.".into());
    } else {
        out.push(
            "Dreaming is on: while you are away I look back over finished work and note what is worth keeping."
                .into(),
        );
    }
    match (v.mode, v.phase) {
        (Mode::Dreaming, _) => out.push("I am at it now.".into()),
        (_, Some(_)) => out.push("I was called away from it, and go on with it next time.".into()),
        _ if v.off => {}
        _ if v.alarm => out.push("I do it next when you are away and no work is under way.".into()),
        _ => out.push(format!(
            "I do it next at {}, or sooner after much new work.",
            clock
                .alarm_at
                .with_timezone(&Local)
                .format("%Y-%m-%d %H:%M")
        )),
    }
    if let Some(store) = store
        && let Some(last) = store.records().map_err(e)?.pop()
    {
        let at = theseus_tui::when::moment(&last.woke_at);
        out.push(match last.digested.len() {
            1 => format!("The last time was {at}, over 1 step of work."),
            n => format!("The last time was {at}, over {n} steps of work."),
        });
    }
    let a = Allowance::today(&ledger, &config).map_err(e)?;
    let mut spent = format!(
        "It has used {} of the {} tokens it may use today",
        crate::budget::grouped(a.spent.tokens.total()),
        crate::budget::grouped(a.tokens)
    );
    if a.exhausted() {
        spent.push_str(", so it spends nothing more today");
    }
    out.push(spent + ".");
    match holder(&ship.db)? {
        Some(h) if !h.contains(&format!("(pid {})", std::process::id())) => {
            out.push(format!("{h} looks after this."));
        }
        _ => {}
    }
    Ok(out.join("\n"))
}

/// `theseus dream status`: who keeps the ship, the scheduler as the records leave it, what the
/// day's dreams may still spend, and the last dream. It only reads.
pub fn status(ledger: Ledger, db: &Path, config: &Config) -> Result<String, String> {
    let e = |e: theseus_dream::DreamError| e.to_string();
    let budgets = crate::budget::Limits::read(config)?.budgets;
    let config = dream_config(config)?;
    let clock = theseus_dream::clock(db, &config, Utc::now()).map_err(e)?;
    let (v, k) = (&clock.vars, &clock.constants);
    let ledger = ledger.supposing(budgets);
    let store = theseus_dream::Store::open_read_only(db).map_err(e)?;
    let mut out = Vec::new();
    out.push(match holder(db)? {
        Some(h) => format!("keeper    {h}"),
        None => "keeper    none: theseus tui or theseus watch keeps the ship; theseus dream now sleeps once".into(),
    });
    out.push(format!(
        "dreaming  {}{}",
        if v.off { "off" } else { "on" },
        match (v.mode, v.phase) {
            (Mode::Dreaming, Some(p)) => format!(" · dreaming, at {p}"),
            (_, Some(p)) =>
                format!(" · a dream gave way at {p} and resumes there at the next sleep"),
            _ => " · awake".into(),
        }
    ));
    out.push(format!(
        "pressure  {} of {} waking executions since the last dream{}",
        v.pressure,
        k.pressure,
        if v.pressure >= k.pressure {
            ": crews wait for a sleep"
        } else {
            ""
        }
    ));
    out.push(format!(
        "schedule  next at {}{}",
        clock
            .alarm_at
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M %Z"),
        if v.alarm {
            " · the last one is due"
        } else {
            ""
        }
    ));
    let a = Allowance::today(&ledger, &config).map_err(e)?;
    out.push(format!(
        "budget    {}",
        crate::budget::dreams(&a, config.budget_share)
    ));
    if let Some(store) = store
        && let Some(last) = store.records().map_err(e)?.pop()
    {
        let applied = if store.staged().map_err(e)? == Some(last.run) {
            "waits to be applied once nobody sails"
        } else {
            "applied"
        };
        out.push(format!(
            "last      {} woke at {} · spent {} of {} tokens · {:?} · {applied}",
            last.run, last.woke_at, last.spent, last.cap, last.outcome
        ));
    }
    Ok(out.join("\n") + "\n")
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use theseus_host::ledger::{NewExecution, NewRun, NewTask, Origin, Status, TaskStatus};
    use theseus_host::{Completion, RunOutcome};

    use super::*;

    /// A World and a ledger holding `n` finished waking executions.
    fn ship(n: u32) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let world = dir.path().join("world");
        std::fs::create_dir_all(&world).unwrap();
        std::fs::write(
            world.join("world.md"),
            "---\ntype: World\ntitle: Harbor\nstatus: stable\ntheseus:\n  vision: Sail on.\n---\n",
        )
        .unwrap();
        let db = dir.path().join("ledger.db");
        let ledger = Ledger::open(&db).unwrap();
        let task = ledger
            .create_task(&NewTask {
                title: "Build".into(),
                serves: "world.md".into(),
                status: TaskStatus::Active,
                parent: None,
                created_by: None,
            })
            .unwrap();
        let run = ledger
            .create_run(&NewRun {
                task,
                origin: Origin::Waking,
                role: "crew".into(),
                model: "mock".into(),
                plank_set: PlankSet::default(),
                world: None,
            })
            .unwrap();
        for call in 0..n {
            let e = ledger
                .create_call_execution(
                    run,
                    &format!("call-{call}"),
                    &NewExecution {
                        run_id: None,
                        code: "return 1;\n".into(),
                        origin: Origin::Waking,
                        plank_set: PlankSet::default(),
                        role: "crew".into(),
                        model: Some("mock".into()),
                    },
                )
                .unwrap();
            let done = RunOutcome::Done {
                completion: Completion::Return(json!(1)),
                console: Vec::new(),
            };
            ledger
                .finish(e, Status::Done, &serde_json::to_value(done).unwrap())
                .unwrap();
        }
        (dir, db, world)
    }

    #[test]
    fn the_first_crew_out_asks_the_keeper_and_the_last_one_back_ends_the_voyage() {
        let (_dir, db, world) = ship(2);
        let config = DreamConfig::from_toml("[dreaming]\nexecutions = 2\n").unwrap();
        let mut keeper = DreamKeeper::open(&db, &world, config, Utc::now()).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        // The keeper learns the waking experience at its next look.
        assert_eq!(
            runtime.block_on(keeper.step(Utc::now())).unwrap(),
            Stepped::Awake
        );
        let handle = keeper.handle();
        let port = Port::new(handle.clone());

        let refused = port.depart().unwrap_err();
        assert!(
            refused
                .contains("I look back over the finished work before more starts (2 steps so far)"),
            "{refused}"
        );
        assert!(!handle.clock().vars.crew);

        // Dreaming off: crews sail without. The second crew out does not ask again (the spec
        // refuses a CrewStart while a crew is at sea); only the last one back ends it.
        handle.obey(Order::Off).unwrap();
        port.depart().unwrap();
        port.depart().unwrap();
        assert!(handle.clock().vars.crew);
        port.returned();
        assert!(handle.clock().vars.crew, "one crew is still at sea");
        port.returned();
        assert!(!handle.clock().vars.crew);
    }

    #[test]
    fn one_process_keeps_a_ledger_and_the_others_hear_who() {
        let (_dir, db, _) = ship(0);
        assert_eq!(holder(&db).unwrap(), None);
        let helm = take(&db, "watch").unwrap().unwrap();
        let other = take(&db, "tui").unwrap();
        let held = other.err().expect("the ledger is kept already");
        assert!(held.starts_with("theseus watch (pid "), "{held}");
        assert_eq!(holder(&db).unwrap().as_deref(), Some(held.as_str()));
        drop(helm);
        assert_eq!(holder(&db).unwrap(), None);
    }
}
