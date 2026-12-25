//! The keeper: ticks the scheduler against the clock and the ledger, applies a finished dream once
//! nobody sails, and runs the dream when [`should_sleep`](crate::should_sleep) says so.
//!
//! The scheduler's state is shared with a [`KeeperHandle`], through which the TUI and the
//! Dispatcher report who is aboard. Every spec action, from either side, is applied under one
//! lock: the spec's interleaving, made literal. A dream does its work outside the lock and takes
//! it only to step; if the user or a Crew came aboard meanwhile, `DreamStep` and `Wake` are no
//! longer enabled and the dream yields, keeping its phase for the next sleep.
//!
//! The keeper holds SQLite connections across awaits, so its futures are not `Send`: run it on a
//! current-thread runtime or a `LocalSet`, as the `theseus` binary runs its loop.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::{DateTime, Local, Utc};
use theseus_ai::CancellationToken;
use theseus_canon::Canon;
use theseus_ledger::Ledger;
use tokio::sync::Notify;

use crate::DreamError;
use crate::anticipate::{Anticipate, NoRehearsal};
use crate::budget::Allowance;
use crate::clock::{Clock, NotNow, Refused, next_alarm};
use crate::config::DreamConfig;
use crate::habits::Abstract;
use crate::night::{Night, PhaseEnd};
use crate::replay::Replay;
use crate::spec::{Action, Mode, Phase, Vars};
use crate::step::{Cx, Done, Mind, Step};
use crate::store::{Current, Cut, CutReason, DreamRecord, Sailor, Store, Yield, stamp};
use crate::view::LedgerView;

/// Gives the scheduled sleep that follows a given one.
pub type Rearm = Arc<dyn Fn(DateTime<Utc>) -> DateTime<Utc> + Send + Sync>;

/// Applies what a finished dream staged (SelfImprove.tla decides what may be applied). It runs
/// in the dream's own `apply` execution, so what it does can be journaled there ([`Cx::call`]),
/// and the lines its summary holds go to the night watch, as a phase's do. It runs under the
/// scheduler's lock, only while nobody sails, so keep it short.
pub trait Applier {
    /// The crew role the `apply` execution runs as; it signs what the applier writes.
    fn role(&self) -> &str;
    /// `cx.earlier` holds what each phase of the dream reported.
    fn apply(&mut self, cx: &mut Cx<'_>, record: &DreamRecord) -> Result<Done, DreamError>;
}

/// The default: a dream's briefings and procedure candidates go live by being marked applied.
pub struct MarkApplied;

impl Applier for MarkApplied {
    fn role(&self) -> &str {
        "navigator"
    }

    fn apply(&mut self, _: &mut Cx<'_>, _: &DreamRecord) -> Result<Done, DreamError> {
        Ok(Done::default())
    }
}

struct Inner {
    clock: Clock,
    /// Cancelled when someone comes aboard during a dream.
    preempt: CancellationToken,
    /// The sovereign lent the helm to the dream their work waits for ([`KeeperHandle::pick`]).
    lent: bool,
    /// Answers under way that the scheduler does not count as a crew.
    talks: usize,
}

/// An answer is being given: no plank is swapped until this is dropped.
pub struct Talks(Arc<Shared>);

impl Drop for Talks {
    fn drop(&mut self) {
        self.0.lock().talks -= 1;
        self.0.wake.notify_one();
    }
}

struct Shared {
    inner: Mutex<Inner>,
    wake: Notify,
    stop: AtomicBool,
    rearm: Rearm,
    /// The ledger, so `/dream off|on` is in force there before it is answered.
    ledger: PathBuf,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the sovereign may tell the keeper: `/dream now`, `/dream off`, `/dream on`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Now,
    Off,
    On,
}

impl Order {
    pub fn as_str(self) -> &'static str {
        match self {
            Order::Now => "now",
            Order::Off => "off",
            Order::On => "on",
        }
    }
}

impl std::str::FromStr for Order {
    type Err = String;

    fn from_str(s: &str) -> Result<Order, String> {
        match s {
            "now" => Ok(Order::Now),
            "off" => Ok(Order::Off),
            "on" => Ok(Order::On),
            _ => Err(format!("/dream {s}: not now, off or on")),
        }
    }
}

/// What one keeper step did.
#[derive(Debug, Clone, PartialEq)]
pub enum Stepped {
    /// Theseus stayed awake.
    Awake,
    /// A dream ran to its report and Theseus woke.
    Woke(Box<DreamRecord>),
    /// The dream gave way at this phase; it resumes there at the next sleep.
    Yielded(Phase),
}

