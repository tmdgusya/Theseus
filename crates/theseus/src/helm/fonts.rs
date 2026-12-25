//! Fonts on the bridge: the line on the opening screen, `/fonts` and what goes with it, and the
//! cards. All of it is looked up, fetched and changed on threads of its own, so that the box
//! never waits.

use std::sync::{Arc, Mutex};
use std::thread;

use theseus_tui::{Fonts as Line, Reply};

use super::Helm;
use crate::fonts::{CASCADIA, D2CODING, How, Lack, Machine, Place, TOOK_BACK, Why};
use crate::fonts::{elsewhere, install, look, loose, note, peek, plan, report, set, settled, undo};
use crate::lock;

/// How to ask for it here.
const TYPED: How = How {
    install: "/fonts install",
    set: "/fonts set",
    undo: "/fonts undo",
};
const FROM_LINE: &str = "you, on the opening screen";
const FROM_CARD: &str = "you, on the card that showed the change";

/// What is noted when an offer was answered; it is not made again.
const NO_FONTS: &str = "not now";
const HOW_SHOWN: &str = "shown";
const NO_KOREAN: &str = "leave Korean as it is";

const APART: &str = "Korean letters stand too far apart in this terminal.";

/// `/fonts`, and what can follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ask {
    Show,
    Install,
    /// Show what would bring Korean letters closer together, on a card that does it.
    Set,
    Undo,
}

pub(super) struct Fonts {
    machine: Machine,
    pub(super) state: Arc<Mutex<State>>,
}

#[derive(Default)]
pub(super) struct State {
    /// What was found when the bridge opened, or after installing. `None`: not looked yet.
    pub(super) lack: Option<Result<Lack, Why>>,
    /// What stands on the opening screen or the card about it.
    line: Option<Line>,
    /// What that offers.
    about: About,
    /// They are being installed.
    busy: bool,
    /// Korean was written, and how it is drawn has been looked at.
    pub(super) read: bool,
}

/// What a yes means.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum About {
    #[default]
    Missing,
    /// Korean letters stand too far apart: what would mend it, or what to say instead.
    Apart(Result<String, String>),
    /// That change, seen.
    Change,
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
    (!settled(m, &[NO_FONTS, HOW_SHOWN])).then(|| Line::Offer {
        text,
        short: short.to_owned(),
        yes: yes.to_owned(),
    })
}

/// Whether Korean letters stand too far apart here, and what a yes to mending it shows.
fn apart(m: &Machine) -> Option<Result<String, String>> {
    if settled(m, &[NO_KOREAN, TOOK_BACK]) {
        return None;
    }
    let found = loose(m).ok()??;
    let told = found.told();
    Some(match plan(m, found) {
        Ok(plan) => Ok(plan.told(m, TYPED.undo)),
        Err(why) => Err(format!("{told}\nI cannot set it: {why}.")),
    })
}

fn see(fix: &Result<String, String>) -> String {
    match fix {
        Ok(_) => "See the fix".into(),
        Err(_) => "Tell me more".into(),
    }
}

fn change_card(change: String) -> Line {
    Line::Card {
        text: "This brings Korean letters closer together. Set it?".into(),
        more: change,
        yes: "Set it for me".into(),
    }
}

impl Fonts {
    /// Looks at the fonts of `machine` in the background. It writes nothing.
    fn new(machine: Machine) -> Fonts {
        let state = Arc::<Mutex<State>>::default();
        let (m, found) = (machine.clone(), state.clone());
        thread::spawn(move || {
            let lack = peek(&m);
            let line = offer(&m, &lack);
            // someone who reads Korean sees it at once; others may once they write some
            let fix = match &line {
                None if m.speaks_korean() => apart(&m),
                _ => None,
            };
            let mut state = lock(&found);
            state.lack = Some(lack);
            if state.busy || state.line.is_some() {
                return;
            }
            state.line = line;
            if let Some(fix) = fix {
                state.line = Some(Line::Offer {
                    text: APART.into(),
                    short: "Korean too wide?".into(),
                    yes: see(&fix),
                });
                state.about = About::Apart(fix);
            }
        });
        Fonts { machine, state }
    }

    pub(super) fn line(&self) -> Option<Line> {
        lock(&self.state).line.clone()
    }

    /// The user wrote `words`. The first time there is Korean among them, what is wrong with how
    /// it is drawn is offered to be mended, once: the next message takes the card away.
    fn read(&self, words: &str) {
        let korean = words
            .chars()
            .any(|c| matches!(c, '가'..='힣' | 'ㄱ'..='ㅣ'));
        let mut state = lock(&self.state);
        if state.busy || state.about == About::Change {
            return;
        }
        if matches!(state.about, About::Apart(_)) && matches!(state.line, Some(Line::Card { .. })) {
            state.line = None;
        }
        if !korean || std::mem::replace(&mut state.read, true) {
            return;
        }
        drop(state);
        let (m, state) = (self.machine.clone(), self.state.clone());
        thread::spawn(move || {
            let Some(fix) = apart(&m) else { return };
            let mut state = lock(&state);
            if state.busy || state.about == About::Change {
                return;
            }
            state.line = Some(Line::Card {
                text: APART.into(),
                more: String::new(),
                yes: see(&fix),
            });
            state.about = About::Apart(fix);
        });
    }

