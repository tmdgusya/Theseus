//! `spec/Dreaming.tla`, transcribed. Variables, actions and properties keep the spec's names, so
//! a TLC counterexample reads directly against this file.
//!
//! Two kinds of difference, both listed here and nowhere else:
//!
//! - **Refinement.** The spec ticks time and budget by 1. Here `Tick { elapsed }` is `elapsed` unit
//!   Ticks at once (the spec's guard and caps make the two equal), and `DreamStep { cost }` spends
//!   what the phase cost, `1 ≤ cost ≤ Cap - spent`. With `elapsed = 1` and `cost = 1` the actions
//!   are the spec's, which the model test checks state for state against TLC.
//! - **Extensions** the spec leaves out: `Experience` (waking work that finished outside a crew
//!   voyage, the sovereign's own runs) and `/dream off` (`Off`, `On`, variable `off`, which also
//!   opens the port: `Shut`). None of them
//!   weakens an invariant; the model test drives them too.
//!
//! `arrivals` and `MaxArrivals` only bound model checking and live in the model test.

use serde::{Deserialize, Serialize};

/// Dreaming.tla CONSTANTS, in the units the keeper runs on: seconds for time, finished executions
/// for pressure, tokens for budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Constants {
    /// `IdleT`: this much idle time allows sleep.
    pub idle_t: u64,
    /// `Pressure`: this much experience (finished runs) must pile up.
    pub pressure: u32,
    /// `Gap`: minimum time between two sleeps.
    pub gap: u64,
    /// `Cap`: budget for one sleep.
    pub cap: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Awake,
    Dreaming,
}

/// A dream phase (`Phases`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Replay,
    Abstract,
    Rehearse,
    Anticipate,
    Report,
}

impl Phase {
    /// `Phases`, in order.
    pub const ALL: [Phase; 5] = [
        Phase::Replay,
        Phase::Abstract,
        Phase::Rehearse,
        Phase::Anticipate,
        Phase::Report,
    ];

    /// `NextPhase`.
    pub fn next(self) -> Phase {
        match self {
            Phase::Replay => Phase::Abstract,
            Phase::Abstract => Phase::Rehearse,
            Phase::Rehearse => Phase::Anticipate,
            Phase::Anticipate | Phase::Report => Phase::Report,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Replay => "replay",
            Phase::Abstract => "abstract",
            Phase::Rehearse => "rehearse",
            Phase::Anticipate => "anticipate",
            Phase::Report => "report",
        }
    }

    /// This phase and the ones after it, up to the report: what a jump to `report` from here cuts.
    pub fn and_rest(self) -> impl Iterator<Item = Phase> {
        Phase::ALL
            .into_iter()
            .filter(move |p| *p >= self && *p != Phase::Report)
    }
}

impl std::fmt::Display for Phase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// VARIABLES, without `arrivals`, plus the `/dream off` switch.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Vars {
    pub mode: Mode,
    /// Is the user (the sovereign) present.
    pub user: bool,
    /// Is a Crew sailing.
    pub crew: bool,
    /// Idle time, capped at `IdleT`.
    pub idle: u64,
    /// Runs finished since the last sleep, capped at `Pressure`.
    pub pressure: u32,
    /// The scheduled time has come.
    pub alarm: bool,
    /// Time since the last sleep, capped at `Gap`.
    pub since: u64,
    /// The dream phase; `None` is the spec's `"none"`: no dream in progress.
    pub phase: Option<Phase>,
    /// Budget spent in this sleep.
    pub spent: u64,
    /// Changes made by a dream wait to be applied.
    pub staged: bool,
    /// Flips on every plank replacement (the spec's 0/1).
    pub plank: bool,
    /// Work the user picked waits in port for the dream to end.
    pub waits: bool,
    /// Somebody keeps the dreams; `false` once the keeper has failed.
    pub kept: bool,
    /// Extension: `/dream off`. Theseus does not fall asleep, a dream in progress goes straight
    /// to its report, and a Crew no longer waits on pressure to start.
    pub off: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    UserArrive,
    UserLeave,
    CrewStart,
    /// The user picked work that has to wait for a dream, and lends it the helm.
    Pick,
    /// Nothing they picked waits any more.
    TakeBack,
    KeeperFails,
    CrewEnd,
    /// `Tick`, `elapsed` times.
    Tick {
        elapsed: u64,
    },
    Alarm,
    FallAsleep,
    /// `DreamStep`. While budget is left the phase just run cost `cost`, `1 ≤ cost ≤ Cap - spent`;
    /// once it is gone, `cost` is not read and the dream goes to its report.
    DreamStep {
        cost: u64,
    },
    Wake,
    Apply,
    /// Extension: waking executions finished outside a crew voyage.
    Experience {
        finished: u32,
    },
    /// Extension: `/dream off`.
    Off,
    /// Extension: `/dream on`.
    On,
}

