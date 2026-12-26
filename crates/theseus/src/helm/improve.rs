//! `/improve`: how changes to Theseus's own program are applied (world/architecture/
//! self-improvement.md). Setting it is the sovereign's own act; no mode of `/autonomy` touches it.

use std::path::Path;

use theseus_improve::{HullMode, SovereignAct, Store};
use theseus_lang::Phrase;
use theseus_tui::Reply;

use super::text;

/// `/improve`. Without a ledger nobody set a mode, and looking does not create one.
pub fn status(db: &Path) -> Reply {
    let mode = if db.exists() {
        Store::open(db).and_then(|s| s.hull_mode()).map_err(text)?
    } else {
        HullMode::Sovereign
    };
    Ok(Phrase::of(|l| {
        l.improve.status(&match mode {
            HullMode::Sovereign => l.improve.waits,
            HullMode::Auto => l.improve.applies,
        })
    }))
}

/// `/improve hull auto|sovereign` (SelfImprove.tla `HumanSetHullMode`).
pub fn set_hull(db: &Path, mode: HullMode) -> Reply {
    let act = SovereignAct::Console(format!("/improve hull {mode} on the bridge"));
    Store::open(db)
        .and_then(|s| s.set_hull_mode(mode, act))
        .map_err(text)?;
    Ok(Phrase::of(|l| match mode {
        HullMode::Auto => l.improve.hull_auto,
        HullMode::Sovereign => l.improve.hull_sovereign,
    }))
}