/// How the TUI, the Dispatcher and the user's commands reach the keeper.
#[derive(Clone)]
pub struct KeeperHandle {
    shared: Arc<Shared>,
}

impl KeeperHandle {
    /// Applies `a` at `now`: time passes first, then the action. Someone coming aboard also
    /// interrupts a dream in progress.
    pub fn act(&self, now: DateTime<Utc>, a: Action) -> Result<(), Refused> {
        let mut inner = self.shared.lock();
        inner.clock.advance(now, &*self.shared.rearm);
        inner.clock.apply(a)?;
        if matches!(a, Action::UserArrive | Action::CrewStart) {
            inner.preempt.cancel();
        }
        drop(inner);
        self.shared.wake.notify_one();
        Ok(())
    }

    /// The sovereign is at the helm. A dream in progress yields.
    pub fn user_arrived(&self) {
        let _ = self.act(Utc::now(), Action::UserArrive);
    }

    pub fn user_left(&self) {
        let _ = self.act(Utc::now(), Action::UserLeave);
    }

    /// The Dispatcher asks before it launches a Crew. Refused when enough experience has piled
    /// up: Theseus sleeps first. A dream in progress yields to the Crew.
    pub fn crew_start(&self) -> Result<(), Refused> {
        self.act(Utc::now(), Action::CrewStart)
    }

    /// The sovereign started work that the port keeps in: `by` waits, and a dream is called for
    /// it at once. Calling again while something waits changes nothing.
    pub fn pick(&self, by: &str) {
        if self.act(Utc::now(), Action::Pick).is_ok() {
            self.shared.lock().lent = true;
            // Who called it goes on record; the dream does not depend on that.
            let _ = Store::open(&self.shared.ledger).and_then(|s| s.called(by));
        }
    }

    /// Nothing the sovereign started waits any more.
    pub fn take_back(&self) {
        let _ = self.act(Utc::now(), Action::TakeBack);
    }

    /// Nothing waits any more for the dream the helm was lent to, so it can be taken back. Says
    /// so once.
    pub fn helm_back(&self) -> bool {
        let mut inner = self.shared.lock();
        let back = inner.lent && !inner.clock.vars.waits;
        inner.lent &= !back;
        back
    }

    /// An answer begins that no crew stands for.
    pub fn talks(&self) -> Talks {
        self.shared.lock().talks += 1;
        Talks(self.shared.clone())
    }

    /// A crew would be kept in port now.
    pub fn shut(&self) -> bool {
        let inner = self.shared.lock();
        inner.clock.vars.shut(&inner.clock.constants)
    }

    pub fn crew_ended(&self) {
        let _ = self.act(Utc::now(), Action::CrewEnd);
    }

    /// A Voyage closed: enough experience on its own.
    pub fn voyage_closed(&self) {
        let pressure = self.shared.lock().clock.constants.pressure;
        let _ = self.act(Utc::now(), Action::Experience { finished: pressure });
    }

    /// `/dream now`.
    pub fn dream_now(&self) -> Result<(), NotNow> {
        self.dream_now_at(Utc::now())
    }

    pub fn dream_now_at(&self, now: DateTime<Utc>) -> Result<(), NotNow> {
        let mut inner = self.shared.lock();
        inner.clock.advance(now, &*self.shared.rearm);
        inner.clock.dream_now()?;
        drop(inner);
        self.shared.wake.notify_one();
        Ok(())
    }

    /// `/dream off`. A dream in progress goes straight to its report.
    pub fn dream_off(&self) {
        let _ = self.act(Utc::now(), Action::Off);
    }

    /// `/dream on`.
    pub fn dream_on(&self) {
        let _ = self.act(Utc::now(), Action::On);
    }

    /// `/dream now`, `/dream off` or `/dream on`, from wherever it was given: what came of it,
    /// in words.
    pub fn obey(&self, order: Order) -> Result<String, String> {
        match order {
            Order::Now => self
                .dream_now()
                .map(|()| {
                    "I look back over the finished work now. What I learn goes into the logbook."
                        .into()
                })
                .map_err(|e| e.to_string()),
            Order::Off => {
                let was = self.clock().vars;
                self.dream_off();
                self.switch(true)?;
                Ok(match (was.off, was.mode) {
                    (true, _) => "Dreaming was off already.".into(),
                    (false, Mode::Dreaming) => {
                        "Dreaming is off. The dream under way only writes its report.".into()
                    }
                    (false, Mode::Awake) => {
                        "Dreaming is off. I do not look back over finished work while you are away."
                            .into()
                    }
                })
            }
            Order::On => {
                let was = self.clock().vars.off;
                self.dream_on();
                self.switch(false)?;
                Ok(if was {
                    "Dreaming is on. While you are away I look back over finished work.".into()
                } else {
                    "Dreaming was on already.".into()
                })
            }
        }
    }

