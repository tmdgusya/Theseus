//! The first goal in the conversation (`spec/Genesis.tla`): what is open, what a key or a line
//! typed does about it, and the globe that shows the World coming to be. The words `Genesis` and
//! `World` never reach the screen: the owner states a goal, answers, and agrees to a card.

use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use theseus_genesis::{Event, Genesis, Line, STARTER, Stage};

use crate::app::{CAST_OFF, Prompt, Speaker, Tui};
use crate::connect::Typed;
use crate::talk::What;

/// How long the globe has the screen before the first question, and an answer's stream before
/// the next one. Enter cuts either short.
const GATHER: Duration = Duration::from_millis(3400);
const STREAM: Duration = Duration::from_millis(1500);
/// How long the globe takes to change size, and to light up.
const TURN: Duration = Duration::from_millis(800);
/// How long the globe stays after the agreement, and how long it takes to leave.
const FAREWELL: Duration = Duration::from_millis(4200);
const LEAVE: Duration = Duration::from_millis(900);

const AGREE: &str = "Looks right, start";
const CHANGE: &str = "Change it…";
const BACK: &str = "Back";
const SKIP: &str = "Skip";
const AGAIN: &str = "Try again";

pub(crate) fn question(q: Line) -> &'static str {
    match q {
        Line::Who => "Who will use it first?",
        Line::Why => "What gets better when it works?",
        Line::Rule => "If I can't have both, which wins: easy to use, or doing more?",
        Line::Goal => "What shall we work on?",
    }
}

/// Why a question is asked, for whoever asks back.
fn reason(q: Line) -> &'static str {
    match q {
        Line::Who => "The first user decides what \"good enough\" means.",
        Line::Why => {
            "I check every later step against this, so I can drop work that does not help."
        }
        Line::Rule => "It lets me settle small choices myself instead of asking you each time.",
        Line::Goal => "",
    }
}

fn suggestions(q: Line) -> &'static [&'static str] {
    match q {
        Line::Who => &["Just me", "My team", "Other people"],
        Line::Why => &["It saves time", "It earns money", "I learn something"],
        Line::Rule => &[
            "Easy to use, over doing more",
            "Doing more, over easy to use",
        ],
        Line::Goal => &[],
    }
}

/// The lines of the card, in its order.
pub(crate) const CARD: [Line; 4] = [Line::Why, Line::Rule, Line::Who, Line::Goal];

pub(crate) fn label(line: Line) -> &'static str {
    match line {
        Line::Why => "Why it matters",
        Line::Rule => "What wins",
        Line::Who => "Who it is for",
        Line::Goal => "First goal",
    }
}

pub(crate) fn line(g: &Genesis, l: Line) -> Option<&str> {
    match l {
        Line::Goal => Some(&g.goal),
        q => g.answer(q).text(),
    }
}

/// The globe over time.
#[derive(Debug, Clone)]
pub(crate) struct Show {
    pub born: Instant,
    pub streams: Vec<Instant>,
    lit: (f64, f64, Instant),
    /// How big, 0 (beside a question) to 1 (the whole sky): from, to, since.
    size: (f64, f64, Instant),
    pub agreed: Option<Instant>,
}

fn eased(since: Instant, of: Duration) -> f64 {
    let k = (since.elapsed().as_secs_f64() / of.as_secs_f64()).min(1.0);
    1.0 - (1.0 - k).powi(3)
}

impl Show {
    fn new(born: Instant, size: f64) -> Show {
        Show {
            born,
            streams: Vec::new(),
            lit: (0.0, 0.0, born),
            size: (size, size, born),
            agreed: None,
        }
    }

    pub fn size(&self) -> f64 {
        let (from, to, since) = self.size;
        from + (to - from) * eased(since, TURN)
    }

    pub fn lit(&self) -> f64 {
        let (from, to, since) = self.lit;
        from + (to - from) * eased(since, TURN * 2)
    }

    fn resize(&mut self, to: f64) {
        if self.size.1 != to {
            self.size = (self.size(), to, Instant::now());
        }
    }

    fn light(&mut self, to: f64) {
        self.streams.push(Instant::now());
        self.lit = (self.lit(), to, Instant::now());
    }

    /// How far it has turned: it arrives spinning and settles, and spins up once more when the
    /// owner agrees.
    pub fn spin(&self) -> f64 {
        let whirl = 4.5 * eased(self.born, GATHER);
        let last = self.agreed.map_or(0.0, |at| 5.0 * eased(at, FAREWELL));
        5.6 - self.born.elapsed().as_secs_f64() * 0.4 - whirl - last
    }

    /// How far it has left, 0 to 1.
    pub fn gone(&self) -> f64 {
        match self.agreed {
            Some(at) if at.elapsed() > FAREWELL => eased(at + FAREWELL, LEAVE),
            _ => 0.0,
        }
    }
}

