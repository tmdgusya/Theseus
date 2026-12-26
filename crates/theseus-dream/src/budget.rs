//! What dreams may spend (world/architecture/dreaming.md §2): as much as they take, unless the user
//! set a limit. With one it is `dreaming.budget_share` of the day's budget in force, the ledger's
//! `[budget]` daily cap (`dreaming.daily_budget` tokens when it caps none), against what the day's
//! dreams spent, read from the ledger's spend rows of origin `dream`. The ledger is the one
//! account: a dream's requests are spend rows like a crew's, so the day's budget binds both.

use theseus_ledger::{Ledger, Origin, Overrun, Spend, SpendGroup};

use crate::DreamError;
use crate::config::DreamConfig;

/// The dreams' share of a UTC day's budget, if it has one, and what they spent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Allowance {
    /// Tokens the day's dreams may spend together, when the user limited them.
    pub tokens: Option<u64>,
    /// USD, when the day's budget caps money.
    pub cost: Option<f64>,
    /// What the day's dream requests spent.
    pub spent: Spend,
    /// The day's budget itself ran out, whoever spent it.
    pub overrun: Option<Overrun>,
}

impl Allowance {
    /// Today's (UTC), as the ledger and `config` say now.
    pub fn today(ledger: &Ledger, config: &DreamConfig) -> Result<Allowance, DreamError> {
        let daily = ledger.budgets()?.daily;
        let spent = ledger
            .spend_by(None, SpendGroup::Origin)?
            .into_iter()
            .find(|(origin, _)| origin == Origin::Dream.as_str())
            .map(|(_, s)| s)
            .unwrap_or_default();
        let day = daily.tokens.or(config.daily_budget);
        Ok(Allowance {
            tokens: day.map(|day| config.share(day)),
            cost: daily.cost.map(|c| c * config.budget_share),
            spent,
            overrun: ledger.overrun(None)?,
        })
    }

    /// The user set no limit that binds dreams.
    pub fn unlimited(&self) -> bool {
        self.tokens.is_none() && self.cost.is_none() && self.overrun.is_none()
    }

    /// Tokens the day's dreams may still spend, and so what one sleep may spend at most; `None`:
    /// as many as it takes.
    pub fn left(&self) -> Option<u64> {
        if self.exhausted() {
            return Some(0);
        }
        let tokens = self.tokens?;
        Some(tokens.saturating_sub(self.spent.tokens.total()))
    }

    /// Nothing more may be spent dreaming today: the dreams' share is spent, in tokens or in
    /// money, or the day's budget ran out.
    pub fn exhausted(&self) -> bool {
        self.overrun.is_some()
            || (self.tokens).is_some_and(|t| self.spent.tokens.total() >= t)
            || self.cost.is_some_and(|c| self.spent.cost >= c)
    }
}
