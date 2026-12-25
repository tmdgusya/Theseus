//! How much Theseus may do by itself on this bridge: the mode in force, how the sovereign sets it,
//! and what it means in words. A mode lasts for one session. It opens as `--autonomy` or the
//! configuration says, and only the sovereign's own act on the bridge changes it.
//!
//! Every change is in the ledger (`spec/Conversation.tla` `SetMode`). A ledger that does not exist
//! yet is not created for one: the change waits here until something else is written, and until
//! then there is nothing that yolo could start.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use theseus_host::ledger::{Autonomy, Ledger, Mode, ModeChangeId, NewModeChange, TaskId};

use crate::config::Config;
use crate::lock;

/// The mode of this session, shared by everything on the bridge that decides by it.
#[derive(Clone)]
pub struct Standing(Arc<Mutex<State>>);

struct State {
    mode: Mode,
    /// How it was set and when (local time), to say so. `None`: nobody set one.
    set: Option<(String, String)>,
    /// The first change recorded in this session.
    session: Option<ModeChangeId>,
    /// The record of the mode in force, once it is written.
    recorded: Option<ModeChangeId>,
    /// Changes not in the ledger yet, oldest first.
    waiting: Vec<NewModeChange>,
    /// Offers yolo could not start, which the sovereign has been told.
    told: BTreeSet<TaskId>,
}

impl Standing {
    /// `given`: what asked for `mode`, an option or a configuration file. `None`: it is the
    /// default, which nobody has to have asked for.
    pub fn new(mode: Mode, given: Option<String>) -> Standing {
        let mut state = State {
            mode,
            set: None,
            session: None,
            recorded: None,
            waiting: Vec::new(),
            told: BTreeSet::new(),
        };
        if let Some(how) = given {
            state.change(None, how);
        }
        Standing(Arc::new(Mutex::new(state)))
    }

    /// The mode a session opens in: the option, else the configuration, else pilot.
    pub fn open(option: Option<Mode>, config: &Config) -> Result<Standing, String> {
        if let Some(mode) = option {
            return Ok(Standing::new(mode, Some(format!("--autonomy {mode}"))));
        }
        let (table, from) = config.read("bridge")?;
        let mode = configured(&table).map_err(|e| format!("{from}: {e}"))?;
        Ok(match mode {
            Some(mode) => Standing::new(mode, Some(format!("[bridge] autonomy in {from}"))),
            None => Standing::new(Mode::Pilot, None),
        })
    }

    pub fn mode(&self) -> Mode {
        lock(&self.0).mode
    }

    pub fn level(&self) -> Autonomy {
        self.mode().level()
    }

    /// The standing order in force, once it is in the ledger; `None` in every mode but yolo.
    pub fn order(&self) -> Option<ModeChangeId> {
        let state = lock(&self.0);
        state
            .recorded
            .filter(|_| state.mode == Mode::Yolo && state.waiting.is_empty())
    }

    /// Writes down what waits, if there is a ledger to write in.
    pub fn record(&self, db: &Path) -> Result<(), String> {
        lock(&self.0).record(db)
    }

    /// The sovereign sets the mode by `how`; says what it means. Leaving yolo holds even when it
    /// cannot be written down now; entering it does not.
    pub fn set(&self, db: &Path, to: Mode, how: &str) -> Result<String, String> {
        let mut state = lock(&self.0);
        let was = state.mode;
        if to == was {
            return Ok(format!("{to} already · {}", means(to)));
        }
        let before = state.set.clone();
        state.mode = to;
        state.change(Some(was), how.to_owned());
        if let Err(e) = state.record(db) {
            if to == Mode::Yolo {
                state.waiting.pop();
                (state.mode, state.set) = (was, before);
                return Err(format!("still {was}: yolo could not be written down: {e}"));
            }
            return Ok(format!("{to} · {}; not written down yet: {e}", means(to)));
        }
        Ok(format!("{to} · {}", means(to)))
    }

    /// Whether the sovereign has yet to hear that yolo could not start `task`.
    pub fn untold(&self, task: TaskId) -> bool {
        lock(&self.0).told.insert(task)
    }

    /// `/autonomy`: the mode, what each one does, and what none of them does.
    pub fn describe(&self) -> String {
        let state = lock(&self.0);
        let since = match &state.set {
            Some((how, at)) => format!("since {at} ({how})"),
            None => "which is how Theseus starts".to_owned(),
        };
        let mut out = format!("You are in {} mode, {since}.\n\n", state.mode);
        for mode in Mode::ALL {
            out.push_str(&format!(
                "{:<6} {} ({})\n",
                mode.as_str(),
                means(mode),
                mode.level()
            ));
        }
        out.push_str(
            "\nIn ask, pilot and auto, work I offer here waits until you choose Start it, and \
             ready work goes out when you say /dispatch.\n\n\
             Yolo covers what I offer from then on; earlier offers keep their choice. It never \
             answers a question that waits for you (a Petition), approves a change to your \
             principles (the Philosophy) or to my own core rules (the keel), or lifts a spending \
             limit.\n\n\
             Shift+Tab goes to the next mode, and /autonomy yolo to the one you name. It lasts \
             until you close Theseus. To start in one every time, put `autonomy = \"ask\"` under \
             `[bridge]` in config.toml.",
        );
        out
    }
}