/// The first goal as this TUI shows it.
pub(crate) struct FirstGoal {
    pub g: Genesis,
    /// What was said beside the conversation before it, and the conversation's last line then.
    pub since: usize,
    pub after: i64,
    pub globe: Option<Show>,
    /// The next question waits for the globe until then.
    held: Option<Instant>,
    /// The choice under the cursor.
    pub pick: Option<usize>,
    /// The card offers its lines to change.
    pub changing: bool,
    /// The version of the card the last frame drew: the only one that can be agreed to.
    pub shown: u32,
}

impl FirstGoal {
    pub fn holds(&self) -> bool {
        self.held.is_some_and(|until| Instant::now() < until)
    }

    pub fn moves(&self) -> bool {
        self.globe.is_some()
    }
}

impl Tui {
    /// Nobody has written this World yet: what is said first becomes the first goal.
    pub(crate) fn is_blank(&self) -> bool {
        let written = |c: &theseus_canon::Concept| c.is_type("World") || c.is_vision();
        match self.bundle.read("world.md") {
            Some(c) => c.text() == STARTER,
            None if self.world_page_broken() => false,
            None => !self.bundle.concepts().any(written),
        }
    }

    /// Takes in where the first goal stands now.
    pub(crate) fn watch_first_goal(&mut self) {
        if let Some(f) = &mut self.first_goal
            && f.globe.as_ref().is_some_and(|s| s.gone() >= 1.0)
        {
            f.globe = None;
        }
        let Some(g) = self.bridge.genesis() else {
            return;
        };
        let now = Instant::now();
        let Some(f) = &mut self.first_goal else {
            if g.is_over() {
                return self.recall_first_goal(g);
            }
            // one that appears while the bridge is open was just stated: it gets the whole show
            let typed = self.opened;
            let born = self.cast_off.map_or(now, |at| at + CAST_OFF);
            let mut show = Show::new(born, if typed { 1.0 } else { 0.0 });
            show.lit = (0.0, brightness(&g), now);
            self.first_goal = Some(FirstGoal {
                since: self.console.asides.len(),
                after: self.snap.talk.last(),
                globe: Some(show),
                held: (typed && self.motion).then(|| born + GATHER),
                pick: None,
                changing: false,
                shown: 0,
                g,
            });
            self.dirty();
            return;
        };
        if !f.holds() && f.held.take().is_some() {
            if let Some(show) = &mut f.globe {
                show.resize(0.0);
            }
            self.dirty();
        }
        let Some(f) = &mut self.first_goal else {
            return;
        };
        if f.g == g {
            return;
        }
        let (was, is) = (f.g.stage, g.stage);
        let answered = f.g.asking() != g.asking();
        if let Some(show) = &mut f.globe {
            if is == Stage::Agreed || is == Stage::Launched {
                if show.agreed.is_none() {
                    show.agreed = Some(now);
                    show.light(1.0);
                    show.resize(1.0);
                }
            } else if answered {
                show.light(brightness(&g));
                f.held = self.motion.then(|| now + STREAM);
            }
        }
        if is == Stage::Yielded || (is != Stage::Card && !self.motion && is != Stage::Asking) {
            f.globe = None;
        }
        // a card that changed is picked on afresh: Enter must not land on what was read before
        if was != is || answered || f.g.card != g.card {
            f.pick = None;
            f.changing = false;
        }
        f.g = g;
        if is == Stage::Yielded {
            self.hear(Ok(
                "You wrote your project's page yourself, so I follow that. What shall we work on?"
                    .into(),
            ));
        }
        self.dirty();
    }

    /// Tells again what was agreed on, above the work that came of it, when Theseus is opened
    /// again on the conversation that work was ordered in.
    fn recall_first_goal(&mut self, g: Genesis) {
        let at = self.snap.talk.lines.iter().find_map(|l| match &l.what {
            What::Ordered(o) if g.stage == Stage::Launched && g.task == Some(o.task.0) => {
                Some(l.id)
            }
            _ => None,
        });
        let Some(at) = at else { return };
        self.first_goal = Some(FirstGoal {
            g,
            since: 0,
            after: at - 1,
            globe: None,
            held: None,
            pick: None,
            changing: false,
            shown: 0,
        });
        self.dirty();
    }

    fn dirty(&mut self) {
        self.touch();
    }

    /// The question that waits for an answer, or the card for an agreement, is on screen.
    pub(crate) fn first_goal_open(&self) -> Option<&FirstGoal> {
        let f = self.first_goal.as_ref()?;
        (!f.g.is_over() && !f.holds()).then_some(f)
    }

