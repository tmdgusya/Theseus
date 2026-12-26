//! The TUI over a ledger and a World, with a Bridge that does nothing.
//!
//! ```text
//! cargo run -p theseus-tui --example demo                     # a sample ledger + a copy of world/
//! cargo run -p theseus-tui --example demo -- --ledger .theseus/ledger.db --world world
//! cargo run -p theseus-tui --example demo -- --live           # the sample ledger keeps being written
//! ```
//! Options: `--palette aegean|labyrinth|minotaur|ariadne|athena`, `--renderer
//! braille|block|ascii|silhouette`, `--no-motion`, `--no-splash`, `--256`, `--korean`, and for the sample
//! ledger `--budget under|none|over`: 820k tokens spent today (120k of them dreaming) against a
//! daily cap of 1M (the default), no cap, or 800k.

#[path = "../tests/common/mod.rs"]
mod common;

use std::path::PathBuf;
use std::time::Duration;

use theseus_ledger::{Budgets, Cap, EntryId, Ledger, NewLogEntry, PetitionId, Ref};
use theseus_tui::{Bridge, ColorMode, Reply, TuiOptions};

struct NoBridge;

impl Bridge for NoBridge {
    fn submit(&mut self, line: &str) -> Reply {
        Ok(format!("(demo) not connected to an engine. {line:?} goes nowhere").into())
    }
    fn answer_petition(&mut self, petition: PetitionId, _: &str) -> Reply {
        Err(format!("(demo) no engine to answer {petition}").into())
    }
    fn request_correction(&mut self, entry: EntryId, _: &str) -> Reply {
        Err(format!("(demo) no engine to correct {entry}").into())
    }
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut ledger, mut world): (Option<PathBuf>, Option<PathBuf>) = (None, None);
    let mut opts = TuiOptions::new("", "", Box::new(NoBridge));
    let mut live = false;
    let mut daily = Some(1_000_000);
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| panic!("{a} needs a value"));
        match a.as_str() {
            "--ledger" => ledger = Some(value().into()),
            "--world" => world = Some(value().into()),
            "--palette" => opts.palette = value().parse().unwrap_or_else(|e: String| panic!("{e}")),
            "--renderer" => {
                opts.renderer = value().parse().unwrap_or_else(|e: String| panic!("{e}"))
            }
            "--no-motion" => opts.motion = false,
            "--no-splash" => opts.splash = false,
            "--256" => opts.color = Some(ColorMode::Ansi256),
            "--live" => live = true,
            "--korean" => opts.language = theseus_lang::Setting::Always(theseus_lang::Lang::Ko),
            "--budget" => {
                daily = match value().as_str() {
                    "under" => Some(1_000_000),
                    "none" => None,
                    "over" => Some(800_000),
                    b => panic!("--budget under|none|over, not {b}"),
                }
            }
            _ => panic!("unknown option {a}"),
        }
    }
    let _dir;
    match ledger {
        Some(path) => {
            opts.ledger = path;
            opts.world = world.unwrap_or_else(common::real_world);
        }
        None => {
            _dir = tempfile::tempdir()?;
            let fx = common::build(_dir.path());
            let budgets = Budgets {
                daily: Cap {
                    tokens: daily,
                    cost: None,
                },
                run: Cap {
                    tokens: Some(50_000),
                    cost: None,
                },
                ..Budgets::default()
            };
            common::spend(&fx, &budgets, 648_800, 120_000);
            common::stopped_by_budget(&fx);
            opts.ledger = fx.ledger.clone();
            opts.world = world.unwrap_or_else(|| fx.world.clone());
            if live {
                std::thread::spawn(move || write_watch(&fx));
            }
        }
    }
    theseus_tui::run(opts)
}

/// Another writer on the same file, as the engine would be: a night-watch line every 3 seconds.
fn write_watch(fx: &common::Fixture) {
    let l = Ledger::open(&fx.ledger).expect("the fixture ledger");
    let e = fx.ids.dream;
    for seq in 10.. {
        std::thread::sleep(Duration::from_secs(3));
        let text = format!(
            "Replay round {}: tried one more journal perturbation.",
            seq - 9
        );
        let entry = NewLogEntry {
            execution: e,
            seq,
            watch: "night".into(),
            kind: "event".into(),
            text: text.into(),
            template: None,
            cites: vec![Ref::Exec(e)],
            signer: "herald (opus-5.5)".into(),
            dream: true,
            corrects: None,
        };
        if l.append_log(&entry).is_err() {
            return;
        }
    }
}
