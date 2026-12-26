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

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{Local, Utc};
use theseus_crew::{Crew, Harbor, canonical_spec, model_alias, resolve};
use theseus_dream::spec::Mode;
use theseus_dream::{
    Allowance, DreamConfig, DreamError, DreamKeeper, KeeperHandle, Mind, Order, Stepped,
};
use theseus_fantasy::Practice;
use theseus_host::canon::Canon;
use theseus_host::ledger::{Ledger, PlankSet, kept};
use theseus_improve::{ExamSet, Repo, ScriptExaminee, Shipyard, Store};
use theseus_lang::{Lang, Phrase};
use theseus_night::{Auditor, RoleAuditor, Shipwright, install};
use theseus_tui::Reply;

use crate::budget::grouped;
use crate::config::Config;
use crate::words::{Came, Wrong, joined};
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
pub fn holder(db: &Path) -> Result<Option<Phrase>, Wrong> {
    // looking takes nothing and makes no lock file where nobody ever kept the ship
    if !kept(db) {
        return Ok(None);
    }
    let said = std::fs::read_to_string(lock_path(db)).unwrap_or_default();
    Ok(Some(match said.is_empty() {
        true => Phrase::of(|l| l.dream.another_process),
        false => said.into(),
    }))
}

fn lock_path(db: &Path) -> PathBuf {
    let mut name = db.file_name().unwrap_or_default().to_owned();
    name.push(".keeper");
    db.with_file_name(name)
}

/// Takes the helm for `by` (a command, said in the lock file), or says who holds it.
pub fn take(db: &Path, by: &str) -> Result<Result<Helm, Phrase>, Wrong> {
    let path = lock_path(db);
    let shown = |e: std::io::Error| Wrong::from(Phrase::at(path.display(), e));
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
                Phrase::of(|l| l.dream.another_process)
            } else {
                said.into()
            }))
        }
        Err(TryLockError::Error(e)) => Err(shown(e)),
    }
}