    /// Writes the `/dream off` switch to the ledger, so whoever reads it after the answer reads
    /// the switch the answer says.
    fn switch(&self, off: bool) -> Result<(), String> {
        Store::open(&self.shared.ledger)
            .and_then(|store| store.set_off(off))
            .map_err(|e| format!("the switch was not written: {e}"))
    }

    /// The scheduler as it stands.
    pub fn clock(&self) -> Clock {
        self.shared.lock().clock.clone()
    }

    /// Ends [`DreamKeeper::run`] after its current step.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.wake.notify_one();
    }
}

pub struct DreamKeeper {
    shared: Arc<Shared>,
    night: Night,
    applier: Box<dyn Applier>,
    /// When the last dream woke, and how many waking executions had finished since then at the
    /// last look: the baseline for new experience.
    last_wake: Option<String>,
    seen: u64,
}

/// However the keeper ends, by an error or a panic too, nothing waits for a dream it will not have.
impl Drop for DreamKeeper {
    fn drop(&mut self) {
        let _ = self.shared.lock().clock.apply(Action::KeeperFails);
    }
}

fn elapsed(from: &str, now: DateTime<Utc>) -> Option<u64> {
    let from = DateTime::parse_from_rfc3339(from).ok()?.with_timezone(&Utc);
    u64::try_from((now - from).num_seconds()).ok()
}

/// The scheduler as the records leave it.
struct Standing {
    clock: Clock,
    rearm: Rearm,
    last_wake: Option<String>,
    seen: u64,
}

impl Standing {
    /// `store` is `None` where nothing was ever dreamt.
    fn read(
        store: Option<&Store>,
        view: &LedgerView,
        config: &DreamConfig,
        now: DateTime<Utc>,
    ) -> Result<Standing, DreamError> {
        let mut constants = config.constants()?;
        let time = config.time;
        let rearm: Rearm = Arc::new(move |t| next_alarm(t, time, &Local));
        let last_wake = store.map(Store::last_wake).transpose()?.flatten();
        let current = store.map(Store::current).transpose()?.flatten();
        if let Some(c) = &current {
            // A dream keeps the cap it fell asleep with, and the budget it has spent.
            constants.cap = c.cap.max(c.spent);
        }
        let seen = view.finished_after(last_wake.as_deref())?;
        let mut vars = Vars::init(&constants);
        vars.since = last_wake
            .as_deref()
            .and_then(|w| elapsed(w, now))
            .map_or(constants.gap, |s| s.min(constants.gap));
        vars.pressure = u32::try_from(seen)
            .unwrap_or(u32::MAX)
            .min(constants.pressure);
        vars.staged = store.map(Store::staged).transpose()?.flatten().is_some();
        vars.plank = store.map(Store::applied_count).transpose()?.unwrap_or(0) % 2 == 1;
        vars.off = !config.enabled || store.map(Store::off).transpose()?.unwrap_or(false);
        vars.phase = current.as_ref().map(|c| c.phase);
        vars.spent = current.as_ref().map_or(0, |c| c.spent);
        let since_wake = last_wake
            .as_deref()
            .and_then(|w| DateTime::parse_from_rfc3339(w).ok())
            .map_or(now, |w| w.with_timezone(&Utc));
        let mut alarm_at = rearm(since_wake);
        if alarm_at <= now {
            vars.alarm = true;
            while alarm_at <= now {
                alarm_at = rearm(alarm_at);
            }
        }
        let clock = Clock {
            constants,
            vars,
            at: now,
            alarm_at,
        };
        Ok(Standing {
            clock,
            rearm,
            last_wake,
            seen,
        })
    }
}

/// The scheduler of the ledger at `ledger` as a keeper opened now would find it. It only reads.
pub fn clock(ledger: &Path, config: &DreamConfig, now: DateTime<Utc>) -> Result<Clock, DreamError> {
    let store = Store::open_read_only(ledger)?;
    let view = LedgerView::open(ledger)?;
    Ok(Standing::read(store.as_ref(), &view, config, now)?.clock)
}

