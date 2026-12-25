//! `/improve`: how changes to Theseus's own program are applied (world/architecture/
//! self-improvement.md). Setting it is the sovereign's own act; no mode of `/autonomy` touches it.

use std::path::Path;

use theseus_improve::{HullMode, SovereignAct, Store};
use theseus_tui::Reply;

use super::text;

/// `/improve`. Without a ledger nobody set a mode, and looking does not create one.
pub fn status(db: &Path) -> Reply {
    let mode = if db.exists() {
        Store::open(db).and_then(|s| s.hull_mode()).map_err(text)?
    } else {
        HullMode::Sovereign
    };
    let hull = match mode {
        HullMode::Sovereign => {
            "Changes to my program (the hull) wait for your approval once they pass. \
             /improve hull auto lets them apply by themselves."
        }
        HullMode::Auto => {
            "Changes to my program (the hull) apply by themselves once they pass. \
             /improve hull sovereign makes them wait for your approval."
        }
    };
    Ok(format!(
        "I improve myself while I dream, and every change must pass its tests first.\n\n\
         {hull}\n\n\
         Changes to my prompts and procedures apply by themselves once they pass, and are put back \
         if they make things worse. Changes to my core rules (the keel) always wait for you.\n\n\
         /dream says whether I can do this here. It is separate from /autonomy, which is about the \
         work I do for you."
    ))
}

/// `/improve hull auto|sovereign` (SelfImprove.tla `HumanSetHullMode`).
pub fn set_hull(db: &Path, mode: HullMode) -> Reply {
    let act = SovereignAct::Console(format!("/improve hull {mode} on the bridge"));
    Store::open(db)
        .and_then(|s| s.set_hull_mode(mode, act))
        .map_err(text)?;
    Ok(match mode {
        HullMode::Auto => {
            "Changes to my program that pass their tests now apply by themselves. My core rules \
             still wait for you."
        }
        HullMode::Sovereign => "Changes to my program now wait for your approval.",
    }
    .into())
}
