//! The first goal in the conversation (`spec/Genesis.tla`): what is open, what a key or a line
//! typed does about it, and the globe that shows the World coming to be. The words `Genesis` and
//! `World` never reach the screen: the owner states a goal, answers, and agrees to a card.

use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use theseus_genesis::{Event, Genesis, Line, STARTER, Ship, Stage, place, planks};

use crate::app::{CAST_OFF, Prompt, Speaker, Tui};
use crate::connect::Typed;
use crate::opener::Opener;
use crate::questions::agrees;
pub(crate) use crate::questions::plain;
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
/// How long a stream of dots is on its way, with the frame after it that clears the last one.
const FLIGHT: Duration = Duration::from_millis(2600);

const AGREE: &str = "Looks right, start";
const SKIP: &str = "Skip";
const AGAIN: &str = "Try again";
const OVER: &str = "Start over";
pub(crate) const CONNECT: &str = "Connect a model";
/// The agreement while no model could take the work: it waits for one, and then goes on by itself.
const CONNECT_FIRST: &str = "Looks right, connect a model and start";
const TALK: &str = "None, just talking";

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
    /// The last frame had room for it.
    pub seen: bool,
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
            seen: true,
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
        let streams = self
            .streams
            .iter()
            .map(|at| eased(*at, FLIGHT))
            .sum::<f64>();
        5.6 - whirl - 0.8 * streams - last
    }

    /// Something of it is on its way. Once all has settled it stands still.
    fn moves(&self) -> bool {
        self.agreed.is_some()
            || Instant::now() < self.born + GATHER
            || self.streams.last().is_some_and(|at| at.elapsed() < FLIGHT)
            || self.size.2.elapsed() < TURN * 2
            || self.lit.2.elapsed() < TURN * 3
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
    /// The version of the card the last frame drew: the only one that can be agreed to.
    pub shown: u32,
    /// Words typed on the card, which may be the new wording of one of its lines.
    pub reworded: Option<String>,
    /// The version of the card that is agreed to as soon as a model is connected.
    pub(crate) agreeing: Option<u32>,
    /// What an agreement writes and commits, for the card.
    pub writes: String,
}

impl FirstGoal {
    fn new(g: Genesis, since: usize, after: i64) -> FirstGoal {
        FirstGoal {
            g,
            since,
            after,
            globe: None,
            held: None,
            pick: None,
            shown: 0,
            reworded: None,
            agreeing: None,
            writes: String::new(),
        }
    }

    /// The line of the card under the cursor, with the words that would stand there.
    pub fn preview(&self) -> Option<(Line, &str)> {
        let words = self.reworded.as_deref()?;
        Some((*CARD.get(self.pick?)?, words))
    }

    pub fn holds(&self) -> bool {
        self.held.is_some_and(|until| Instant::now() < until)
    }