impl DreamKeeper {
    /// Opens the keeper on the ledger at `ledger` and the World at `world`. The scheduler starts
    /// from what the records say: the user aboard (the spec's `Init`), time and experience since
    /// the last dream, a finished dream not yet applied, a dream that yielded and its phase.
    pub fn open(
        ledger: &Path,
        world: &Path,
        config: DreamConfig,
        now: DateTime<Utc>,
    ) -> Result<DreamKeeper, DreamError> {
        let ledger_conn = Ledger::open(ledger)?;
        let store = Store::open(ledger)?;
        let view = LedgerView::open(ledger)?;
        let Standing {
            clock,
            rearm,
            last_wake,
            seen,
        } = Standing::read(Some(&store), &view, &config, now)?;
        let mut steps: BTreeMap<Phase, Box<dyn Step>> = BTreeMap::new();
        for step in [
            Box::new(Replay) as Box<dyn Step>,
            Box::new(Abstract),
            Box::new(NoRehearsal),
            Box::new(Anticipate),
        ] {
            steps.insert(step.phase(), step);
        }
        Ok(DreamKeeper {
            shared: Arc::new(Shared {
                inner: Mutex::new(Inner {
                    clock,
                    preempt: CancellationToken::new(),
                    lent: false,
                    talks: 0,
                }),
                wake: Notify::new(),
                stop: AtomicBool::new(false),
                ledger: ledger.to_path_buf(),
                rearm,
            }),
            night: Night {
                ledger: ledger_conn,
                store,
                view,
                world: std::fs::canonicalize(world)?,
                mind: None,
                steps,
                config,
            },
            applier: Box::new(MarkApplied),
            last_wake,
            seen,
        })
    }

    /// The model the dream thinks with. Without one, Replay writes the evidence without a reading.
    pub fn with_mind(mut self, mind: Mind) -> Self {
        self.night.mind = Some(mind);
        self
    }

    /// Replaces the step of its phase: how the fantasy and self-improvement crates plug in
    /// Rehearse. Report cannot be replaced.
    pub fn with_step(mut self, step: Box<dyn Step>) -> Result<Self, DreamError> {
        if step.phase() == Phase::Report {
            return Err(DreamError::NoStep(Phase::Report));
        }
        self.night.steps.insert(step.phase(), step);
        Ok(self)
    }

    pub fn with_applier(mut self, applier: Box<dyn Applier>) -> Self {
        self.applier = applier;
        self
    }

    pub fn handle(&self) -> KeeperHandle {
        KeeperHandle {
            shared: self.shared.clone(),
        }
    }

    pub fn store(&self) -> &Store {
        &self.night.store
    }

    /// Ticks until [`KeeperHandle::stop`]: every `dreaming.tick`, and at once when the handle
    /// reports a change.
    pub async fn run(self) -> Result<(), DreamError> {
        self.run_with(|_| {}).await
    }

