//! Fonts on the bridge: the line on the opening screen, `/fonts`, and the card Theseus offers it
//! on. All of it is looked up and fetched on threads of its own, so that the box never waits.

use std::sync::{Arc, Mutex};
use std::thread;

use theseus_tui::{Fonts as Line, Reply};

use super::Helm;
use crate::fonts::{CASCADIA, D2CODING, Lack, Machine, Place, Why, install, look, note, settled};
use crate::fonts::{elsewhere, peek, report};
use crate::lock;

/// How to ask for it here.
const HOW: &str = "/fonts install";
const FROM_LINE: &str = "you, on the opening screen";

pub(super) struct Fonts {
    machine: Machine,
    pub(super) state: Arc<Mutex<State>>,
}

#[derive(Default)]
pub(super) struct State {
    /// What was found when the bridge opened, or after installing. `None`: not looked yet.
    pub(super) lack: Option<Result<Lack, Why>>,
    /// What the opening screen says about it.
    line: Option<Line>,
    /// They are being installed.
    busy: bool,
}

/// What the opening screen offers, where that makes sense at all.
fn offer(m: &Machine, lack: &Result<Lack, Why>) -> Option<Line> {
    let (text, short, yes) = match lack {
        Ok(lack) if lack.nothing() => return None,
        Ok(lack) => {
            let signs = lack.lines || lack.dots || !lack.signs.is_empty();
            let what = match (lack.korean, signs) {
                (true, true) => "Korean text and some signs have",
                (true, false) => "Korean text has",
                _ => "Some signs have",
            };
            (
                format!("{what} no font here yet."),
                "Font missing",
                "Install",
            )
        }
        // whoever sits at the other end knows what they see
        Err(_) if m.place() == Place::Ssh => (
            "See boxes? Your own computer lacks a font.".to_owned(),
            "See boxes?",
            "Show how",
        ),
        // a guess would only be in the way
        Err(_) => return None,
    };
    (!settled(m)).then(|| Line::Offer {
        text,
        short: short.to_owned(),
        yes: yes.to_owned(),
    })
}

impl Fonts {
    /// Looks at the fonts of `machine` in the background. It writes nothing.
    fn new(machine: Machine) -> Fonts {
        let state = Arc::<Mutex<State>>::default();
        let (m, found) = (machine.clone(), state.clone());
        thread::spawn(move || {
            let lack = peek(&m);
            let line = offer(&m, &lack);
            let mut state = lock(&found);
            state.lack = Some(lack);
            if !state.busy {
                state.line = line;
            }
        });
        Fonts { machine, state }
    }

    pub(super) fn line(&self) -> Option<Line> {
        lock(&self.state).line.clone()
    }

    /// Installs in the background, and gives `then` how it went.
    fn install(&self, by: &'static str, then: impl FnOnce(Reply) + Send + 'static) -> Reply {
        {
            let mut state = lock(&self.state);
            if state.busy {
                return Err("I am fetching them already".into());
            }
            state.busy = true;
            state.line = Some(Line::Busy("Fetching the fonts. You can go on.".into()));
        }
        let (m, state) = (self.machine.clone(), self.state.clone());
        thread::spawn(move || {
            let came = match install(&m, by, &[&D2CODING, &CASCADIA]) {
                Ok(said) => Ok(format!("Fonts: {said}")),
                Err(why) if why.again => Err(format!(
                    "The fonts are not ready: {why}. {HOW} tries again."
                )),
                Err(why) => Err(format!("No fonts to install here: {why}.")),
            };
            let lack = look(&m);
            {
                let mut state = lock(&state);
                state.busy = false;
                state.lack = Some(lack);
                state.line = (by == FROM_LINE).then(|| Line::Over(came.clone()));
            }
            then(came);
        });
        Ok(String::new())
    }
}

impl Helm {
    /// Sees to it that the terminal has fonts for what the bridge shows, if the user wants that.
    pub fn with_fonts(mut self, machine: Machine) -> Helm {
        self.fonts = Some(Fonts::new(machine));
        self
    }

    /// `/fonts` and `/fonts install`. What comes of it is news.
    pub(super) fn fonts_said(&self, wants: bool) -> Reply {
        let fonts = self
            .fonts
            .as_ref()
            .ok_or("nothing is known about fonts here")?;
        if !wants {
            let (m, ctx) = (fonts.machine.clone(), self.ctx.clone());
            thread::spawn(move || ctx.tell(Ok(report(&m, HOW))));
            return Ok(String::new());
        }
        if let Some(why) = elsewhere(fonts.machine.place()) {
            return Err(format!("No fonts to install here: {why}. /fonts says how."));
        }
        let ctx = self.ctx.clone();
        fonts.install(HOW, move |came| ctx.tell(came))?;
        Ok("I am fetching the fonts, and say here how it went.".into())
    }

    /// Why installing makes no sense now, for the card that offers it.
    pub(super) fn fonts_moot(&self) -> Option<String> {
        let state = lock(&self.fonts.as_ref()?.state);
        match state.lack.as_ref()? {
            _ if state.busy => Some("I am fetching them already".into()),
            Ok(lack) => lack
                .nothing()
                .then(|| "every character has a font here already".into()),
            Err(why) => (!why.again && self.fonts.as_ref()?.machine.place() != Place::Mac)
                .then(|| why.to_string()),
        }
    }

    /// What was picked on the opening screen's line.
    pub(super) fn fonts_picked(&self, yes: bool) -> Reply {
        let fonts = self
            .fonts
            .as_ref()
            .ok_or("nothing is known about fonts here")?;
        let m = &fonts.machine;
        if yes && m.place() != Place::Ssh {
            // the line itself says how it goes
            return fonts.install(FROM_LINE, |_| {});
        }
        lock(&fonts.state).line = None;
        note(m, FROM_LINE, if yes { "shown" } else { "not now" }, &[])
            .map_err(|e| format!("I could not note that down, and will ask again: {e}"))?;
        Ok(match yes {
            true => report(m, HOW),
            false => String::new(),
        })
    }
}
