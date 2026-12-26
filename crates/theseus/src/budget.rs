//! Budgets and spend for people. The `[budget]` table of the configuration is put in force in the
//! ledger, where every run, script and reader finds it; `theseus budget` prints a day's spend
//! against it; `why` and a run's end print what a run spent and which budget stopped it.

use std::fmt::Write as _;

use serde_json::Value;
use theseus_dream::{Allowance, DreamConfig};
use theseus_host::ledger::{
    Budgets, Cap, Ledger, Overrun, Remaining, Spend, SpendGroup, SpendOf, SpendRow, Spender,
    out_of_turns,
};

use crate::config::{Config, typed};

/// What the configuration says about spending: the budgets and where they were read, and what
/// dreams may use of them.
#[derive(Clone)]
pub struct Limits {
    pub budgets: Budgets,
    pub source: String,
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
    pub fn holding(&self, ledger: &Ledger) -> Result<Budgets, String> {
        Ok(holding(ledger, self.budgets, &self.source)?.0)
    }
}

/// The `[budget]` table and where it was read. Without one nothing is capped.
fn read(config: &Config) -> Result<(Budgets, String), String> {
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
fn holding(ledger: &Ledger, budgets: Budgets, source: &str) -> Result<(Budgets, String), String> {
    let e = |e: theseus_host::ledger::Error| e.to_string();
    if let Some(set) = ledger.budgets_set().map_err(e)?
        && set.source == PICKED
        && ledger.budgets_not_from(PICKED).map_err(e)? == budgets
    {
        return Ok((set.budgets, set.source));
    }
    Ok((budgets, source.to_owned()))
}

/// Puts the budgets that hold in force. The ledger keeps every change and where it came from.
pub fn apply(ledger: &Ledger, config: &Config) -> Result<(), String> {
    let (budgets, source) = read(config).map_err(crate::config::mend)?;
    let (budgets, source) = holding(ledger, budgets, &source)?;
    ledger
        .set_budgets(&budgets, &source)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The user picked what a day may cost, in dollars; `None`: as much as it takes. The other limits
/// stay.
pub fn pick_day(ledger: &Ledger, cost: Option<f64>) -> Result<String, String> {
    let e = |e: theseus_host::ledger::Error| e.to_string();
    let mut budgets = ledger.budgets().map_err(e)?;
    budgets.daily.cost = cost;
    ledger.set_budgets(&budgets, PICKED).map_err(e)?;
    let Some(cost) = cost else {
        return Ok("A day has no limit in dollars now.".into());
    };
    let spent = ledger.spend(SpendOf::Day(None)).map_err(e)?;
    Ok(format!(
        "The limit is ${cost:.2} a day now. Spent today: {}.",
        brief(&spent)
    ))
}

fn caps(b: &Budgets) -> String {
    format!(
        "daily {} · task {} · run {}",
        cap(&b.daily),
        cap(&b.task),
        run_cap(b)
    )
}

/// What a run may take: tokens and money, and turns where that is limited.
fn run_cap(b: &Budgets) -> String {
    let Some(n) = b.turns else {
        return cap(&b.run);
    };
    let turns = format!("{n} turn{}", if n == 1 { "" } else { "s" });
    match b.run == Cap::default() {
        true => turns,
        false => format!("{} or {turns}", cap(&b.run)),
    }
}

/// `theseus budget`: the budgets in force, then a day's spend against them (today's dreams
/// against their share), by origin, role and model. The budgets are the configuration's, or what was
/// picked on the bridge since: the next work puts them on record, and until then `ledger` only
/// supposes them. It writes nothing.
pub fn report(ledger: Ledger, day: Option<&str>, limits: &Limits) -> Result<String, String> {
    let e = |e: theseus_host::ledger::Error| e.to_string();
    let set = ledger.budgets_set().map_err(e)?;
    let (budgets, source) = holding(&ledger, limits.budgets, &limits.source)?;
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
        let _ = writeln!(out, "         left today {}", remaining(&left));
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
pub fn today(ledger: Option<&Ledger>, limits: &Limits) -> Result<String, String> {
    let e = |e: theseus_host::ledger::Error| e.to_string();
    let budgets = match ledger {
        Some(l) => l.budgets().map_err(e)?,
        None => limits.budgets,
    };
    let mut out = match ledger {
        None => vec!["Spent today: nothing".to_owned()],
        Some(l) => vec![
            format!(
                "Spent today: {}",
                brief(&l.spend(SpendOf::Day(None)).map_err(e)?)
            ),
            match l.remaining(None).map_err(e)? {
                left if left.tokens.is_none() && left.cost.is_none() => {
                    "Left today: no limit is set".to_owned()
                }
                left => format!("Left today: {}", remaining(&left)),
            },
        ],
    };
    let rows = match ledger {
        Some(l) => l.spend_by(None, SpendGroup::Role).map_err(e)?,
        None => Vec::new(),
    };
    if !rows.is_empty() {
        out.extend([String::new(), "Who spent it".to_owned()]);
        out.extend(rows.iter().map(|(who, s)| format!("  {who}: {}", brief(s))));
    }
    if let Some(l) = ledger {
        let a = Allowance::today(l, &limits.dream).map_err(|e| e.to_string())?;
        if a.spent.requests > 0 {
            out.push(format!("  of it dreams: {}", dreamt(&a)));
        }
    }
    out.extend([String::new(), "Limits".to_owned()]);
    for (of, c) in [
        ("a day", cap(&budgets.daily)),
        ("a task", cap(&budgets.task)),
        ("a run", run_cap(&budgets)),
    ] {
        out.push(format!("  {of}: {c}"));
    }
    out.push(String::new());
    out.push(format!(
        "A day begins at {} on your clock.",
        theseus_host::bridge::day_begins()
    ));
    let picked = match ledger {
        Some(l) => l
            .budgets_set()
            .map_err(e)?
            .is_some_and(|s| s.source == PICKED),
        None => false,
    };
    if picked {
        out.push("You set the limit of a day here. To change it, say so.".to_owned());
    }
    let (how, file) = match limits.source.strip_suffix(" does not exist") {
        Some(file) if picked => ("For a task or a run, write one under [budget] in", file),
        Some(file) => ("To set a limit, write it under [budget] in", file),
        None => ("The limits are under [budget] in", limits.source.as_str()),
    };
    out.extend([how.to_owned(), file.to_owned()]);
    Ok(out.join("\n"))
}

/// A spend in a few words.
fn brief(s: &Spend) -> String {
    if s.requests == 0 {
        return "nothing".into();
    }
    let tokens = grouped(s.tokens.total());
    match (s.cost, s.unpriced) {
        (c, 0) => format!("{tokens} tokens, ${c:.2}"),
        (c, _) if c > 0.0 => format!("{tokens} tokens, at least ${c:.2}"),
        _ => format!("{tokens} tokens, price not known"),
    }
}

/// What the day's dreams used, and of how much where that is limited, in a few words.
pub fn dreamt(a: &Allowance) -> String {
    let used = grouped(a.spent.tokens.total());
    match (a.tokens, a.cost) {
        (Some(most), None) => format!("{used} of the {} tokens they may use", grouped(most)),
        (None, None) => format!("{used} tokens"),
        (most, Some(cost)) => {
            let most = most.map_or_else(String::new, |t| format!("{} tokens or ", grouped(t)));
            format!(
                "{used} tokens, ${:.2}, of the {most}${cost:.2} they may use",
                a.spent.cost
            )
        }
    }
}

/// `spent` of `cap` tokens, or of no limit.
pub fn within(spent: u64, cap: Option<u64>) -> String {
    match cap {
        Some(cap) => format!("{} of {} tokens", grouped(spent), grouped(cap)),
        None => format!("{} tokens", grouped(spent)),
    }
}

/// The day's dreams against their share of the day's budget (`dreaming.budget_share`), if a limit
/// gives them one.
pub fn dreams(a: &Allowance, share: f64) -> String {
    let mut line = format!("dreams spent {}", within(a.spent.tokens.total(), a.tokens));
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
pub fn stopped(turns: u64, spend: Option<&Value>, set_by: Option<&str>) -> String {
    match spend {
        None => out_of_turns(turns, set_by),
        Some(v) => match serde_json::from_value::<Overrun>(v.clone()) {
            Ok(over) => format!("{over}, after {turns} turns"),
            Err(_) => format!("a spend budget ran out after {turns} turns: {v}"),
        },
    }
}

fn cap(c: &Cap) -> String {
    match (c.tokens, c.cost) {
        (None, None) => "no limit".into(),
        (Some(t), None) => format!("{} tokens", grouped(t)),
        (None, Some(m)) => format!("${m:.2}"),
        (Some(t), Some(m)) => format!("{} tokens or ${m:.2}", grouped(t)),
    }
}

fn remaining(r: &Remaining) -> String {
    match (r.tokens, r.cost) {
        (None, None) => "unlimited".into(),
        (Some(t), None) => format!("{} tokens", grouped(t)),
        (None, Some(m)) => format!("${m:.4}"),
        (Some(t), Some(m)) => format!("{} tokens · ${m:.4}", grouped(t)),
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