    /// [`DreamKeeper::run`], telling `heard` what each step did.
    pub async fn run_with(mut self, mut heard: impl FnMut(&Stepped)) -> Result<(), DreamError> {
        let mut every = tokio::time::interval(self.night.config.tick);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            if self.shared.stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            tokio::select! {
                _ = every.tick() => {}
                _ = self.shared.wake.notified() => {}
            }
            if self.shared.stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            heard(&self.step(Utc::now()).await?);
        }
    }

    /// One tick at `now`: new waking experience from the ledger, time, the alarm; then `Apply`
    /// if a finished dream waits and nobody sails, and `FallAsleep` and the dream if it can.
    pub async fn step(&mut self, now: DateTime<Utc>) -> Result<Stepped, DreamError> {
        let finished = self.night.view.finished_after(self.last_wake.as_deref())?;
        let fresh = finished.saturating_sub(self.seen);
        self.seen = finished;
        let asleep = {
            let shared = self.shared.clone();
            let mut inner = shared.lock();
            inner.clock.advance(now, &*shared.rearm);
            if fresh > 0 {
                let finished = u32::try_from(fresh).unwrap_or(u32::MAX);
                let _ = inner.clock.apply(Action::Experience { finished });
            }
            if self.night.store.off()? != inner.clock.vars.off {
                self.night.store.set_off(inner.clock.vars.off)?;
            }
            if inner.talks == 0 && inner.clock.enabled(Action::Apply) {
                if let Some(run) = self.night.store.staged()? {
                    let record = self
                        .night
                        .store
                        .record(run)?
                        .ok_or_else(|| DreamError::Call(format!("no record of {run}")))?;
                    self.night.apply(self.applier.as_mut(), &record)?;
                    self.night.store.applied(run, &stamp(now))?;
                }
                inner.clock.apply(Action::Apply)?;
            }
            if inner.clock.enabled(Action::FallAsleep) {
                // A new dream may spend what is left of the day's dream allowance, and nothing
                // if it is gone: it goes straight to its report. One that gave way keeps its cap.
                inner.clock.constants.cap = match self.night.store.current()? {
                    Some(c) => c.cap.max(c.spent),
                    None => Allowance::today(&self.night.ledger, &self.night.config)?.left(),
                };
                inner.clock.apply(Action::FallAsleep)?;
                inner.preempt = CancellationToken::new();
            }
            inner.clock.vars.mode == Mode::Dreaming
        };
        if asleep {
            self.dream(now).await
        } else {
            Ok(Stepped::Awake)
        }
    }

    /// The dream itself, from wherever it stands until it wakes or yields.
    async fn dream(&mut self, now: DateTime<Utc>) -> Result<Stepped, DreamError> {
        let canon = Canon::open(&self.night.world)?;
        let (preempt, cap) = {
            let inner = self.shared.lock();
            (inner.preempt.clone(), inner.clock.constants.cap)
        };
        let mut current = self.night.open(&canon, now, cap)?;
        loop {
            // The ledger is the account: once the day's dream allowance or the day's budget is
            // gone, the sleep's cap shrinks to what it spent and the dream goes to its report.
            if Allowance::today(&self.night.ledger, &self.night.config)?.exhausted() {
                let mut inner = self.shared.lock();
                let spent = inner.clock.vars.spent;
                if inner.clock.constants.cap > spent {
                    inner.clock.constants.cap = spent;
                    current.cap = spent;
                }
            }
            let (vars, cap) = {
                let inner = self.shared.lock();
                (inner.clock.vars.clone(), inner.clock.constants.cap)
            };
            let phase = vars.phase.unwrap_or(Phase::Replay);
            if vars.mode != Mode::Dreaming {
                return self.gave_way(&mut current, &vars);
            }
            if phase == Phase::Report {
                let record = self.night.report(&canon, &current, now)?;
                let shared = self.shared.clone();
                let mut inner = shared.lock();
                if inner.clock.vars.mode != Mode::Dreaming {
                    continue;
                }
                self.night.store.wake(&record)?;
                inner.clock.apply(Action::Wake)?;
                self.last_wake = Some(record.woke_at.clone());
                self.seen = self.night.view.finished_after(self.last_wake.as_deref())?;
                return Ok(Stepped::Woke(Box::new(record)));
            }
            let run_it = vars.spent < cap && !vars.off;
            let cost = if run_it {
                match self
                    .night
                    .run_phase(&canon, &current, phase, &preempt)
                    .await?
                {
                    PhaseEnd::Yielded => continue,
                    PhaseEnd::Done { cost } => cost,
                }
            } else {
                0
            };
            let shared = self.shared.clone();
            let mut inner = shared.lock();
            if inner.clock.vars.mode != Mode::Dreaming {
                continue;
            }
            inner.clock.apply(Action::DreamStep { cost })?;
            let now_at = inner.clock.vars.phase.unwrap_or(Phase::Report);
            let skipped_from = if run_it { phase.next() } else { phase };
            if now_at == Phase::Report && skipped_from != Phase::Report {
                let reason = if inner.clock.vars.off {
                    CutReason::Off
                } else {
                    CutReason::Budget
                };
                current.cut.extend(skipped_from.and_rest().map(|p| Cut {
                    phase: p,
                    what: format!("{p} did not run"),
                    reason,
                }));
            }
            current.phase = now_at;
            current.spent = inner.clock.vars.spent;
            self.night.store.save_current(&current)?;
        }
    }

    fn gave_way(&mut self, current: &mut Current, vars: &Vars) -> Result<Stepped, DreamError> {
        let phase = vars.phase.unwrap_or(current.phase);
        current.yields.push(Yield {
            at: stamp(Utc::now()),
            phase,
            to: if vars.user {
                Sailor::User
            } else {
                Sailor::Crew
            },
        });
        self.night.store.save_current(current)?;
        Ok(Stepped::Yielded(phase))
    }
}