impl State {
    fn change(&mut self, was: Option<Mode>, how: String) {
        let now = chrono::Utc::now();
        let local = now.with_timezone(&chrono::Local).format("%H:%M");
        self.set = Some((how.clone(), local.to_string()));
        self.waiting.push(NewModeChange {
            session: None,
            was,
            mode: self.mode,
            how,
            at: now.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
        });
    }

    fn record(&mut self, db: &Path) -> Result<(), String> {
        if self.waiting.is_empty() || !db.exists() {
            return Ok(());
        }
        let ledger = Ledger::open(db).map_err(|e| e.to_string())?;
        while let Some(next) = self.waiting.first() {
            let next = NewModeChange {
                session: self.session,
                ..next.clone()
            };
            let id = ledger.record_mode(&next).map_err(|e| e.to_string())?;
            self.session.get_or_insert(id);
            self.recorded = Some(id);
            self.waiting.remove(0);
        }
        Ok(())
    }
}

/// What a mode does, in a line.
fn means(mode: Mode) -> &'static str {
    match mode {
        Mode::Ask => "I ask you before each piece of work goes to a crew",
        Mode::Pilot => "work under a goal you set goes out, and I ask about the rest",
        Mode::Auto => "all ready work goes out without asking",
        Mode::Yolo => "as in auto all ready work goes out, and what I offer starts by itself",
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bridge {
    autonomy: Option<String>,
}

/// `[bridge] autonomy` of a configuration. Its other tables are other readers'.
fn configured(config: &toml::Table) -> Result<Option<Mode>, String> {
    let Some(bridge) = config.get("bridge") else {
        return Ok(None);
    };
    let bridge: Bridge = bridge
        .clone()
        .try_into()
        .map_err(|e| format!("[bridge]: {e}"))?;
    bridge
        .autonomy
        .map(|name| Mode::named(&name).map_err(|e| format!("[bridge] autonomy: {e}")))
        .transpose()
}

/// `--autonomy` of `theseus dispatch` and `theseus watch`: a level, or the mode that names it.
pub fn level(s: &str) -> Result<Autonomy, String> {
    match Mode::named(s)? {
        Mode::Yolo => Err(
            "yolo starts what Theseus offers on the bridge, so it is a mode of `theseus tui`; \
             auto sends every ready Task here"
                .into(),
        ),
        mode => Ok(mode.level()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_option_beats_the_configuration_and_pilot_is_nobodys_order() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        let user = dir.path().join("user.toml");
        let both = Config {
            path: config.clone(),
            user: Some(user.clone()),
        };
        let open = |option| Standing::open(option, &both);
        assert_eq!(open(None).unwrap().mode(), Mode::Pilot);
        assert!(
            open(None)
                .unwrap()
                .describe()
                .contains("how Theseus starts")
        );
        std::fs::write(&config, "[budget]\n[bridge]\nautonomy = \"yolo\"\n").unwrap();
        assert_eq!(open(None).unwrap().mode(), Mode::Yolo);
        assert_eq!(open(Some(Mode::Ask)).unwrap().mode(), Mode::Ask);
        // the ship's own over the user's default
        std::fs::write(&user, "[bridge]\nautonomy = \"auto\"\n").unwrap();
        assert_eq!(open(None).unwrap().mode(), Mode::Yolo);
        std::fs::write(&config, "[budget]\n").unwrap();
        assert_eq!(open(None).unwrap().mode(), Mode::Auto);
        std::fs::write(&config, "[bridge]\nautonomy = \"L0\"\n").unwrap();
        assert_eq!(open(None).unwrap().mode(), Mode::Ask);
        std::fs::write(&config, "[bridge]\nautonomy = \"wild\"\n").unwrap();
        let refused = open(None).err().unwrap();
        assert!(
            refused.contains("\"wild\" is not one of ask, pilot, auto, yolo"),
            "{refused}"
        );
        assert_eq!(level("auto"), Ok(Autonomy::L2));
        assert_eq!(level("L1"), Ok(Autonomy::L1));
        assert!(level("yolo").is_err());
    }

    #[test]
    fn a_change_waits_for_the_ledger_and_never_creates_it() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.db");
        let standing = Standing::new(Mode::Pilot, None);
        standing.set(&db, Mode::Auto, "Shift+Tab").unwrap();
        standing.set(&db, Mode::Yolo, "Shift+Tab").unwrap();
        assert!(!db.exists());
        assert_eq!((standing.mode(), standing.order()), (Mode::Yolo, None));

        drop(Ledger::open(&db).unwrap());
        standing.record(&db).unwrap();
        let order = standing.order().unwrap();
        let l = Ledger::open(&db).unwrap();
        assert!(l.in_force(order).unwrap());
        let said: Vec<_> = l
            .mode_changes()
            .unwrap()
            .into_iter()
            .map(|c| (c.was, c.mode, c.who, c.how))
            .collect();
        let row = |was, mode| (Some(was), mode, "sovereign".to_owned(), "Shift+Tab".into());
        assert_eq!(
            said,
            [row(Mode::Pilot, Mode::Auto), row(Mode::Auto, Mode::Yolo)]
        );

        // Another session's change does not end this one's order; its own does.
        let other = Standing::new(Mode::Ask, Some("--autonomy ask".into()));
        other.record(&db).unwrap();
        assert!(l.in_force(order).unwrap());
        standing.set(&db, Mode::Ask, "/autonomy ask").unwrap();
        assert!(!l.in_force(order).unwrap());
        assert_eq!(standing.order(), None);
    }
}