    pub fn moves(&self) -> bool {
        self.holds() || self.globe.as_ref().is_some_and(Show::moves)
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

    /// What an agreement to `g` writes into the project, and where it is kept.
    fn writes(&self, g: &Genesis) -> String {
        let world = self.world_root.display().to_string();
        let kept = match Ship::in_git(&self.world_root) {
            true => "commit them on the branch you are on",
            false => "commit them to a git repository of their own there",
        };
        let [first, second] = place::WORLDS;
        let beside = self.world_root.with_file_name(first);
        let why = (self.world_root.ends_with(second))
            .then(|| place::room(&beside).err())
            .flatten();
        let why = why.map_or_else(String::new, |why| format!(" ({first}/ {why})"));
        format!(
            "Once you agree, I write this as {} short pages in {}/{why} and {kept}. Then the work starts.",
            planks(g).count(),
            world.trim_end_matches('/'),
        )
    }

    /// Takes in where the first goal stands now.
    pub(crate) fn watch_first_goal(&mut self) {
        self.follow_first_goal();
        let laid = |f: &&FirstGoal| f.g.stage == Stage::Card && f.writes.is_empty();
        if let Some(g) = self.first_goal.as_ref().filter(laid).map(|f| f.g.clone()) {
            let writes = self.writes(&g);
            if let Some(f) = &mut self.first_goal {
                f.writes = writes;
            }
        }
    }

    fn follow_first_goal(&mut self) {
        if let Some(f) = &mut self.first_goal
            && f.globe.as_ref().is_some_and(|s| s.gone() >= 1.0)
        {
            f.globe = None;
        }
        let Some(g) = self.bridge.genesis() else {
            if self.first_goal.as_ref().is_some_and(|f| f.g.is_open()) {
                self.dropped();
            }
            return;
        };
        self.opener = None;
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
                globe: Some(show),
                held: (typed && self.motion).then(|| born + GATHER),
                ..FirstGoal::new(g, self.console.asides.len(), self.snap.talk.last())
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
        let last = (self.ordered(&g)).map_or(self.snap.talk.last(), |at| at - 1);
        let asides = self.console.asides.len();
        let Some(f) = &mut self.first_goal else {
            return;
        };
        if f.g == g {
            return;
        }
        // what was asked on the way to the agreement was said before it
        if f.g.is_open() && !g.is_open() && f.after < last {
            (f.since, f.after) = (asides, last);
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
            } else if answered && brightness(&g) > brightness(&f.g) {
                show.light(brightness(&g));
                // a stream nobody sees is not waited for
                f.held = (self.motion && show.seen).then(|| now + STREAM);
            } else if answered {
                show.lit = (show.lit(), brightness(&g), now);
            }
        }
        // it had no room beside the talk, and does not come back over what is said now
        let agreed = matches!(is, Stage::Agreed | Stage::Launched);
        let hidden = f.globe.as_ref().is_some_and(|show| !show.seen);
        if is == Stage::Yielded || (agreed && (hidden || !self.motion)) {
            f.globe = None;
        }
        // a card that changed is picked on afresh: Enter must not land on what was read before
        if was != is || answered || f.g.card != g.card {
            f.pick = None;
            f.reworded = None;
            f.writes.clear();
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
        let Some(at) = self.ordered(&g) else { return };
        self.first_goal = Some(FirstGoal::new(g, 0, at - 1));
        self.dirty();
    }

    /// The line of the talk that ordered the work on `g`.
    fn ordered(&self, g: &Genesis) -> Option<i64> {
        let of_it = |o: &crate::talk::Offer| g.stage == Stage::Launched && g.task == Some(o.task.0);
        let mut lines = self.snap.talk.lines.iter();
        lines.find_map(|l| match &l.what {
            What::Ordered(o) if of_it(o) => Some(l.id),
            _ => None,
        })
    }

    fn dirty(&mut self) {
        self.touch();
    }

    /// The goal was dropped, here or on another screen: nothing is left of it.
    fn dropped(&mut self) {
        self.first_goal = None;
        self.console.asides.clear();
        for line in CARD {
            self.drafts.remove(&Prompt::Change(line));
        }
        if matches!(self.console.prompt, Prompt::Change(_)) {
            self.talk_again();
        }
        self.chat.top = None;
        // after a step back from the first question it waits to be confirmed again
        if self.opener.is_none() {
            let text =
                "I dropped it, and nothing is saved in your project. Tell me your first goal.";
            self.hear(Ok(text.into()));
        }
        self.dirty();
    }

    /// The question that waits for an answer, or the card for an agreement, is on screen.
    pub(crate) fn first_goal_open(&self) -> Option<&FirstGoal> {
        let f = self.first_goal.as_ref()?;
        (!f.g.is_over() && !f.holds()).then_some(f)
    }

    /// What can be picked now.
    pub(crate) fn goal_choices(&self) -> Vec<&'static str> {
        if self.opener.is_some() {
            return self.opener_choices();
        }
        let Some(f) = self.first_goal_open() else {
            return Vec::new();
        };
        match (f.g.stage, f.g.asking()) {
            (Stage::Asking, Some(q)) => {
                let own = suggestions(q).iter().copied();
                own.chain([SKIP, OVER]).collect()
            }
            (Stage::Card, _) if f.reworded.is_some() => {
                CARD.map(label).into_iter().chain([TALK]).collect()
            }
            // each line is a choice where it stands: picking it changes it
            (Stage::Card, _) => {
                let agree = match self.blocked() {
                    Some(_) => CONNECT_FIRST,
                    None => AGREE,
                };
                CARD.map(label).into_iter().chain([agree, OVER]).collect()
            }
            // agreed, and nobody is at it: what went wrong was said above
            (Stage::Agreed, _) if self.bridge.at_sea() == 0 => vec![AGAIN],
            _ => Vec::new(),
        }
    }

