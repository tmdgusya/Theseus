//! `dreaming.*`: when Theseus sleeps and what dreams may spend, if the user limits that
//! (world/architecture/dreaming.md §2), plus the knobs of the phases.

use std::time::Duration;

use chrono::NaiveTime;
use serde::Deserialize;

use crate::DreamError;
use crate::spec::Constants;

#[derive(Clone, Debug, PartialEq)]
pub struct DreamConfig {
    /// `dreaming.time`: the scheduled sleep, local time.
    pub time: NaiveTime,
    /// `dreaming.idle`: idle this long, with enough experience, allows sleep.
    pub idle: Duration,
    /// `dreaming.executions`: this many finished waking executions is enough experience. A closed
    /// Voyage is enough on its own.
    pub executions: u32,
    /// `dreaming.gap`: minimum time between two sleeps.
    pub gap: Duration,
    /// `dreaming.daily_budget`: the day's budget in tokens that dreams have a share of, when the
    /// ledger's `[budget]` caps no daily tokens. `None`: the user set none, and dreams have no
    /// limit in tokens.
    pub daily_budget: Option<u64>,
    /// `dreaming.budget_share`: the part of a limit the user set on the day that the day's dreams
    /// may spend.
    pub budget_share: f64,
    /// `dreaming.model`: the model the dream thinks with, as `theseus run --model` names one.
    /// `None`: the shipwright crew role's.
    pub model: Option<String>,
    /// `dreaming.enabled`: `false` is `/dream off` from the start.
    pub enabled: bool,
    /// How often the keeper looks at the clock and the ledger.
    pub tick: Duration,
    /// Replay: a cluster seen this many times is a Risk rather than an Observation.
    pub risk_after: usize,
    /// Replay: where proposed Observations and Risks go in the World.
    pub observations_dir: String,
    /// Abstract: a script shape done this many times is a procedure candidate.
    pub repeats: usize,
    /// Abstract: shapes at least this similar (Jaccard over 3-grams) are the same habit.
    pub similarity: f64,
    /// Anticipate: how many of the next Tasks get a briefing.
    pub anticipate: usize,
    /// Output cap of one model request in a dream.
    pub max_output: u32,
}

impl Default for DreamConfig {
    fn default() -> Self {
        DreamConfig {
            time: NaiveTime::from_hms_opt(3, 0, 0).expect("03:00 is a time"),
            idle: Duration::from_secs(30 * 60),
            executions: 20,
            gap: Duration::from_secs(6 * 3600),
            daily_budget: None,
            budget_share: 0.10,
            model: None,
            enabled: true,
            tick: Duration::from_secs(60),
            risk_after: 3,
            observations_dir: "observations".into(),
            repeats: 3,
            similarity: 0.85,
            anticipate: 5,
            max_output: 1024,
        }
    }
}

/// What `dreaming.budget_share` is a share of where it is set and no budget of the day is: whoever
/// wrote only the share limited their dreams, and what they wrote still means what it did.
const SHARED: u64 = 2_000_000;

const HH_MM: &str = "takes a time as HH:MM, such as 03:30";

/// The names of the `[dreaming]` table, and what is said of its time: all of the file that is
/// ever told in a message.
const SETTINGS: &[&str] = &[
    "dreaming",
    "time",
    "idle_minutes",
    "executions",
    "gap_hours",
    "daily_budget",
    "budget_share",
    "model",
    "enabled",
    "risk_after",
    "observations_dir",
    "repeats",
    "similarity",
    "anticipate",
    "max_output",
    HH_MM,
];

/// The `[dreaming]` table as written. Every key is optional.
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Raw {
    time: Option<Time>,
    idle_minutes: Option<u64>,
    executions: Option<u32>,
    gap_hours: Option<u64>,
    daily_budget: Option<u64>,
    budget_share: Option<f64>,
    model: Option<String>,
    enabled: Option<bool>,
    risk_after: Option<usize>,
    observations_dir: Option<String>,
    repeats: Option<usize>,
    similarity: Option<f64>,
    anticipate: Option<usize>,
    max_output: Option<u32>,
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    dreaming: Option<Raw>,
}

#[derive(Deserialize)]
#[serde(try_from = "String")]
struct Time(NaiveTime);

impl TryFrom<String> for Time {
    type Error = String;

    fn try_from(t: String) -> Result<Time, String> {
        let time = NaiveTime::parse_from_str(&t, "%H:%M");
        time.map(Time).map_err(|_| HH_MM.to_owned())
    }
}

impl DreamConfig {
    /// Reads the `[dreaming]` table of a TOML document; a missing table or key keeps its default.
    pub fn from_toml(text: &str) -> Result<DreamConfig, DreamError> {
        let file: File = toml::from_str(text)
            .map_err(|e| DreamError::Config(theseus_ai::toml_flaw(text, &e, SETTINGS)))?;
        let raw = file.dreaming.unwrap_or_default();
        let d = DreamConfig::default();
        let config = DreamConfig {
            time: raw.time.map_or(d.time, |t| t.0),
            idle: raw
                .idle_minutes
                .map_or(d.idle, |m| Duration::from_secs(m * 60)),
            executions: raw.executions.unwrap_or(d.executions),
            gap: raw
                .gap_hours
                .map_or(d.gap, |h| Duration::from_secs(h * 3600)),
            daily_budget: raw.daily_budget.or(raw.budget_share.map(|_| SHARED)),
            budget_share: raw.budget_share.unwrap_or(d.budget_share),
            model: raw.model,
            enabled: raw.enabled.unwrap_or(d.enabled),
            tick: d.tick,
            risk_after: raw.risk_after.unwrap_or(d.risk_after),
            observations_dir: raw.observations_dir.unwrap_or(d.observations_dir),
            repeats: raw.repeats.unwrap_or(d.repeats),
            similarity: raw.similarity.unwrap_or(d.similarity),
            anticipate: raw.anticipate.unwrap_or(d.anticipate),
            max_output: raw.max_output.unwrap_or(d.max_output),
        };
        config.constants()?;
        Ok(config)
    }

    /// What this alone lets one sleep spend, in tokens; `None`: as much as it takes.
    pub fn cap(&self) -> Option<u64> {
        self.daily_budget.map(|day| self.share(day))
    }

    /// The dreams' share of `day` tokens.
    pub(crate) fn share(&self, day: u64) -> u64 {
        (day as f64 * self.budget_share).floor() as u64
    }

    /// The spec's constants in the keeper's units. Refuses settings under which the spec's
    /// guarantees do not hold: a sleep needs one execution, and at least one unit of a budget
    /// that is set.
    pub fn constants(&self) -> Result<Constants, DreamError> {
        let bad = |e: &str| Err(DreamError::Config(e.into()));
        if !(0.0..=1.0).contains(&self.budget_share) {
            return bad("dreaming.budget_share must be between 0 and 1");
        }
        if self.cap() == Some(0) {
            return bad("dreaming.daily_budget × budget_share leaves a sleep no budget");
        }
        if self.executions == 0 {
            return bad("dreaming.executions must be at least 1");
        }
        if !(0.0..=1.0).contains(&self.similarity) {
            return bad("dreaming.similarity must be between 0 and 1");
        }
        Ok(Constants {
            idle_t: self.idle.as_secs(),
            pressure: self.executions,
            gap: self.gap.as_secs(),
            cap: self.cap(),
        })
    }
}
