//! How much Theseus may do by itself on this bridge: the mode in force, how the sovereign sets it,
//! and what it means in words. A mode lasts for one session. It opens as `--autonomy` or the
//! configuration says, and only the sovereign's own act on the bridge changes it. A project's own
//! file may only make Theseus ask more: a crew can write it, and a cloned repository can bring one.
//!
//! Every change is in the ledger (`spec/Conversation.tla` `SetMode`). A ledger that does not exist
//! yet is not created for one: the change waits here until something else is written, and until
//! then there is nothing that yolo could start.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use theseus_host::ledger::{Autonomy, Ledger, Mode, ModeChangeId, NewModeChange, TaskId};

use crate::config::{Config, MODES, typed};
use crate::lock;

/// The mode of this session, shared by everything on the bridge that decides by it.
#[derive(Clone)]
pub struct Standing(Arc<Mutex<State>>);

struct State {
    /// This bridge's name in the ledger: a standing order covers what its own answers offered.
    bridge: String,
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
    /// What the sovereign has to hear about how the mode was chosen.
    notice: Option<String>,
}

impl Standing {
    /// `given`: what asked for `mode`, an option or a configuration file. `None`: it is the
    /// default, which nobody has to have asked for.
    pub fn new(mode: Mode, given: Option<String>) -> Standing {
        let mut state = State {
            bridge: name(),
            mode,
            set: None,
            session: None,
            recorded: None,
            waiting: Vec::new(),
            told: BTreeSet::new(),
            notice: None,
        };
        if let Some(how) = given {
            state.change(None, how);
        }
        Standing(Arc::new(Mutex::new(state)))
    }

    /// The mode a session opens in: the option, else the user's own configuration, else pilot;
    /// and without the option no more than the project's own file allows.
    pub fn open(option: Option<Mode>, config: &Config) -> Result<Standing, String> {
        if let Some(mode) = option {
            return Ok(Standing::new(mode, Some(format!("--autonomy {mode}"))));
        }
        let mine = config
            .user
            .as_deref()
            .map(configured)
            .transpose()?
            .flatten();
        let level = mine.unwrap_or(Mode::Pilot);
        let given = |path: &Path| Some(format!("[bridge] autonomy in {}", path.display()));
        let by_user = mine.and(config.user.as_deref()).and_then(given);
        Ok(match configured(&config.path)? {
            Some(asked) if asks_less(asked, level) => {
                let standing = Standing::new(level, by_user);
                lock(&standing.0).notice = Some(ignored(config, asked, level));
                standing
            }
            Some(asked) if asked != level || mine.is_none() => {
                Standing::new(asked, given(&config.path))
            }
            _ => Standing::new(level, by_user),
        })
    }

    /// What the sovereign has to hear when the bridge opens; said once.
    pub fn notice(&self) -> Option<String> {
        lock(&self.0).notice.take()
    }

    pub fn bridge(&self) -> String {
        lock(&self.0).bridge.clone()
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
             ready work goes out when you say /dispatch. In pilot and auto, work that only plans \
             also starts what it plans for the same goal; its card says so. Other parts wait on one \
             card.\n\n\
             Yolo covers what I offer from then on; earlier offers keep their choice, and work \
             you stopped starts again only when you choose it. It never \
             answers a question that waits for you (a Petition), approves a change to your \
             principles (the Philosophy) or to my own core rules (the keel), or lifts a spending \
             limit.\n\n\
             Shift+Tab goes to the next mode, and asks before yolo; /autonomy yolo goes to the \
             one you name. It lasts \
             until you close Theseus. To start in one every time, put `autonomy = \"yolo\"` under \
             `[bridge]` in ~/.config/theseus/config.toml. The same line in a project's own \
             .theseus/config.toml can only make me ask more, never less.",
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
            let id = ledger
                .record_mode_in(Some(&self.bridge), &next)
                .map_err(|e| e.to_string())?;
            self.session.get_or_insert(id);
            self.recorded = Some(id);
            self.waiting.remove(0);
        }
        Ok(())
    }
}

/// A name no other bridge has or had: its process, when it opened, and which one of that process.
fn name() -> String {
    static OPENED: AtomicU64 = AtomicU64::new(0);
    let at = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.6fZ");
    let nth = OPENED.fetch_add(1, Ordering::Relaxed);
    format!("pid {} at {at} #{nth}", std::process::id())
}

