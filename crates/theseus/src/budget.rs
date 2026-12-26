//! Budgets and spend for people. The `[budget]` table of the configuration is put in force in the
//! ledger, where every run, script and reader finds it; `theseus budget` prints a day's spend
//! against it; `why` and a run's end print what a run spent and which budget stopped it.

use std::fmt::Write as _;

use serde_json::Value;
use theseus_dream::{Allowance, DreamConfig};
use theseus_host::ledger::{
    self, Budgets, Cap, Ledger, Overrun, Remaining, Spend, SpendGroup, SpendOf, SpendRow, Spender,
    out_of_turns,
};
use theseus_lang::{Lang, Phrase};

use crate::config::{Config, Found, typed};
use crate::words::Wrong;

/// What the configuration says about spending: the budgets and where they were read, and what
/// dreams may use of them.
#[derive(Clone)]
pub struct Limits {
    pub budgets: Budgets,
    pub source: Found,
    pub dream: DreamConfig,
}

impl Limits {
    pub fn read(config: &Config) -> Result<Limits, String> {
        let (budgets, source) = read(config)?;
        Ok(Limits {
            budgets,
            source,
            dream: crate::keep::dream_config(config)?,
        })
    }

    /// The budgets that hold over the records of `ledger`.
    pub fn holding(&self, ledger: &Ledger) -> Result<Budgets, ledger::Error> {
        Ok(holding(ledger, self.budgets, &self.source)?.0)
    }
}

/// The `[budget]` table and where it was read. Without one nothing is capped.
fn read(config: &Config) -> Result<(Budgets, Found), String> {
    /// The configuration, as far as it is read here.
    #[derive(serde::Deserialize)]
    struct File {
        #[serde(default)]
        budget: Budgets,
    }
    let (file, source) = config.parse("budget", typed::<File>)?;
    Ok((file.budget, source))
}

/// Where a limit comes from that the user picked on the bridge.
const PICKED: &str = "you, on the bridge";

/// The budgets that hold, and where they come from: whichever was changed last, the configuration
/// or what the user picked on the bridge.
fn holding(
    ledger: &Ledger,
    budgets: Budgets,
    source: &Found,
) -> Result<(Budgets, String), ledger::Error> {
    if let Some(set) = ledger.budgets_set()?
        && set.source == PICKED
        && ledger.budgets_not_from(PICKED)? == budgets
    {
        return Ok((set.budgets, set.source));
    }
    Ok((budgets, source.to_string()))
}

/// Puts the budgets that hold in force. The ledger keeps every change and where it came from.
pub fn apply(ledger: &Ledger, config: &Config) -> Result<(), Wrong> {
    let (budgets, source) = read(config).map_err(crate::config::mend)?;
    let (budgets, source) = holding(ledger, budgets, &source)?;
    ledger.set_budgets(&budgets, &source)?;
    Ok(())
}

/// The user picked what a day may cost, in dollars; `None`: as much as it takes. The other limits
/// stay.
pub fn pick_day(ledger: &Ledger, cost: Option<f64>) -> Result<Phrase, ledger::Error> {
    let mut budgets = ledger.budgets()?;
    budgets.daily.cost = cost;
    ledger.set_budgets(&budgets, PICKED)?;
    let Some(cost) = cost else {
        return Ok(Phrase::of(|l| l.budget.no_day_limit));
    };
    let spent = ledger.spend(SpendOf::Day(None))?;
    Ok(Phrase::with(|lang| {
        lang.budget.day_limit(cost, &brief(&spent, lang))
    }))
}

fn caps(b: &Budgets) -> String {
    format!(
        "daily {} · task {} · run {}",
        cap(&b.daily),
        cap(&b.task),
        run_cap(b, Lang::En)
    )
}

/// What a run may take: tokens and money, and turns where that is limited.
fn run_cap(b: &Budgets, lang: Lang) -> String {
    let Some(n) = b.turns else {
        return most(&b.run, lang);
    };
    let turns = lang.budget.turns(n as usize);
    match b.run == Cap::default() {
        true => turns,
        false => lang.budget.either(&most(&b.run, lang), &turns),
    }
}