/// The `[dreaming]` table of the configuration; defaults where the file or a key is missing.
pub fn dream_config(config: &Config) -> Result<DreamConfig, String> {
    let read = |text: &str| {
        DreamConfig::from_toml(text).map_err(|e| match e {
            DreamError::Config(why) => why,
            e => e.to_string(),
        })
    };
    Ok(config.parse("dreaming", read)?.0)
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

/// Why the model that `[dreaming]` names cannot be used, without the name: what stands in a
/// settings file may be a key in the wrong place.
fn unusable(spec: &str, why: &str) -> Phrase {
    let name = spec.rsplit(['/', ':']).next().unwrap_or(spec);
    let hides = why.contains(name) && !crate::connect::ALIASES.contains(&spec);
    Phrase::of(|l| {
        l.dream.its_model(match hides {
            true => &l.dream.no_such_model,
            false => &why,
        })
    })
}

/// A role's models, in order, each ready for the dream; one that does not resolve is left out
/// and said.
fn minds(crew: &Crew, role: &str, ship: &Ship, notes: &mut Vec<Phrase>) -> Vec<Mind> {
    let Ok(role) = crew.role(role) else {
        notes.push(Phrase::of(|l| l.dream.no_role(&role)));
        return Vec::new();
    };
    role.chain()
        .iter()
        .filter_map(|spec| {
            canonical_spec(spec, &ship.world)
                .and_then(|spec| mind(&spec, ship.catalog.as_deref()))
                .map_err(|e| notes.push(Phrase::of(|l| l.dream.cannot_use(&role.name, &spec, &e))))
                .ok()
        })
        .collect()
}

/// The repository the World lives in.
fn repository(world: &Path) -> Result<PathBuf, Wrong> {
    let out = Process::new("git")
        .arg("-C")
        .arg(world)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|e| Phrase::from(format!("git: {e}")))?;
    if !out.status.success() {
        return Err(Phrase::of(|l| l.dream.no_repository(&world.display())).into());
    }
    Ok(PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

/// The night's shipwright: practice, the shipyard on the World's repository, the auditor.
fn shipwright(ship: &Ship, crew: &Crew, notes: &mut Vec<Phrase>) -> Result<Shipwright, Wrong> {
    let root = repository(&ship.world)?;
    let dir = root.join("keel/exam");
    if !dir.exists() {
        return Err(Phrase::of(|l| l.dream.no_exam(&dir.display())).into());
    }
    let exam =
        ExamSet::load(&dir).map_err(|e| Phrase::of(|l| l.dream.bad_exam(&dir.display(), &e)))?;
    let mut base = PlankSet::default();
    base.0.insert("binary".into(), BINARY.into());
    let examinee = ScriptExaminee::open(&ship.db, base).map_err(Wrong::from)?;
    let store = Store::open(&ship.db).map_err(Wrong::from)?;
    let mut yard = Shipyard::new(store, exam, Box::new(examinee));
    let repo = Repo::new(&root, LINE);
    match repo.head() {
        Ok(_) => yard.repo = Some(repo),
        Err(_) => notes.push(Phrase::of(|l| l.dream.no_line(&root.display(), &LINE))),
    }
    let auditor = minds(crew, "auditor", ship, notes);
    let auditor: Option<Box<dyn Auditor>> = if auditor.is_empty() {
        notes.push(Phrase::of(|l| l.dream.no_auditor).into());
        None
    } else {
        Some(Box::new(RoleAuditor {
            role: "auditor".into(),
            prompt: crew.role("auditor").map_err(Wrong::from)?.prompt.clone(),
            minds: auditor,
        }))
    };
    let practice = Practice::open(&ship.db).map_err(Wrong::from)?;
    Ok(Shipwright::new(practice, yard, auditor))
}

/// The keeper of `ship`, its mind set and the night installed, and notes on what it goes
/// without. Its futures are not `Send`: build it on the thread that runs it.
pub fn keeper(ship: &Ship) -> Result<(DreamKeeper, Vec<Phrase>), Wrong> {
    let config = dream_config(&ship.config)?;
    let canon = Canon::open(&ship.world)
        .map_err(|e| Wrong::from(e).with(|_, why| format!("{}: {why}", ship.world.display())))?;
    let crew = Crew::load(Some(canon.bundle()));
    let mut notes: Vec<Phrase> = crew
        .problems()
        .iter()
        .map(|(file, why)| Phrase::with(|lang| lang.dream.left_out(file, &why.is(lang))))
        .collect();
    let mind = match &config.model {
        Some(spec) => {
            let base = ship.config.path.parent().unwrap_or(Path::new("."));
            canonical_spec(spec, base)
                .and_then(|spec| mind(&spec, ship.catalog.as_deref()))
                .map_err(|e| notes.push(unusable(spec, &e)))
                .ok()
        }
        None => minds(&crew, "shipwright", ship, &mut notes)
            .into_iter()
            .next(),
    };
    let mut keeper =
        DreamKeeper::open(&ship.db, &ship.world, config, Utc::now()).map_err(Wrong::from)?;
    match mind {
        Some(mind) => keeper = keeper.with_mind(mind),
        None => notes.push(Phrase::of(|l| l.dream.no_reader).into()),
    }
    match shipwright(ship, &crew, &mut notes) {
        Ok(wright) => keeper = install(keeper, wright).map_err(Wrong::from)?,
        Err(e) => notes.push(e.with(|lang, why| lang.dream.no_change(&why)).why),
    }
    Ok((keeper, notes))
}

/// A keeper at work on a thread of this process.
pub struct Kept {
    pub handle: KeeperHandle,
    /// What the keeper goes without, and why.
    pub notes: Vec<Phrase>,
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
pub fn start(ship: &Ship, helm: Helm) -> Result<Kept, Wrong> {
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
                .map_err(Wrong::from)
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
                Stepped::Woke(r) => tell(Ok(Phrase::with(|lang| {
                    let tokens = crate::budget::within(r.spent, r.cap, lang);
                    lang.dream.looked_back(&r.run, &tokens)
                }))),
                Stepped::Yielded(phase) => tell(Ok(Phrase::with(|lang| {
                    lang.dream.stopped_at(&phase.said(lang))
                }))),
                Stepped::Awake => {}
            }));
            if let Err(e) = ran {
                tell(Err(Phrase::with(|lang| {
                    lang.dream.cannot_any_more(&e.said(lang))
                })));
            }
        })
        .map_err(Wrong::from)?;
    let (handle, notes) = rx.recv().map_err(|_| Phrase::of(|l| l.dream.died))??;
    let orders = handle.clone();
    let db = ship.db.clone();
    let heard = news.clone();
    thread::Builder::new()
        .name("orders".into())
        .spawn(move || {
            let store = match theseus_dream::Store::open(&db) {
                Ok(s) => s,
                Err(e) => {
                    let why = Phrase::with(|lang| format!("orders: {}", e.said(lang)));
                    return lock(&heard).push(Err(why));
                }
            };
            // An order is obeyed once: one that cannot be marked taken stops the taking.
            let taken = || -> Result<(), DreamError> {
                loop {
                    thread::sleep(Duration::from_millis(300));
                    for (id, order) in store.orders()? {
                        let said = match orders.obey(order) {
                            Ok(s) => s,
                            Err(why) => Phrase::with(|lang| lang.dream.not_done(&why.is(lang))),
                        };
                        store.took(id, &said)?;
                        lock(&heard).push(Ok(Phrase::with(|lang| {
                            lang.dream.from_elsewhere(&order.as_str(), &said.is(lang))
                        })));
                    }
                }
            };
            if let Err(e) = taken() {
                lock(&heard).push(Err(Phrase::with(|lang| lang.dream.deaf(&e.said(lang)))));
            }
        })
        .map_err(Wrong::from)?;
    Ok(Kept {
        handle,
        notes,
        news,
        _helm: helm,
    })
}