impl Action {
    /// The spec's name for the action.
    pub fn name(self) -> &'static str {
        match self {
            Action::UserArrive => "UserArrive",
            Action::UserLeave => "UserLeave",
            Action::CrewStart => "CrewStart",
            Action::Pick => "Pick",
            Action::TakeBack => "TakeBack",
            Action::KeeperFails => "KeeperFails",
            Action::CrewEnd => "CrewEnd",
            Action::Tick { .. } => "Tick",
            Action::Alarm => "Alarm",
            Action::FallAsleep => "FallAsleep",
            Action::DreamStep { .. } => "DreamStep",
            Action::Wake => "Wake",
            Action::Apply => "Apply",
            Action::Experience { .. } => "Experience",
            Action::Off => "Off",
            Action::On => "On",
        }
    }
}

/// `Cap1(x, m)`, by `n`.
fn cap_add(x: u64, n: u64, m: u64) -> u64 {
    x.saturating_add(n).min(m)
}

impl Vars {
    /// `Init`.
    pub fn init(k: &Constants) -> Vars {
        Vars {
            mode: Mode::Awake,
            user: true,
            crew: false,
            idle: 0,
            pressure: 0,
            alarm: false,
            since: k.gap,
            phase: None,
            spent: 0,
            staged: false,
            plank: false,
            waits: false,
            kept: true,
            off: false,
        }
    }

    /// `Sailing`.
    pub fn sailing(&self) -> bool {
        self.user || self.crew
    }

    /// `Shut`: enough experience holds crews in port, as long as somebody can digest it.
    pub fn shut(&self, k: &Constants) -> bool {
        self.pressure == k.pressure && self.kept && !self.off
    }

    /// `CanSleep`: nobody is sailing, the gap has passed, and either the time has come or it is
    /// idle enough with enough piled up.
    pub fn can_sleep(&self, k: &Constants) -> bool {
        self.kept
            && self.mode == Mode::Awake
            && !self.sailing()
            && self.since == k.gap
            && !self.staged
            && !self.off
            && self.pressure > 0
            && (self.alarm || (self.idle == k.idle_t && self.pressure == k.pressure))
    }

