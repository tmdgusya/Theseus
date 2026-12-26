//! Fonts on the bridge: the line on the opening screen, `/fonts` and what goes with it, and the
//! cards. All of it is looked up, fetched and changed on threads of its own, so that the box
//! never waits.

use std::sync::{Arc, Mutex};
use std::thread;

use theseus_lang::Phrase;
use theseus_tui::{Fonts as Line, Reply};

use super::Helm;
use crate::fonts::{CASCADIA, D2CODING, FROM_LINE, How, Lack, Machine, Place, TOOK_BACK, Why};
use crate::fonts::{elsewhere, install, look, loose, note, peek, plan, report, set, settled, undo};
use crate::lock;

/// How to ask for it here.
const TYPED: How = How {
    install: "/fonts install",
    set: "/fonts set",
    undo: "/fonts undo",
};
const FROM_CARD: &str = "you, on the card that showed the change";

/// What is noted when an offer was answered; it is not made again.
const NO_FONTS: &str = "not now";
const HOW_SHOWN: &str = "shown";
const NO_KOREAN: &str = "leave Korean as it is";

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
    Apart(Result<Phrase, Phrase>),
    /// That change, seen.
    Change,
}

/// What the opening screen offers, where that makes sense at all.
fn offer(m: &Machine, lack: &Result<Lack, Why>) -> Option<Line> {
    let (text, short, yes) = match lack {
        Ok(lack) if lack.nothing() => return None,
        Ok(lack) => {
            let signs = lack.lines || lack.dots || !lack.signs.is_empty();
            let text = match (lack.korean, signs) {
                (true, true) => Phrase::of(|l| l.fonts.korean_and_symbols),
                (true, false) => Phrase::of(|l| l.fonts.korean_boxes),
                _ => Phrase::of(|l| l.fonts.symbol_boxes),
            };
            (
                text,
                Phrase::of(|l| l.fonts.boxes_short),
                Phrase::of(|l| l.fonts.get_a_font),
            )
        }
        // whoever sits at the other end knows what they see
        Err(_) if m.place() == Place::Ssh => (
            Phrase::of(|l| l.fonts.see_boxes),
            Phrase::of(|l| l.fonts.see_boxes_short),
            Phrase::of(|l| l.fonts.show_how),
        ),
        // a guess would only be in the way
        Err(_) => return None,
    };
    (!settled(m, &[NO_FONTS, HOW_SHOWN])).then_some(Line::Offer { text, short, yes })
}

/// Whether Korean letters stand too far apart here, and what a yes to mending it shows.
fn apart(m: &Machine) -> Option<Result<Phrase, Phrase>> {
    if settled(m, &[NO_KOREAN, TOOK_BACK]) {
        return None;
    }
    let found = loose(m).ok()??;
    let told = found.told();
    Some(match plan(m, found) {
        Ok(plan) => Ok(plan.told(m, TYPED.undo)),
        Err(why) => Err(cannot_set(&told, "\n", &why)),
    })
}

/// What is wrong, and why Theseus cannot mend it.
fn cannot_set(told: &Phrase, between: &str, why: &Why) -> Phrase {
    Phrase::with(|lang| {
        let why = lang.fonts.cannot_set(&why.text.is(lang));
        format!("{}{between}{why}", told.is(lang))
    })
}

fn see(fix: &Result<Phrase, Phrase>) -> Phrase {
    match fix {
        Ok(_) => Phrase::of(|l| l.fonts.see_fix),
        Err(_) => Phrase::of(|l| l.fonts.tell_more),
    }
}