    /// Installs in the background, and gives `then` how it went.
    fn install(&self, by: &'static str, then: impl FnOnce(Reply) + Send + 'static) -> Reply {
        {
            let mut state = lock(&self.state);
            if state.busy {
                return Err("I am fetching them already".into());
            }
            state.busy = true;
            state.about = About::Missing;
            state.line = Some(Line::Busy("Fetching the fonts. You can go on.".into()));
        }
        let (m, state) = (self.machine.clone(), self.state.clone());
        thread::spawn(move || {
            let came = match install(&m, by, &[&D2CODING, &CASCADIA]) {
                Ok(said) => Ok(format!("Fonts: {said}")),
                Err(why) if why.again => Err(format!(
                    "The fonts are not ready: {why}. {} tries again.",
                    TYPED.install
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

    /// The user wrote `words`.
    pub(super) fn fonts_read(&self, words: &str) {
        if let Some(fonts) = &self.fonts {
            fonts.read(words);
        }
    }

    /// `/fonts` and what goes with it. What comes of it is news.
    pub(super) fn fonts_said(&self, ask: Ask) -> Reply {
        let fonts = self
            .fonts
            .as_ref()
            .ok_or("nothing is known about fonts here")?;
        let (m, ctx) = (fonts.machine.clone(), self.ctx.clone());
        match ask {
            Ask::Show => {
                thread::spawn(move || ctx.tell(Ok(report(&m, &TYPED))));
                Ok(String::new())
            }
            Ask::Install => {
                if let Some(why) = elsewhere(m.place()) {
                    return Err(format!("No fonts to install here: {why}. /fonts says how."));
                }
                fonts.install(TYPED.install, move |came| ctx.tell(came))?;
                Ok("I am fetching the fonts, and say here how it went.".into())
            }
            Ask::Set => {
                let state = fonts.state.clone();
                thread::spawn(move || {
                    let found = match loose(&m) {
                        Ok(Some(found)) => found,
                        Ok(None) => {
                            return ctx
                                .tell(Ok("Korean letters stand as they should here.".into()));
                        }
                        Err(why) => {
                            return ctx.tell(Err(format!(
                                "How Korean letters stand cannot be told: {why}. /fonts says what helps."
                            )));
                        }
                    };
                    let told = found.told();
                    match plan(&m, found) {
                        Ok(plan) => {
                            let mut state = lock(&state);
                            state.line = Some(change_card(plan.told(&m, TYPED.undo)));
                            state.about = About::Change;
                        }
                        Err(why) => ctx.tell(Err(format!("{told} I cannot set it: {why}."))),
                    }
                });
                Ok(String::new())
            }
            Ask::Undo => {
                thread::spawn(move || {
                    ctx.tell(undo(&m, TYPED.undo).map_err(|why| {
                        format!("Not all was taken back: {why}. {} tries again.", TYPED.undo)
                    }));
                });
                Ok(String::new())
            }
        }
    }

    /// Why what `ask` does makes no sense now, for the card that offers it.
    pub(super) fn fonts_moot(&self, ask: Ask) -> Option<String> {
        let fonts = self.fonts.as_ref()?;
        if ask == Ask::Undo {
            let set = crate::fonts::is_set(&fonts.machine);
            return (!set).then(|| "I have changed nothing for Korean letters here".into());
        }
        let state = lock(&fonts.state);
        match state.lack.as_ref()? {
            _ if ask != Ask::Install => None,
            _ if state.busy => Some("I am fetching them already".into()),
            Ok(lack) => lack
                .nothing()
                .then(|| "every character has a font here already".into()),
            Err(why) => {
                (!why.again && fonts.machine.place() != Place::Mac).then(|| why.to_string())
            }
        }
    }

    /// What was picked on the opening screen's line or on the card.
    pub(super) fn fonts_picked(&self, yes: bool) -> Reply {
        let fonts = self
            .fonts
            .as_ref()
            .ok_or("nothing is known about fonts here")?;
        let m = &fonts.machine;
        let about = lock(&fonts.state).about.clone();
        let noted = |by: &str, what: &str| {
            let mut state = lock(&fonts.state);
            state.line = None;
            state.about = About::Missing;
            note(m, by, what, &[])
                .map_err(|e| format!("I could not note that down, and will ask again: {e}"))
        };
        match (about, yes) {
            // the line itself says how it goes
            (About::Missing, true) if m.place() != Place::Ssh => fonts.install(FROM_LINE, |_| {}),
            (About::Missing, true) => {
                noted(FROM_LINE, HOW_SHOWN)?;
                Ok(report(m, &TYPED))
            }
            (About::Missing, false) => noted(FROM_LINE, NO_FONTS).map(|()| String::new()),
            (About::Apart(Ok(change)), true) => {
                let mut state = lock(&fonts.state);
                state.line = Some(change_card(change));
                state.about = About::Change;
                Ok(String::new())
            }
            (About::Apart(Err(said)), true) => {
                noted("you", NO_KOREAN)?;
                Ok(format!("{said} /fonts tells it again."))
            }
            (About::Apart(_) | About::Change, false) => {
                noted("you", NO_KOREAN).map(|()| String::new())
            }
            (About::Change, true) => {
                {
                    let mut state = lock(&fonts.state);
                    if std::mem::replace(&mut state.busy, true) {
                        return Err("I am fetching fonts already; try again in a moment".into());
                    }
                    state.line = None;
                    state.about = About::Missing;
                }
                let (m, ctx, state) = (m.clone(), self.ctx.clone(), fonts.state.clone());
                thread::spawn(move || {
                    let came = set(&m, FROM_CARD).map_err(|why| {
                        format!("Nothing was changed: {why}. {} tries again.", TYPED.set)
                    });
                    lock(&state).busy = false;
                    ctx.tell(came);
                });
                Ok("I am setting it, and say here how it went. You can go on.".into())
            }
        }
    }
}