    /// What can be picked now.
    pub(crate) fn goal_choices(&self) -> Vec<&'static str> {
        let Some(f) = self.first_goal_open() else {
            return Vec::new();
        };
        match (f.g.stage, f.g.asking()) {
            (Stage::Asking, Some(q)) => suggestions(q).iter().copied().chain([SKIP]).collect(),
            (Stage::Card, _) if f.changing => CARD.map(label).into_iter().chain([BACK]).collect(),
            (Stage::Card, _) => vec![AGREE, CHANGE],
            // agreed, and nobody is at it: what went wrong was said above
            (Stage::Agreed, _) if self.bridge.at_sea() == 0 => vec![AGAIN],
            _ => Vec::new(),
        }
    }

    pub(crate) fn first_goal_hint(&self) -> Option<&'static str> {
        let f = self.first_goal.as_ref()?;
        match f.g.stage {
            _ if f.g.is_over() => None,
            _ if f.holds() => Some("Type a message"),
            Stage::Asking => Some("↑ ↓ to choose, or type your own"),
            Stage::Card => Some("↑ ↓ to choose, or ask about it"),
            _ => None,
        }
    }

    /// A key the first goal takes while nothing is typed. `false`: it is the conversation's.
    pub(crate) fn first_goal_key(&mut self, k: KeyEvent) -> bool {
        let choices = self.goal_choices();
        let Some(f) = &mut self.first_goal else {
            return false;
        };
        if k.code == KeyCode::Enter && f.holds() {
            self.release();
            return true;
        }
        if choices.is_empty() {
            return false;
        }
        let last = choices.len() - 1;
        match k.code {
            KeyCode::Down => f.pick = Some(f.pick.map_or(0, |i| (i + 1).min(last))),
            KeyCode::Up => f.pick = Some(f.pick.map_or(last, |i| i.saturating_sub(1))),
            KeyCode::Esc => {
                f.pick = None;
                f.changing = false;
            }
            KeyCode::Enter => match f.pick {
                Some(i) => self.choose_goal(choices[i.min(last)]),
                None => self.notice = Some(("pick with ↑ ↓ first".into(), false)),
            },
            _ => return false,
        }
        true
    }

    /// The question comes at once.
    fn release(&mut self) {
        if let Some(f) = &mut self.first_goal {
            f.held = Some(Instant::now());
        }
        self.watch_first_goal();
    }

    fn choose_goal(&mut self, choice: &'static str) {
        let Some(f) = &mut self.first_goal else {
            return;
        };
        let event = match (choice, f.g.asking()) {
            (AGREE, _) => Event::Agreed { card: f.shown },
            (CHANGE, _) => {
                f.changing = true;
                f.pick = Some(0);
                return;
            }
            (BACK, _) => return self.card_changed(),
            (AGAIN, _) => {
                f.pick = None;
                let reply = self.bridge.submit("/genesis");
                return self.hear(reply);
            }
            (SKIP, Some(question)) => Event::Answered {
                question,
                text: None,
            },
            (text, Some(question)) => Event::Answered {
                question,
                text: Some(text.into()),
            },
            (text, None) => {
                if let Some(line) = CARD.into_iter().find(|l| label(*l) == text) {
                    self.ask(Prompt::Change(line), None);
                }
                return;
            }
        };
        self.tell(event);
    }

    fn tell(&mut self, event: Event) {
        let reply = self.bridge.first_goal(event);
        self.hear(reply);
        self.chat.top = None;
        self.refresh();
    }

    /// The card shows again what it offers.
    pub(crate) fn card_changed(&mut self) {
        if let Some(f) = &mut self.first_goal {
            f.changing = false;
            f.pick = None;
        }
    }

    /// A line typed while the first goal is open. An open question takes it as the answer, unless
    /// it asks something back. On the card it is talk, and decides nothing. `false`: the first
    /// goal is not open.
    pub(crate) fn first_goal_said(&mut self, text: &str) -> bool {
        let Some(f) = self.first_goal.as_ref().filter(|f| !f.g.is_over()) else {
            return false;
        };
        if f.holds() {
            // what is typed stays in the box, ready for the question
            self.release();
            return true;
        }
        let asks = text.ends_with(['?', '？']);
        let reply = match (f.g.stage, f.g.asking()) {
            (Stage::Asking, Some(question)) if !asks => {
                self.clear_box();
                self.tell(Event::Answered {
                    question,
                    text: Some(text.into()),
                });
                return true;
            }
            (Stage::Asking, Some(q)) => format!("{} You can also skip it.", reason(q)),
            (Stage::Card, _) if asks => format!(
                "These lines guide every choice I make. Nothing is saved until you pick \"{AGREE}\"."
            ),
            (Stage::Card, _) => format!(
                "Nothing is saved yet. Pick \"{AGREE}\" to agree, or \"{CHANGE}\" to change a line."
            ),
            _ => "I am writing down what we agreed on. Tell me again in a moment.".into(),
        };
        self.clear_box();
        self.aside(Speaker::You, text.into());
        self.hear(Ok(reply));
        self.chat.top = None;
        true
    }

    pub(crate) fn clear_box(&mut self) {
        self.console.line = Typed::default();
        self.command = 0;
    }
}

/// How bright the land is: a step for each question settled, all of it only once agreed.
fn brightness(g: &Genesis) -> f64 {
    let settled = Line::QUESTIONS
        .iter()
        .filter(|q| *g.answer(**q) != theseus_genesis::Answer::None)
        .count();
    0.7 * settled as f64 / Line::QUESTIONS.len() as f64
}