fn change_card(change: Phrase) -> Line {
    Line::Card {
        text: Phrase::of(|l| l.fonts.set_it),
        more: change,
        yes: Phrase::of(|l| l.fonts.set_button),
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
                    text: Phrase::of(|l| l.fonts.apart),
                    short: Phrase::of(|l| l.fonts.too_wide),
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
                text: Phrase::of(|l| l.fonts.apart),
                more: Phrase::default(),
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
                return Err(Phrase::of(|l| l.fonts.fetching_already));
            }
            state.busy = true;
            state.about = About::Missing;
            state.line = Some(Line::Busy(Phrase::of(|l| l.fonts.fetching)));
        }
        let (m, state) = (self.machine.clone(), self.state.clone());
        thread::spawn(move || {
            let came = match install(&m, by, &[&D2CODING, &CASCADIA]) {
                Ok(said) => Ok(Phrase::with(|lang| lang.fonts.told(&said.is(lang)))),
                Err(why) if why.again => Err(Phrase::with(|lang| {
                    lang.fonts.not_ready(&why.text.is(lang), &TYPED.install)
                })),
                Err(why) => Err(Phrase::with(|lang| {
                    lang.fonts.none_here(&why.text.is(lang))
                })),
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
        Ok(Phrase::default())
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
            .ok_or_else(|| Phrase::of(|l| l.fonts.unknown))?;
        let (m, ctx) = (fonts.machine.clone(), self.ctx.clone());
        match ask {
            Ask::Show => {
                thread::spawn(move || ctx.tell(Ok::<_, Phrase>(report(&m, &TYPED))));
                Ok(Phrase::default())
            }
            Ask::Install => {
                if let Some(why) = elsewhere(m.place()) {
                    return Err(Phrase::with(|lang| {
                        lang.fonts.none_here_how(&why.text.is(lang))
                    }));
                }
                fonts.install(TYPED.install, move |came| ctx.tell(came))?;
                Ok(Phrase::of(|l| l.fonts.i_am_fetching))
            }
            Ask::Set => {
                let state = fonts.state.clone();
                thread::spawn(move || {
                    let found = match loose(&m) {
                        Ok(Some(found)) => found,
                        Ok(None) => {
                            return ctx.tell(Ok::<_, Phrase>(Phrase::of(|l| l.fonts.korean_fine)));
                        }
                        Err(why) => {
                            return ctx.tell(Err(Phrase::with(|lang| {
                                lang.fonts.cannot_tell(&why.text.is(lang))
                            })));
                        }
                    };
                    let told = found.told();
                    match plan(&m, found) {
                        Ok(plan) => {
                            let mut state = lock(&state);
                            state.line = Some(change_card(plan.told(&m, TYPED.undo)));
                            state.about = About::Change;
                        }
                        Err(why) => ctx.tell(Err(cannot_set(&told, " ", &why))),
                    }
                });
                Ok(Phrase::default())
            }
            Ask::Undo => {
                thread::spawn(move || {
                    ctx.tell(undo(&m, TYPED.undo).map_err(|why| {
                        Phrase::with(|lang| {
                            lang.fonts.not_all_back(&why.text.is(lang), &TYPED.undo)
                        })
                    }));
                });
                Ok(Phrase::default())
            }
        }
    }

    /// Why what `ask` does makes no sense now, for the card that offers it.
    pub(super) fn fonts_moot(&self, ask: Ask) -> Option<Phrase> {
        let fonts = self.fonts.as_ref()?;
        if ask == Ask::Undo {
            let set = crate::fonts::is_set(&fonts.machine);
            return (!set).then(|| Phrase::of(|l| l.fonts.nothing_changed_here));
        }
        let state = lock(&fonts.state);
        match state.lack.as_ref()? {
            _ if ask != Ask::Install => None,
            _ if state.busy => Some(Phrase::of(|l| l.fonts.fetching_already)),
            Ok(lack) => lack
                .nothing()
                .then(|| Phrase::of(|l| l.fonts.all_here_already)),
            Err(why) => {
                (!why.again && fonts.machine.place() != Place::Mac).then(|| why.text.clone())
            }
        }
    }

    /// What was picked on the opening screen's line or on the card.
    pub(super) fn fonts_picked(&self, yes: bool) -> Reply {
        let fonts = self
            .fonts
            .as_ref()
            .ok_or_else(|| Phrase::of(|l| l.fonts.unknown))?;
        let m = &fonts.machine;
        let about = lock(&fonts.state).about.clone();
        let noted = |by: &str, what: &str| {
            let mut state = lock(&fonts.state);
            state.line = None;
            state.about = About::Missing;
            note(m, by, what, &[])
                .map_err(|e| Phrase::with(|lang| lang.fonts.not_noted(&e.is(lang))))
        };
        match (about, yes) {
            // the line itself says how it goes
            (About::Missing, true) if m.place() != Place::Ssh => fonts.install(FROM_LINE, |_| {}),
            (About::Missing, true) => {
                noted(FROM_LINE, HOW_SHOWN)?;
                Ok(report(m, &TYPED))
            }
            (About::Missing, false) => noted(FROM_LINE, NO_FONTS).map(|()| Phrase::default()),
            (About::Apart(Ok(change)), true) => {
                let mut state = lock(&fonts.state);
                state.line = Some(change_card(change));
                state.about = About::Change;
                Ok(Phrase::default())
            }
            (About::Apart(Err(said)), true) => {
                noted("you", NO_KOREAN)?;
                Ok(Phrase::with(|lang| lang.fonts.tells_again(&said.is(lang))))
            }
            (About::Apart(_) | About::Change, false) => {
                noted("you", NO_KOREAN).map(|()| Phrase::default())
            }
            (About::Change, true) => {
                {
                    let mut state = lock(&fonts.state);
                    if std::mem::replace(&mut state.busy, true) {
                        return Err(Phrase::of(|l| l.fonts.fetching_wait));
                    }
                    state.line = None;
                    state.about = About::Missing;
                }
                let (m, ctx, state) = (m.clone(), self.ctx.clone(), fonts.state.clone());
                thread::spawn(move || {
                    let came = set(&m, FROM_CARD).map_err(|why| {
                        Phrase::with(|lang| lang.fonts.not_changed(&why.text.is(lang), &TYPED.set))
                    });
                    lock(&state).busy = false;
                    ctx.tell(came);
                });
                Ok(Phrase::of(|l| l.fonts.setting))
            }
        }
    }
}