/// The keeper's side of the harbor: the first crew out asks Dreaming.tla's `CrewStart`, which
/// is refused while enough experience waits for a sleep and nobody is aboard; the last one back is
/// its `CrewEnd`.
pub struct Port {
    handle: KeeperHandle,
    at_sea: Mutex<usize>,
}

impl Port {
    pub fn new(handle: KeeperHandle) -> Port {
        Port {
            handle,
            at_sea: Mutex::new(0),
        }
    }
}

impl Harbor for Port {
    fn depart(&self) -> Result<(), Phrase> {
        let mut at_sea = lock(&self.at_sea);
        if *at_sea == 0 {
            self.handle.crew_start().map_err(|_| {
                let clock = self.handle.clock();
                Phrase::of(|l| l.dream.first(&clock.vars.pressure))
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
        *at_sea == 0 && !self.handle.crew_may_start()
    }
}

/// `theseus dream now|off|on`: given to the keeper in another process when one keeps the ship,
/// else obeyed here, by a keeper kept for this order alone. `now` then sleeps to the morning
/// report and applies what the dream prepared, and says both.
pub fn order(ship: &Ship, order: Order) -> Came {
    let helm = match take(&ship.db, &format!("dream {}", order.as_str()))? {
        Ok(helm) => helm,
        Err(holder) => return elsewhere(ship, order, &holder),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(Wrong::from)?;
    let (mut keeper, notes) = keeper(ship)?;
    let ledger = Ledger::open(&ship.db).map_err(Wrong::from)?;
    let before = ledger.logbook(None).map_err(Wrong::from)?.len();
    let said = keeper.handle().obey(order)?;
    let note = |n: &Phrase| Phrase::with(|lang| lang.dream.note(&n.is(lang)));
    let mut out: Vec<Phrase> = notes.iter().map(note).collect();
    out.push(said);
    runtime.block_on(async {
        // `off` and `on` are kept by a step; `now` sleeps, wakes, and once awake applies.
        let first = keeper.step(Utc::now()).await.map_err(Wrong::from)?;
        if let Stepped::Woke(_) = first {
            keeper.step(Utc::now()).await.map_err(Wrong::from)?;
        }
        if let Stepped::Yielded(phase) = first {
            out.push(Phrase::with(|lang| lang.dream.gave_way(&phase.said(lang))));
        }
        Ok::<(), Wrong>(())
    })?;
    drop(helm);
    let fresh = ledger.logbook(None).map_err(Wrong::from)?;
    if fresh.len() > before {
        let new = &fresh[before..];
        out.push(Phrase::with(|lang| {
            logbook::render(new, lang).trim_end().to_owned()
        }));
    }
    Ok(joined(&out, "\n"))
}

/// Leaves the order for the keeper of another process, and waits a while for what it said.
fn elsewhere(ship: &Ship, order: Order, holder: &Phrase) -> Came {
    let store = theseus_dream::Store::open(&ship.db).map_err(Wrong::from)?;
    let id = store
        .order(
            order,
            &format!("theseus dream (pid {})", std::process::id()),
        )
        .map_err(Wrong::from)?;
    let until = Instant::now() + PATIENCE;
    while Instant::now() < until {
        if let Some(said) = store.said(id).map_err(Wrong::from)? {
            return Ok(Phrase::with(|lang| {
                lang.dream.took_on(&holder.is(lang), &said.is(lang))
            }));
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(Phrase::with(|lang| {
        lang.dream.not_taken(&holder.is(lang), &PATIENCE.as_secs())
    }))
}

/// `/dream`: the same as [`status`], told to someone who has read no docs.
pub fn told(ship: &Ship) -> Came {
    let config = dream_config(&ship.config)?;
    let ledger =
        Ledger::open_existing(&ship.db)?.ok_or_else(|| Phrase::of(|l| l.dream.nothing_here))?;
    let clock = theseus_dream::clock(&ship.db, &config, Utc::now())?;
    let v = &clock.vars;
    let store = theseus_dream::Store::open_read_only(&ship.db)?;
    let last = match store {
        Some(store) => store.records()?.pop(),
        None => None,
    };
    let a = Allowance::today(&ledger, &config)?;
    let used = grouped(a.spent.tokens.total());
    let me = format!("(pid {})", std::process::id());
    let keeper = holder(&ship.db)?.filter(|h| !h.en().contains(&me));
    let next = clock.alarm_at.with_timezone(&Local);
    let next = next.format("%Y-%m-%d %H:%M");
    Ok(Phrase::with(|lang| {
        let t = &lang.dream;
        let mut out = vec![match v.off {
            true => t.told_off.to_owned(),
            false => t.told_on.to_owned(),
        }];
        match (v.mode, v.phase) {
            (Mode::Dreaming, _) => out.push(t.now.into()),
            (_, Some(_)) => out.push(t.called_away.into()),
            _ if v.off => {}
            _ if v.alarm => out.push(t.next_away.into()),
            _ => out.push(t.next_at(&next)),
        }
        if let Some(last) = &last {
            let at = theseus_tui::when::moment(&last.woke_at);
            out.push(t.last(&at, last.digested.len()));
        }
        let mut spent = match a.tokens {
            Some(most) => t.used_of(&used, &grouped(most)),
            None => t.used_some(&used),
        };
        if let Some(most) = a.cost {
            spent.push_str(&t.and_cost(a.spent.cost, most));
        }
        if a.unlimited() {
            spent.push_str(t.and_no_limit);
        }
        if a.exhausted() {
            spent.push_str(t.and_no_more);
        }
        out.push(spent + ".");
        out.extend(keeper.as_ref().map(|h| t.looks_after(&h.is(lang))));
        out.join("\n")
    }))
}

/// `theseus dream status`: who keeps the ship, the scheduler as the records leave it, what the
/// day's dreams may still spend, and the last dream. It only reads.
pub fn status(ledger: Ledger, db: &Path, config: &Config) -> Result<String, String> {
    let e = |e: theseus_dream::DreamError| e.to_string();
    let limits = crate::budget::Limits::read(config)?;
    let budgets = limits.holding(&ledger).map_err(|e| e.to_string())?;
    let config = dream_config(config)?;
    let clock = theseus_dream::clock(db, &config, Utc::now()).map_err(e)?;
    let (v, k) = (&clock.vars, &clock.constants);
    let ledger = ledger.supposing(budgets);
    let store = theseus_dream::Store::open_read_only(db).map_err(e)?;
    let mut out = Vec::new();
    out.push(match holder(db).map_err(|e| e.why.en().to_owned())? {
        Some(h) => format!("keeper    {}", h.en()),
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
            "last      {} woke at {} · spent {} · {:?} · {applied}",
            last.run,
            last.woke_at,
            crate::budget::within(last.spent, last.cap, Lang::En),
            last.outcome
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

    #[test]
    fn a_model_that_config_toml_names_in_vain_is_not_quoted() {
        let none = tempfile::tempdir().unwrap();
        let catalog = none.path().join("models.toml");
        std::fs::write(&catalog, "").unwrap();
        for spec in ["sk-misplaced", "x/sk-misplaced", "mock:sk-misplaced"] {
            let why = mind(spec, Some(&catalog)).err().unwrap();
            assert!(why.contains("sk-misplaced"), "{why}");
            let said = unusable(spec, &why);
            assert!(
                said.en().contains("config.toml: I know no such model"),
                "{said:?}"
            );
            assert!(!said.en().contains("sk-"), "{said:?}");
        }
        let said = unusable("deep", "models.toml, line 2: `deep` takes text in quotes");
        assert!(said.en().contains("line 2: `deep` takes"), "{said:?}");
    }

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

        // The user is aboard: what they start sails, however much waits to be digested.
        port.depart().unwrap();
        assert!(handle.clock().vars.crew);
        port.returned();

        handle.user_left();
        let refused = port.depart().unwrap_err();
        assert!(
            refused
                .en()
                .contains("I look back over the finished work before more starts (2 steps so far)"),
            "{refused:?}"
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
        assert!(held.en().starts_with("theseus watch (pid "), "{held:?}");
        assert_eq!(holder(&db).unwrap(), Some(held));
        drop(helm);
        assert_eq!(holder(&db).unwrap(), None);
    }
}
