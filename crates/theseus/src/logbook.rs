//! The logbook as people read it (world/architecture/logbook.md §3), and as it is sealed into the
//! Canon. Times are the ledger's, in UTC.

use std::fmt::Write as _;
use std::path::Path;

use theseus_host::canon::Canon;
use theseus_host::ledger::{Ledger, LogEntry};
use theseus_lang::{Lang, Phrase, columns};

use crate::print::{inline, under};
use crate::words::{Came, Wrong};

const WIDTH: usize = 72;

fn day(e: &LogEntry) -> &str {
    &e.at[..10.min(e.at.len())]
}

fn time(e: &LogEntry) -> &str {
    e.at.get(11..16).unwrap_or("??:??")
}

fn watch_name(watch: &str, lang: Lang) -> &'static str {
    if watch == "night" {
        lang.log.night
    } else {
        lang.log.day
    }
}

fn cites(e: &LogEntry) -> String {
    e.cites
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The terminal view: one rule per watch, then each entry with its citations and signature.
pub fn render(entries: &[LogEntry], lang: Lang) -> String {
    let t = &lang.log;
    let mut out = String::new();
    let mut current: Option<(&str, &str)> = None;
    for e in entries {
        let here = (day(e), e.watch.as_str());
        if current != Some(here) {
            let head = format!("━━ {} · {} (UTC) ", here.0, watch_name(here.1, lang));
            let fill = WIDTH.saturating_sub(columns(&head));
            let _ = writeln!(out, "{head}{}", "━".repeat(fill));
            current = Some(here);
        }
        let moon = if e.dream { "☾" } else { " " };
        let correction = e.corrects.map_or_else(String::new, |of| t.corrects(&of));
        let _ = writeln!(
            out,
            "{}{moon} {correction}{}  [{}]",
            time(e),
            under(&e.text, "       "),
            cites(e)
        );
        let signature = format!("{} — {}", e.id, inline(&e.signer));
        let pad = WIDTH.saturating_sub(signature.chars().count());
        let _ = writeln!(out, "{}{signature}", " ".repeat(pad));
    }
    if entries.is_empty() {
        out.push_str(t.empty);
        out.push('\n');
    }
    out
}

/// The sealed page for `date`: an OKF `type: Logbook` concept.
pub fn markdown(date: &str, entries: &[LogEntry]) -> String {
    let mut out = format!(
        "---\ntype: Logbook\ntitle: \"Logbook {date}\"\ndescription: \"The watches of {date} (UTC), sealed from the ledger. Every line cites its records.\"\nstatus: stable\ntags: [logbook]\n---\n\n# Logbook {date}\n"
    );
    let mut watch: Option<&str> = None;
    for e in entries {
        if watch != Some(e.watch.as_str()) {
            let name = watch_name(&e.watch, Lang::En);
            let mut title = name.to_owned();
            title[..1].make_ascii_uppercase();
            let _ = write!(out, "\n## {title}\n\n");
            watch = Some(&e.watch);
        }
        let moon = if e.dream { " ☾" } else { "" };
        let correction = e
            .corrects
            .map_or_else(String::new, |of| format!("correction of `{of}`: "));
        let refs = e
            .cites
            .iter()
            .map(|c| format!("`{c}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "- **{}**{moon} {correction}{} — {} · `{}` · cites {refs}",
            time(e),
            e.text,
            e.signer,
            e.id
        );
    }
    out
}

/// `theseus log seal`: renders `date`'s watches and seals them at `<world>/logbook/<date>.md`, in
/// a commit of their own. A day is sealed once.
pub fn seal(ledger: &Ledger, world: &Path, date: &str) -> Came {
    let entries = ledger.logbook(Some(date))?;
    if entries.is_empty() {
        return Err(Phrase::of(|l| l.log.nothing(&date)).into());
    }
    let day = date.parse().map_err(Wrong::from)?;
    let mut canon = Canon::open(world)?;
    let commit = canon
        .seal_logbook(day, &markdown(date, &entries))
        .map_err(Wrong::from)?;
    let place = format!("{}/logbook/{date}.md", world.display());
    Ok(Phrase::of(|l| l.log.sealed(entries.len(), &place, &commit)))
}