/// What a mode does, in a line.
fn means(mode: Mode) -> &'static str {
    match mode {
        Mode::Ask => "every piece of work waits until you start it, the parts of a plan too",
        Mode::Pilot => {
            "you start what I offer; the parts of its plan for the same goal follow by themselves"
        }
        Mode::Auto => "as in pilot, and /dispatch sends out all ready work without a question",
        Mode::Yolo => "what I offer starts by itself, and so does all other ready work",
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bridge {
    autonomy: Option<Named>,
}

/// A mode by its name.
#[derive(Deserialize)]
#[serde(try_from = "String")]
struct Named(Mode);

impl TryFrom<String> for Named {
    type Error = String;

    fn try_from(name: String) -> Result<Named, String> {
        let mode = Mode::named(&name).map_err(|_| MODES.to_owned())?;
        Ok(Named(mode))
    }
}

/// `[bridge] autonomy` of the configuration file at `path`, which need not exist. Its other tables
/// are other readers'.
fn configured(path: &Path) -> Result<Option<Mode>, String> {
    #[derive(Deserialize)]
    struct File {
        bridge: Option<Bridge>,
    }
    let (file, _) = Config::alone(path).parse("bridge", typed::<File>)?;
    let named = file.bridge.and_then(|bridge| bridge.autonomy);
    Ok(named.map(|Named(mode)| mode))
}

/// Theseus asks less in `mode` than in `than`.
fn asks_less(mode: Mode, than: Mode) -> bool {
    let place = |m| Mode::ALL.iter().position(|x| *x == m);
    place(mode) > place(than)
}

/// Says that the project's file asked for more than the user allows, and how they choose it.
fn ignored(config: &Config, asked: Mode, level: Mode) -> String {
    let always = config.user.as_ref().map_or_else(String::new, |user| {
        format!(
            " To start in it every time, put `autonomy = \"{asked}\"` under `[bridge]` in {}.",
            user.display()
        )
    });
    format!(
        "This project's file {} asks me to start in {asked} mode. I did not: only you decide that \
         I ask less, so this is {level} mode. If you want {asked}, type /autonomy {asked}.{always}",
        config.path.display()
    )
}

/// The answer to switching to yolo by name or on a card: what goes unasked, what does not, and the
/// way out. A card shows four lines of it.
pub fn yolo_begins() -> String {
    format!(
        "yolo · I now start what I offer you here, and all ready work, without asking. {}",
        theseus_host::bridge::YOLO
    )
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

    fn wants(path: &Path, mode: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("[budget]\n[bridge]\nautonomy = \"{mode}\"\n")).unwrap();
    }

    #[test]
    fn the_option_beats_the_configuration_and_pilot_is_nobodys_order() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("home/config.toml");
        let config = Config {
            path: dir.path().join(".theseus/config.toml"),
            user: Some(user.clone()),
        };
        let open = |option| Standing::open(option, &config);
        assert_eq!(open(None).unwrap().mode(), Mode::Pilot);
        assert!(
            open(None)
                .unwrap()
                .describe()
                .contains("how Theseus starts")
        );
        wants(&user, "yolo");
        assert_eq!(open(None).unwrap().mode(), Mode::Yolo);
        assert_eq!(open(Some(Mode::Ask)).unwrap().mode(), Mode::Ask);
        wants(&user, "wild");
        let refused = open(None).err().unwrap();
        assert!(
            refused.contains("`autonomy` takes ask, pilot, auto or yolo")
                && refused.contains("home/config.toml"),
            "{refused}"
        );
        assert_eq!(level("auto"), Ok(Autonomy::L2));
        assert_eq!(level("L1"), Ok(Autonomy::L1));
        assert!(level("yolo").is_err());
    }

    /// Every pair of the user's level (`None`: they set none) and the project's.
    #[test]
    fn a_projects_file_can_only_make_theseus_ask_more() {
        let dir = tempfile::tempdir().unwrap();
        let (user, own) = (dir.path().join("user.toml"), dir.path().join("own.toml"));
        let config = Config {
            path: own.clone(),
            user: Some(user.clone()),
        };
        for mine in [None].into_iter().chain(Mode::ALL.map(Some)) {
            let _ = std::fs::remove_file(&user);
            if let Some(mode) = mine {
                wants(&user, mode.as_str());
            }
            let level = mine.unwrap_or(Mode::Pilot);
            for asked in Mode::ALL {
                wants(&own, asked.as_str());
                let standing = Standing::open(None, &config).unwrap();
                let case = format!("user {mine:?}, project {asked}");
                let less = asks_less(asked, level);
                assert_eq!(standing.mode(), if less { level } else { asked }, "{case}");
                let said = standing.notice();
                assert_eq!(said.is_some(), less, "{case}: {said:?}");
                if let Some(said) = said {
                    for part in [
                        "own.toml",
                        "user.toml",
                        &format!("/autonomy {asked}"),
                        &format!("this is {level} mode"),
                    ] {
                        assert!(said.contains(part), "{case}: {said}");
                    }
                }
                assert_eq!(standing.notice(), None, "said once");
                // the option is the user's own word, whatever the project says
                let own_word = Standing::open(Some(Mode::Yolo), &config).unwrap();
                assert_eq!(own_word.mode(), Mode::Yolo);
                assert_eq!(own_word.notice(), None);
            }
        }
        // a World named on the command line goes without the user's file, not without the rule
        wants(&own, "yolo");
        let named = Standing::open(None, &Config::alone(&own)).unwrap();
        assert_eq!(named.mode(), Mode::Pilot);
        assert!(named.notice().unwrap().contains("/autonomy yolo"));
    }

    #[test]
    fn a_session_the_configuration_opens_in_yolo_says_so_in_the_ledger() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("user.toml");
        wants(&user, "yolo");
        let config = Config {
            path: dir.path().join("own.toml"),
            user: Some(user.clone()),
        };
        let db = dir.path().join("ledger.db");
        let l = Ledger::open(&db).unwrap();
        let standing = Standing::open(None, &config).unwrap();
        standing.record(&db).unwrap();
        let c = l.mode_change(standing.order().unwrap()).unwrap();
        assert_eq!((c.was, c.mode), (None, Mode::Yolo));
        assert_eq!(c.how, format!("[bridge] autonomy in {}", user.display()));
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