    pub(crate) fn first_goal_hint(&self) -> Option<&'static str> {
        if self.opener.is_some() {
            return Some("↑ ↓ to choose, or say it another way");
        }
        let f = self.first_goal.as_ref()?;
        match f.g.stage {
            _ if f.g.is_over() => None,
            _ if f.holds() => Some("Type a message"),
            Stage::Asking => Some("↑ ↓ to choose, or type your own"),
            Stage::Card => Some("↑ a line to change it · ↓ to agree"),
            _ => None,
        }
    }

    /// A key the first goal takes while nothing is typed. `false`: it is the conversation's.
    pub(crate) fn first_goal_key(&mut self, k: KeyEvent) -> bool {
        use KeyCode::{Down, Enter, Esc, Left, Right, Up};
        if !matches!(k.code, Down | Enter | Esc | Left | Right | Up) {
            return false;
        }
        // a key pressed before the question came brings it, and an arrow is its first one
        if self.first_goal.as_ref().is_some_and(FirstGoal::holds) {
            self.release();
            if matches!(k.code, Enter | Esc) {
                return true;
            }
        }
        let choices = self.goal_choices();
        if choices.is_empty() {
            return false;
        }
        // an answer that is being given is what Esc stops first
        if k.code == Esc && self.speaking.is_some() {
            self.hush();
            return true;
        }
        let pick = match (&mut self.opener, &mut self.first_goal) {
            (Some(o), _) => &mut o.pick,
            (None, Some(f)) => &mut f.pick,
            (None, None) => return false,
        };
        let last = choices.len() - 1;
        // on the card the arrows begin between its lines and the agreement
        let agree = choices
            .iter()
            .position(|c| [AGREE, CONNECT_FIRST].contains(c));
        let (down, up) = agree.map_or((0, last), |i| (i, i - 1));
        self.chat.reveal = true;
        match (k.code, *pick) {
            (Down | Right, at) => *pick = Some(at.map_or(down, |i| (i + 1).min(last))),
            (Up | Left, at) => *pick = Some(at.map_or(up, |i| i.saturating_sub(1))),
            (Enter, None) => self.notice = Some(("pick with ← → first".into(), false)),
            (Enter, Some(i)) if self.opener.is_some() => self.choose_opener(choices[i.min(last)]),
            (Enter, Some(i)) => self.choose_goal(choices[i.min(last)]),
            _ => self.step_back(),
        }
        true
    }

    /// Esc: back to what was on screen before this one.
    fn step_back(&mut self) {
        if self.opener.is_some() {
            return self.unsay();
        }
        let Some(f) = &mut self.first_goal else {
            return;
        };
        if let Some(words) = f.reworded.take() {
            f.pick = None;
            self.console.line = Typed::new(words);
            return;
        }
        if !f.g.is_open() {
            return self.card_changed();
        }
        let Some(last) = f.g.last_answered() else {
            self.opener = Some(Opener::new(f.g.goal.clone()));
            return self.tell(Event::StartedOver);
        };
        let answer = f.g.answer(last).clone();
        self.tell(Event::SteppedBack);
        // the answer taken back is under the cursor, or in the box
        let choices = self.goal_choices();
        let Some(f) = self
            .first_goal
            .as_mut()
            .filter(|f| f.g.asking() == Some(last))
        else {
            return;
        };
        let was = answer.text().unwrap_or(SKIP);
        f.pick = choices.iter().position(|c| *c == was);
        if f.pick.is_none() {
            self.console.line = Typed::new(was.to_owned());
        }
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
            (CONNECT_FIRST, _) => {
                let card = f.shown;
                self.connect_one();
                if let Some(f) = &mut self.first_goal {
                    f.agreeing = Some(card);
                }
                return;
            }
            (OVER, _) => Event::StartedOver,
            (TALK, _) => {
                let words = f.reworded.take().unwrap_or_default();
                f.pick = None;
                self.aside(Speaker::You, words);
                return self.hear(Ok(self.how_to_agree()));
            }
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
                let Some(line) = CARD.into_iter().find(|l| label(*l) == text) else {
                    return;
                };
                let Some(words) = f.reworded.clone() else {
                    return self.ask(Prompt::Change(line), None);
                };
                Event::Edited { line, text: words }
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

    fn how_to_agree(&self) -> String {
        let agree = match self.blocked() {
            Some(_) => CONNECT_FIRST,
            None => AGREE,
        };
        format!(
            "Nothing is saved yet. Pick “{agree}” to agree, a line to change it, or “{OVER}” to \
             drop it."
        )
    }

    /// `/models` closed. The agreement that waited for a model goes on, if there is one now.
    pub(crate) fn connected(&mut self, chosen: bool) {
        let agreeing = self.first_goal.as_mut().and_then(|f| f.agreeing.take());
        if let Some(card) = agreeing
            && chosen
            && self.blocked().is_none()
        {
            self.tell(Event::Agreed { card });
        }
    }

    /// Typed words that name a choice which decides nothing for good do what it does. An
    /// agreement is never typed.
    pub(crate) fn names_a_choice(&mut self, text: &str) -> bool {
        let says = |choice: &str| plain(text) == plain(choice);
        let choices = self.goal_choices();
        if self.blocked().is_some() && says(CONNECT) {
            self.clear_box();
            self.connect_one();
        } else if let Some(choice) = [SKIP, OVER]
            .into_iter()
            .find(|c| says(c) && choices.contains(c))
        {
            self.clear_box();
            self.choose_goal(choice);
        } else if agrees(text) && !choices.is_empty() && !self.asks_first_goal() {
            self.clear_box();
            let agree = |c: &&&str| [AGREE, CONNECT_FIRST].contains(*c);
            let how = match choices.iter().find(agree) {
                Some(choice) => format!("Pick “{choice}”: words alone decide nothing"),
                None if self.opener.is_none() => "Pick the line it is for with ↑ ↓".into(),
                None => format!("Pick “{}”: words alone decide nothing", choices[0]),
            };
            self.notice = Some((how, false));
        } else {
            return false;
        }
        true
    }

    /// A question is open, which takes what is typed as its answer.
    fn asks_first_goal(&self) -> bool {
        self.opener.is_none()
            && self
                .first_goal_open()
                .is_some_and(|f| f.g.stage == Stage::Asking)
    }

    /// The card shows again what it offers.
    pub(crate) fn card_changed(&mut self) {
        if let Some(f) = &mut self.first_goal {
            f.reworded = None;
            f.pick = None;
        }
    }

    /// A line typed while the first goal is open. An open question takes it as the answer, unless
    /// it asks something back. On the card it comes back as a line that may change, and decides
    /// nothing. `false`: the first goal is not open.
    pub(crate) fn first_goal_said(&mut self, text: &str) -> bool {
        let Some(f) = self.first_goal.as_ref().filter(|f| !f.g.is_over()) else {
            return false;
        };
        if f.holds() {
            // what is typed stays in the box, ready for the question
            self.release();
            return true;
        }
        if self.names_a_choice(text) {
            return true;
        }
        let Some(f) = &mut self.first_goal else {
            return true;
        };
        let asks = text.ends_with(['?', '？']);
        if asks && f.g.is_open() && self.blocked().is_none() {
            // Theseus answers it, and the question or the card stays open below
            if self.talk_of(text) {
                self.clear_box();
            }
            return true;
        }
        let Some(f) = &mut self.first_goal else {
            return true;
        };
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
            (Stage::Card, _) if asks => {
                format!(
                    "These lines guide every choice I make. {}",
                    self.how_to_agree()
                )
            }
            (Stage::Card, _) => {
                // the sovereign typed on: what came back before was talk
                let earlier = f.reworded.replace(text.to_owned());
                f.pick = None;
                self.clear_box();
                if let Some(earlier) = earlier {
                    self.aside(Speaker::You, earlier);
                }
                self.chat.top = None;
                return true;
            }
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
