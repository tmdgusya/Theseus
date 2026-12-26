//! The scheduler on a real clock: the spec's variables, the instant they describe, and when the
//! scheduled sleep comes next. [`should_sleep`] is the pure decision the keeper ticks.

use chrono::{DateTime, NaiveTime, TimeZone, Utc};
use theseus_lang::Phrase;

use crate::spec::{Action, Constants, Mode, Vars};

#[derive(Clone, Debug, PartialEq)]
pub struct Clock {
    pub constants: Constants,
    pub vars: Vars,
    /// The instant `vars` describes; `Tick` carries them forward.
    pub at: DateTime<Utc>,
    /// When `Alarm` is due next.
    pub alarm_at: DateTime<Utc>,
}

/// An action the spec does not enable in the current state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Dreaming.tla does not enable {} here", .0.name())]
pub struct Refused(pub Action);

/// Why `/dream now` cannot put Theseus to sleep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotNow {
    Dreaming,
    CrewSailing,
    Off,
    NothingToDigest,
}

impl NotNow {
    pub fn said(self) -> Phrase {
        Phrase::of(|l| match self {
            NotNow::Dreaming => l.dream.at_it,
            NotNow::CrewSailing => l.dream.work_under_way,
            NotNow::Off => l.dream.is_off,
            NotNow::NothingToDigest => l.dream.nothing_yet,
        })
    }
}

impl Clock {
    pub fn apply(&mut self, a: Action) -> Result<(), Refused> {
        self.vars = self.vars.next(&self.constants, a).ok_or(Refused(a))?;
        Ok(())
    }

    pub fn enabled(&self, a: Action) -> bool {
        self.vars.next(&self.constants, a).is_some()
    }

    /// Time passes up to `now`: `Tick` over the elapsed seconds, then `Alarm` if the scheduled time
    /// has come. `rearm` gives the scheduled time that follows a given one.
    pub fn advance(&mut self, now: DateTime<Utc>, rearm: impl Fn(DateTime<Utc>) -> DateTime<Utc>) {
        if now > self.at {
            let elapsed = u64::try_from((now - self.at).num_seconds()).unwrap_or(0);
            // Disabled once idle and since are both at their caps: time passing changes nothing.
            let _ = self.apply(Action::Tick { elapsed });
            self.at = now;
        }
        if self.alarm_at <= now {
            let _ = self.apply(Action::Alarm);
            while self.alarm_at <= now {
                self.alarm_at = rearm(self.alarm_at);
            }
        }
    }

    /// `/dream now`: the user steps away and the scheduled time is brought forward (`UserLeave`,
    /// `Alarm`, and `Tick` over the gap). Applied only when Theseus can then fall asleep, once a
    /// dream waiting to be applied is applied, so a refused request changes nothing.
    pub fn dream_now(&mut self) -> Result<(), NotNow> {
        let v = &self.vars;
        if v.mode == Mode::Dreaming {
            return Err(NotNow::Dreaming);
        }
        if v.crew {
            return Err(NotNow::CrewSailing);
        }
        if v.off {
            return Err(NotNow::Off);
        }
        if v.pressure == 0 {
            return Err(NotNow::NothingToDigest);
        }
        let mut c = self.clone();
        let _ = c.apply(Action::UserLeave);
        let _ = c.apply(Action::Alarm);
        let _ = c.apply(Action::Tick {
            elapsed: c.constants.gap,
        });
        *self = c;
        Ok(())
    }
}

/// Would Theseus fall asleep at `now`? The clock carried to `now`, then `CanSleep`.
pub fn should_sleep(clock: &Clock, now: DateTime<Utc>) -> bool {
    let mut c = clock.clone();
    c.advance(now, |t| t + chrono::Duration::days(1));
    c.vars.can_sleep(&c.constants)
}

/// The first `time`, local to `tz`, strictly after `after`. A local time that does not exist that
/// day (a DST gap) moves to the next day.
pub fn next_alarm<Tz: TimeZone>(after: DateTime<Utc>, time: NaiveTime, tz: &Tz) -> DateTime<Utc> {
    let mut day = after.with_timezone(tz).date_naive();
    loop {
        if let Some(t) = tz.from_local_datetime(&day.and_time(time)).earliest() {
            let t = t.with_timezone(&Utc);
            if t > after {
                return t;
            }
        }
        day = day.succ_opt().expect("the calendar goes on");
    }
}