/// `theseus budget`: the budgets in force, then a day's spend against them (today's dreams
/// against their share), by origin, role and model. The budgets are the configuration's, or what was
/// picked on the bridge since: the next work puts them on record, and until then `ledger` only
/// supposes them. It writes nothing.
pub fn report(ledger: Ledger, day: Option<&str>, limits: &Limits) -> Result<String, String> {
    let e = |e: ledger::Error| e.to_string();
    let set = ledger.budgets_set().map_err(e)?;
    let (budgets, source) = holding(&ledger, limits.budgets, &limits.source).map_err(e)?;
    let ledger = &ledger.supposing(budgets);
    let dream = &limits.dream;
    let day = ledger.day(day).map_err(e)?;
    let mut out = String::new();
    let _ = writeln!(out, "budgets  {}", caps(&budgets));
    let since = match set.filter(|set| set.budgets == budgets) {
        Some(set) => format!("since {}, ", set.at),
        None => String::new(),
    };
    let _ = writeln!(out, "         {since}from {source}");
    let spent = ledger.spend(SpendOf::Day(Some(&day))).map_err(e)?;
    let _ = writeln!(out, "{day} (UTC)\n         spent {}", spend(&spent));
    if day == ledger.day(None).map_err(e)? {
        let left = ledger.remaining(None).map_err(e)?;
        let left = remaining(&left, Lang::En).unwrap_or_else(|| "unlimited".into());
        let _ = writeln!(out, "         left today {left}");
        let allowance = Allowance::today(ledger, dream).map_err(|e| e.to_string())?;
        let _ = writeln!(out, "         {}", dreams(&allowance, dream.budget_share));
    }
    for group in [SpendGroup::Origin, SpendGroup::Role, SpendGroup::Model] {
        let rows = ledger.spend_by(Some(&day), group).map_err(e)?;
        if rows.is_empty() {
            continue;
        }
        let _ = writeln!(out, "by {group}");
        let width = rows
            .iter()
            .map(|(k, _)| k.chars().count())
            .max()
            .unwrap_or(0);
        for (key, s) in rows {
            let _ = writeln!(out, "  {key:<width$}  {}", spend(&s));
        }
    }
    Ok(out)
}

/// `/budget` on the bridge: today in short lines and plain words. It writes nothing.
pub fn today(ledger: Option<&Ledger>, limits: &Limits) -> Result<Phrase, Wrong> {
    let day = match ledger {
        Some(l) => Some(Day {
            spent: l.spend(SpendOf::Day(None))?,
            left: l.remaining(None)?,
            by_role: l.spend_by(None, SpendGroup::Role)?,
            dreams: Allowance::today(l, &limits.dream)?,
            budgets: l.budgets()?,
            picked: l.budgets_set()?.is_some_and(|s| s.source == PICKED),
        }),
        None => None,
    };
    Ok(Phrase::with(|lang| told(day.as_ref(), limits, lang)))
}

/// A day as the ledger has it.
struct Day {
    spent: Spend,
    left: Remaining,
    by_role: Vec<(String, Spend)>,
    dreams: Allowance,
    budgets: Budgets,
    /// The user picked its limit on the bridge.
    picked: bool,
}

fn told(day: Option<&Day>, limits: &Limits, lang: Lang) -> String {
    let t = &lang.budget;
    let mut out = match day {
        None => vec![t.spent_today(&t.nothing)],
        Some(day) => vec![
            t.spent_today(&brief(&day.spent, lang)),
            match remaining(&day.left, lang) {
                Some(left) => t.left(&left),
                None => t.left_none.into(),
            },
        ],
    };
    if let Some(day) = day {
        if !day.by_role.is_empty() {
            out.extend([String::new(), t.who_spent.to_owned()]);
            let each = day.by_role.iter();
            out.extend(each.map(|(who, s)| format!("  {who}: {}", brief(s, lang))));
        }
        let a = &day.dreams;
        if a.spent.requests > 0 {
            out.push(t.of_dreams(&dreamt(a, lang)));
        }
    }
    let budgets = day.map_or(&limits.budgets, |day| &day.budgets);
    out.extend([
        String::new(),
        t.limits.to_owned(),
        t.a_day(&most(&budgets.daily, lang)),
        t.a_task(&most(&budgets.task, lang)),
        t.a_run(&run_cap(budgets, lang)),
        String::new(),
        t.day_begins(&theseus_host::bridge::day_begins()),
    ]);
    let picked = day.is_some_and(|day| day.picked);
    if picked {
        out.push(t.picked.to_owned());
    }
    out.push(match &limits.source {
        Found::In(files) => {
            let mut files = files.iter().map(|f| f.display().to_string());
            let first = files.next().unwrap_or_default();
            t.limits_in(&files.fold(first, |all, next| t.over(&all, &next)))
        }
        Found::Without(file, _) | Found::NoFile(file) if picked => t.other_limits(&file.display()),
        Found::Without(file, _) | Found::NoFile(file) => t.to_limit(&file.display()),
    });
    out.join("\n")
}

/// A spend in a few words.
fn brief(s: &Spend, lang: Lang) -> String {
    let t = &lang.budget;
    if s.requests == 0 {
        return t.nothing.into();
    }
    let tokens = grouped(s.tokens.total());
    match (s.cost, s.unpriced) {
        (c, 0) => t.tokens_cost(&tokens, c),
        (c, _) if c > 0.0 => t.tokens_at_least(&tokens, c),
        _ => t.tokens_unpriced(&tokens),
    }
}

