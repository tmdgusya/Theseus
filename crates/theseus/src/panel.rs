//! Whether what is under way stands beside the talk on this bridge: how the sovereign sets it, and
//! what it means in words. It is a matter of taste and no order, so nothing records it. It lasts
//! for one session, as the mode does; `panel = false` under `[bridge]` opens every one without.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use theseus_lang::Phrase;

use crate::config::Config;

/// Shared by everything on the bridge that asks for it.
#[derive(Clone)]
pub struct Panel(Arc<AtomicBool>);

impl Panel {
    pub fn new(shown: bool) -> Panel {
        Panel(Arc::new(AtomicBool::new(shown)))
    }

    /// As the configuration has it; else it is there.
    pub fn open(config: &Config) -> Result<Panel, String> {
        Ok(Panel::new(config.bridge()?.panel.unwrap_or(true)))
    }

    pub fn is_shown(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// The sovereign shows or hides it; says what is where now.
    pub fn show(&self, shown: bool) -> Phrase {
        self.0.store(shown, Ordering::SeqCst);
        match shown {
            true => Phrase::of(|l| l.panel.shown),
            false => Phrase::of(|l| l.panel.hidden),
        }
    }

    /// `/panel`: how it stands, and what changes that.
    pub fn describe(&self) -> Phrase {
        let shown = self.is_shown();
        Phrase::with(|lang| {
            let t = &lang.panel;
            let (now, other) = match shown {
                true => (t.is_shown, t.hides),
                false => (t.is_hidden, t.shows),
            };
            format!("{}\n\n{other} {}", t.what(&now), t.never)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_there_unless_the_configuration_hides_it() {
        let dir = tempfile::tempdir().unwrap();
        let (own, user) = (dir.path().join("own.toml"), dir.path().join("user.toml"));
        let config = Config {
            path: own.clone(),
            user: Some(user.clone()),
        };
        let shown = || Panel::open(&config).map(|p| p.is_shown());
        assert_eq!(shown(), Ok(true));
        std::fs::write(&user, "[bridge]\nautonomy = \"auto\"\npanel = false\n").unwrap();
        assert_eq!(shown(), Ok(false));
        // the project's own file is nearer
        std::fs::write(&own, "[bridge]\npanel = true\n").unwrap();
        assert_eq!(shown(), Ok(true));
        std::fs::write(&own, "[bridge]\npanel = \"no\"\n").unwrap();
        let why = shown().unwrap_err();
        assert!(why.contains("own.toml, line 2"), "{why}");
    }
}