    /// The state `a` leads to, or `None` where the spec does not enable `a`.
    pub fn next(&self, k: &Constants, a: Action) -> Option<Vars> {
        let mut n = self.clone();
        match a {
            Action::UserArrive => {
                if self.user || self.waits {
                    return None;
                }
                n.user = true;
                n.idle = 0;
                n.mode = Mode::Awake;
            }
            Action::UserLeave => {
                if !self.user {
                    return None;
                }
                n.user = false;
            }
            Action::CrewStart => {
                if self.crew || self.shut(k) {
                    return None;
                }
                n.crew = true;
                n.idle = 0;
                n.mode = Mode::Awake;
                n.waits = false;
            }
            Action::Pick => {
                if self.crew || !self.shut(k) || self.waits {
                    return None;
                }
                n.waits = true;
                n.user = false;
                n.alarm = true;
                n.since = k.gap;
            }
            Action::TakeBack => {
                if !self.waits {
                    return None;
                }
                n.waits = false;
            }
            Action::KeeperFails => {
                if !self.kept {
                    return None;
                }
                n.kept = false;
            }
            Action::CrewEnd => {
                if !self.crew {
                    return None;
                }
                n.crew = false;
                n.pressure = self.pressure.saturating_add(1).min(k.pressure);
            }
            Action::Tick { elapsed } => {
                let idle_grows = self.idle < k.idle_t && !self.sailing();
                if elapsed == 0 || !(idle_grows || self.since < k.gap) {
                    return None;
                }
                if !self.sailing() {
                    n.idle = cap_add(self.idle, elapsed, k.idle_t);
                }
                n.since = cap_add(self.since, elapsed, k.gap);
            }
            Action::Alarm => {
                if self.alarm {
                    return None;
                }
                n.alarm = true;
            }
            Action::FallAsleep => {
                if !self.can_sleep(k) {
                    return None;
                }
                n.mode = Mode::Dreaming;
                // A dream that yielded resumes where it stopped.
                n.phase = Some(self.phase.unwrap_or(Phase::Replay));
            }
            Action::DreamStep { cost } => {
                let phase = self.phase?;
                if !self.kept || self.mode != Mode::Dreaming || phase == Phase::Report {
                    return None;
                }
                if self.spent < k.cap && !self.off {
                    if cost == 0 || cost > k.cap - self.spent {
                        return None;
                    }
                    n.spent = self.spent + cost;
                    n.phase = Some(phase.next());
                } else {
                    n.phase = Some(Phase::Report);
                }
            }
            Action::Wake => {
                if !self.kept || self.mode != Mode::Dreaming || self.phase != Some(Phase::Report) {
                    return None;
                }
                n.mode = Mode::Awake;
                n.phase = None;
                n.spent = 0;
                n.pressure = 0;
                n.alarm = false;
                n.since = 0;
                n.idle = 0;
                n.staged = true;
            }
            Action::Apply => {
                if !(self.kept && self.staged && self.mode == Mode::Awake && !self.sailing()) {
                    return None;
                }
                n.staged = false;
                n.plank = !self.plank;
            }
            Action::Experience { finished } => {
                if finished == 0 || self.pressure == k.pressure {
                    return None;
                }
                n.pressure = self.pressure.saturating_add(finished).min(k.pressure);
            }
            Action::Off => {
                if self.off {
                    return None;
                }
                n.off = true;
            }
            Action::On => {
                if !self.off {
                    return None;
                }
                n.off = false;
            }
        }
        Some(n)
    }
}

/// `TypeOK`, for the variables that have ranges.
pub fn type_ok(v: &Vars, k: &Constants) -> bool {
    v.idle <= k.idle_t && v.pressure <= k.pressure && v.since <= k.gap && v.spent <= k.cap
}

/// `SailingMeansAwake`: if anyone is sailing, Theseus is awake.
pub fn sailing_means_awake(v: &Vars) -> bool {
    !v.sailing() || v.mode == Mode::Awake
}

/// `WaitingCallsTheDream`: while picked work waits, the dream it waits for has the helm and is due.
/// With `/dream off`, or no keeper, it waits for no dream.
pub fn waiting_calls_the_dream(v: &Vars, k: &Constants) -> bool {
    !v.waits || (!v.user && v.alarm) || v.pressure < k.pressure
}

/// `SleepsFirst`, on one step: no crew sails past a sleep that is due.
pub fn sleeps_first(before: &Vars, after: &Vars, k: &Constants) -> bool {
    before.crew || !after.crew || !before.shut(k)
}

/// `CalledDreamRunsOn`, on one step: what the user says does not call off the dream their work
/// waits for. `/dream off` does.
pub fn called_dream_runs_on(before: &Vars, after: &Vars) -> bool {
    let woke = before.mode == Mode::Dreaming && after.mode == Mode::Awake;
    !(woke && before.waits && before.kept && !before.off) || before.phase == Some(Phase::Report)
}

/// `DreamWithinBudget`: one sleep never exceeds its budget.
pub fn dream_within_budget(v: &Vars, k: &Constants) -> bool {
    v.spent <= k.cap
}

/// `NoSwapWhileSailing`, on one step: no plank replacement while sailing.
pub fn no_swap_while_sailing(before: &Vars, after: &Vars) -> bool {
    after.plank == before.plank || (!before.sailing() && before.mode == Mode::Awake)
}

/// `WakeOnlyAfterReport`, on one step: a sleep that ends on its own ends with a report.
pub fn wake_only_after_report(before: &Vars, after: &Vars) -> bool {
    !(before.mode == Mode::Dreaming && after.mode == Mode::Awake && !after.sailing())
        || before.phase == Some(Phase::Report)
}