/// What the day's dreams used, and of how much where that is limited, in a few words.
fn dreamt(a: &Allowance, lang: Lang) -> String {
    let t = &lang.budget;
    let used = grouped(a.spent.tokens.total());
    let used = match a.cost {
        Some(_) => t.tokens_cost(&used, a.spent.cost),
        None if a.tokens.is_some() => used,
        None => return t.tokens(&used),
    };
    let (tokens, cost) = (a.tokens, a.cost);
    t.they_may_use(&used, &most(&Cap { tokens, cost }, lang))
}

/// `spent` of `cap` tokens, or of no limit.
pub fn within(spent: u64, cap: Option<u64>, lang: Lang) -> String {
    match cap {
        Some(cap) => lang.budget.within(&grouped(spent), &grouped(cap)),
        None => lang.budget.tokens(&grouped(spent)),
    }
}

/// The day's dreams against their share of the day's budget (`dreaming.budget_share`), if a limit
/// gives them one.
pub fn dreams(a: &Allowance, share: f64) -> String {
    let spent = within(a.spent.tokens.total(), a.tokens, Lang::En);
    let mut line = format!("dreams spent {spent}");
    if a.tokens.is_some() {
        line.push_str(&format!(" ({:.0}% of the daily budget)", share * 100.0));
    }
    if let Some(cap) = a.cost {
        line.push_str(&format!(", ${:.4} of ${cap:.4}", a.spent.cost));
    }
    if a.unlimited() {
        line.push_str("; no limit is set");
    }
    if let Some(over) = &a.overrun {
        line.push_str(&format!("; {over}, so no dream spends more today"));
    } else if a.exhausted() {
        line.push_str("; their share is spent, so the next dream goes straight to its report");
    }
    line
}

/// A spend in a line: tokens (split when more than input was spent), money, requests.
pub fn spend(s: &Spend) -> String {
    let t = &s.tokens;
    let mut parts = vec![
        format!("in {}", grouped(t.input)),
        format!("out {}", grouped(t.output)),
    ];
    if t.cache_read > 0 || t.cache_write > 0 {
        parts.push(format!(
            "cache {}r/{}w",
            grouped(t.cache_read),
            grouped(t.cache_write)
        ));
    }
    let money = match (s.cost, s.unpriced) {
        (_, 0) => format!("${:.4}", s.cost),
        (c, n) if c > 0.0 => format!("${c:.4} + {n} unpriced"),
        _ => "cost unknown (no price)".into(),
    };
    format!(
        "{} tokens ({}) · {money} · {} request{}",
        grouped(t.total()),
        parts.join(" · "),
        s.requests,
        if s.requests == 1 { "" } else { "s" }
    )
}

/// The tokens of each request in a line: `turn 1: 250 · turn 2: 250`.
pub fn requests(rows: &[SpendRow]) -> String {
    rows.iter()
        .map(|r| match r.by {
            Spender::Turn { turn, .. } => format!("turn {turn}: {}", grouped(r.tokens.total())),
            Spender::Call { execution, seq } => {
                format!("{execution}#{seq}: {}", grouped(r.tokens.total()))
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Why a run stopped at a limit: the spend budget the meter reported, or the limit on its turns,
/// which `set_by` set.
pub fn stopped(turns: u64, spend: Option<&Value>, set_by: Option<&Phrase>) -> Phrase {
    match spend.map(|v| (v, serde_json::from_value::<Overrun>(v.clone()))) {
        None => out_of_turns(turns, set_by),
        Some((_, Ok(over))) => Phrase::with(|lang| {
            let turns = usize::try_from(turns).unwrap_or(usize::MAX);
            lang.came.after_turns(&over.said(lang), turns)
        }),
        Some((v, Err(_))) => Phrase::of(|l| l.why.spend_out(&turns, v)),
    }
}

/// What `theseus budget` says of a limit.
fn cap(c: &Cap) -> String {
    most(c, Lang::En)
}

fn most(c: &Cap, lang: Lang) -> String {
    let t = &lang.budget;
    match (c.tokens, c.cost) {
        (None, None) => t.none.into(),
        (Some(n), None) => t.tokens(&grouped(n)),
        (None, Some(m)) => format!("${m:.2}"),
        (Some(n), Some(m)) => t.tokens_or(&grouped(n), m),
    }
}

/// `None`: there is no limit.
fn remaining(r: &Remaining, lang: Lang) -> Option<String> {
    let t = &lang.budget;
    match (r.tokens, r.cost) {
        (None, None) => None,
        (Some(n), None) => Some(t.tokens(&grouped(n))),
        (None, Some(m)) => Some(format!("${m:.4}")),
        (Some(n), Some(m)) => Some(t.tokens_and(&grouped(n), m)),
    }
}

/// `1234567` as `1,234,567`.
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}
