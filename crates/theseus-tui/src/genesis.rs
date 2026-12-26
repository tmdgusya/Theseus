//! The first goal in the conversation (`spec/Genesis.tla`): what is open, what a key or a line
//! typed does about it, and the globe that shows the World coming to be. The words `Genesis` and
//! `World` never reach the screen: the owner states a goal, answers, and agrees to a card.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use theseus_genesis::{
    Answer, Asks, Event, Genesis, Line, STARTER, Ship, Stage, asks, place, planks,
};
use theseus_lang::{Lang, Phrase};

use crate::app::{CAST_OFF, Choice, Prompt, Speaker, Tui, View};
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

/// What can be picked about the first goal, or about the words that may be one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GoalPick {
    /// The words that were typed are the goal.
    Yes,
    /// It is what was typed before them.
    Earlier,
    /// They were talk.
    JustTalk,
    Connect,
    /// Words that may answer the question that is open are its answer.
    Meant,
    /// They ask something.
    Asked,
    /// One of the answers that stand under a question.
    Suggested(Line, usize),
    Skip,
    Over,
    /// A line of the card, to be told something.
    Line(Line),
    Agree,
    /// The agreement while no model could take the work: it waits for one, and then goes on by
    /// itself.
    ConnectFirst,
    /// The card, while what was said since has its place.
    Show,
    Reword,
    Widen,
    Narrow,
    Keep,
    /// Words typed on the card are for none of its lines.
    NoLine,
    Again,
}

impl GoalPick {
    /// It takes the words above it, so that they must have been on the screen.
    fn takes_words(self) -> bool {
        use GoalPick::{Agree, ConnectFirst, Earlier, Meant, Yes};
        matches!(self, Yes | Earlier | Agree | ConnectFirst | Meant)
    }

    fn agrees(self) -> bool {
        matches!(self, GoalPick::Agree | GoalPick::ConnectFirst)
    }

    /// The words on its button.
    fn word(self, g: Option<&Genesis>, lang: Lang) -> &'static str {
        let t = &lang.first;
        match self {
            GoalPick::Yes => t.yes,
            GoalPick::Earlier => t.earlier,
            GoalPick::JustTalk => t.just_talk,
            GoalPick::Connect => t.connect,
            GoalPick::Meant => t.meant,
            GoalPick::Asked => t.asked,
            GoalPick::Suggested(q, i) => {
                let own = g.map_or(&[][..], |g| suggestions(g, q));
                own.get(i).map_or("", |say| say(lang))
            }
            GoalPick::Skip => t.skip,
            GoalPick::Over => t.over,
            GoalPick::Line(line) => g.map_or("", |g| g.question(line, lang)),
            GoalPick::Agree => t.agree,
            GoalPick::ConnectFirst => t.connect_first,
            GoalPick::Show => t.show,
            GoalPick::Reword => t.reword,
            GoalPick::Widen => t.widen,
            GoalPick::Narrow => t.narrow,
            GoalPick::Keep => t.keep,
            GoalPick::NoLine => t.no_line,
            GoalPick::Again => t.again,
        }
    }

    /// Somebody typed the words on its button, in whichever language.
    fn is_named(self, g: Option<&Genesis>, text: &str) -> bool {
        let text = plain(text);
        let named = |lang: &Lang| plain(self.word(g, *lang)) == text;
        Lang::ALL.iter().any(named)
    }
}

/// Why a question is asked, for whoever asks back.
fn reason(q: Line, lang: Lang) -> &'static str {
    match q {
        Line::Who => lang.first.why_who,
        Line::Why => lang.first.why_why,
        Line::Rule => lang.first.why_rule,
        Line::Goal => "",
    }
}

/// The answers under a question.
fn suggestions(g: &Genesis, q: Line) -> &'static [fn(Lang) -> &'static str] {
    match q {
        Line::Who => &[|l| l.first.just_me, |l| l.first.my_team, |l| l.first.others],
        Line::Why => &[|l| l.first.saves_time, |l| l.first.earns, |l| l.first.happy],
        // a goal from before was asked what wins
        Line::Rule if g.project.is_none() => &[|l| l.first.easy_wins, |l| l.first.more_wins],
        Line::Rule => &[|l| l.first.simple, |l| l.first.as_is],
        Line::Goal => &[],
    }
}

/// The lines of the card, in its order.
pub(crate) const CARD: [Line; 4] = [Line::Why, Line::Rule, Line::Who, Line::Goal];

/// What a line is called on the card that was agreed to, where there is no room for the question.
pub(crate) fn label(g: &Genesis, line: Line, lang: Lang) -> &'static str {
    match line {
        Line::Why => lang.first.label_why,
        Line::Rule if g.project.is_none() => lang.first.label_wins,
        Line::Rule => lang.first.label_rule,
        Line::Who => lang.first.label_who,
        Line::Goal => lang.first.label_goal,
    }
}

pub(crate) fn line(g: &Genesis, l: Line) -> Option<&str> {
    match l {
        Line::Goal => Some(&g.goal),
        q => g.answer(q).text(),
    }
}

/// What an answer on the card holds for; nothing for the goal itself or an open question.
pub(crate) fn scope(g: &Genesis, l: Line, lang: Lang) -> Option<&'static str> {
    g.answer_of(l)?;
    Some(match g.is_wide(l) {
        true => lang.first.wide,
        false => lang.first.narrow_only,
    })
}

/// What the first goal leaves in the conversation, each where it happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Piece {
    Goal,
    Answer(Line),
    Agreed,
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
    /// What it left in the conversation, in order. With each, how much was said beside the
    /// conversation before it, and the conversation's last line then.
    pub told: Vec<(Piece, usize, i64)>,
    /// The same of the last time that the card was read or touched.
    read: (usize, i64),
    /// The card gave its place to what was said since.
    pub folded: bool,
    /// The line of the card that was picked, to be told something.
    pub on: Option<Line>,
    /// Words that may be an answer or a question of the sovereign's own.
    pub doubt: Option<String>,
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
        let mut f = FirstGoal {
            g,
            told: vec![(Piece::Goal, since, after)],
            read: (since, after),
            folded: false,
            on: None,
            doubt: None,
            globe: None,
            held: None,
            pick: None,
            shown: 0,
            reworded: None,
            agreeing: None,
            writes: String::new(),
        };
        f.tell(since, after);
        f
    }

    /// Notes where in the conversation the answers and the agreement came.
    fn tell(&mut self, since: usize, after: i64) {
        for q in Line::QUESTIONS {
            let is = |t: &(Piece, usize, i64)| t.0 == Piece::Answer(q);
            if *self.g.answer(q) == Answer::None {
                self.told.retain(|t| !is(t));
            } else if !self.told.iter().any(is) {
                self.told.push((Piece::Answer(q), since, after));
            }
        }
        let agreed = self.told.iter().any(|t| t.0 == Piece::Agreed);
        if self.g.agreed.is_some() && !agreed {
            self.told.push((Piece::Agreed, since, after));
        }
    }

    /// What was said beside the conversation is gone, as with `/new`.
    pub fn afresh(&mut self) {
        self.read.0 = 0;
        self.told.iter_mut().for_each(|t| t.1 = 0);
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
        let adrift = self.git.kept() && self.git.branch().is_none();
        let kept = match Ship::in_git(&self.world_root) {
            true if adrift => self.lang.first.kept_adrift,
            true => self.lang.first.kept_branch,
            false => self.lang.first.kept_alone,
        };
        let [first, second] = place::WORLDS;
        let beside = self.world_root.with_file_name(first);
        let why = (self.world_root.ends_with(second))
            .then(|| place::room(&beside).err())
            .flatten();
        let why = why.map_or_else(String::new, |why| {
            format!(" ({})", why.of(first, self.lang))
        });
        let (pages, world) = (planks(g).count(), world.trim_end_matches('/'));
        self.lang.first.writes(pages, &world, &why, &kept)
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
            // its sky is free for what is told beside the talk
            self.dirty = true;
        }
        let Some(g) = self.bridge.genesis() else {
            if self.first_goal.as_ref().is_some_and(|f| f.g.is_open()) {
                self.dropped();
            }
            return;
        };
        self.leave_opener(&g.stated);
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
            (f.on, f.doubt) = (None, None);
            f.read = (asides, last);
            f.writes.clear();
        }
        f.g = g;
        f.tell(asides, last);
        if is == Stage::Yielded {
            self.hear(Ok(self.lang.first.yielded.into()));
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

    /// Something of the first goal changed in the conversation, whose tab says so from elsewhere.
    fn dirty(&mut self) {
        self.unread |= self.view != View::Chat;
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
            let text = self.lang.first.dropped;
            self.hear(Ok(text.into()));
        }
        self.dirty();
    }

    /// Esc leads back to what was on screen before.
    pub(crate) fn can_step_back(&self) -> bool {
        self.goal_choices() != [GoalPick::Again]
    }

    /// The question that waits for an answer, or the card for an agreement, is on screen.
    pub(crate) fn first_goal_open(&self) -> Option<&FirstGoal> {
        let f = self.first_goal.as_ref()?;
        (!f.g.is_over() && !f.holds()).then_some(f)
    }

    /// What can be picked now.
    pub(crate) fn goal_choices(&self) -> Vec<GoalPick> {
        if self.opener.is_some() {
            return self.opener_choices();
        }
        let Some(f) = self.first_goal_open() else {
            return Vec::new();
        };
        let lines = CARD.map(GoalPick::Line).into_iter();
        match (f.g.stage, f.g.asking()) {
            (Stage::Asking, Some(_)) if f.doubt.is_some() => vec![GoalPick::Meant, GoalPick::Asked],
            (Stage::Asking, Some(q)) => {
                let own = (0..suggestions(&f.g, q).len()).map(|i| GoalPick::Suggested(q, i));
                own.chain([GoalPick::Skip, GoalPick::Over]).collect()
            }
            (Stage::Card, _) if f.reworded.is_some() => lines.chain([GoalPick::NoLine]).collect(),
            (Stage::Card, _) if f.folded => vec![GoalPick::Show],
            (Stage::Card, _) if let Some(l) = f.on => {
                let other = match f.g.is_wide(l) {
                    true => GoalPick::Narrow,
                    false => GoalPick::Widen,
                };
                vec![GoalPick::Reword, other, GoalPick::Keep]
            }
            // each line is a choice where it stands: picking it changes it
            (Stage::Card, _) => lines.chain([self.agreement(), GoalPick::Over]).collect(),
            // agreed, and nobody is at it: what went wrong was said above
            (Stage::Agreed, _) if self.bridge.at_sea() == 0 => vec![GoalPick::Again],
            _ => Vec::new(),
        }
    }

    /// The pick that agrees to the card.
    fn agreement(&self) -> GoalPick {
        match self.blocked() {
            Some(_) => GoalPick::ConnectFirst,
            None => GoalPick::Agree,
        }
    }

    /// The words on the button of `pick`.
    pub(crate) fn goal_word(&self, pick: GoalPick) -> &'static str {
        pick.word(self.first_goal.as_ref().map(|f| &f.g), self.lang)
    }

    /// What is asked about the first goal now, among the cards of the talk: another once anything
    /// that was said for it is.
    pub(crate) fn goal_card(&self) -> (u8, i64) {
        let opener = self
            .opener
            .as_ref()
            .map(|o| (&o.before, &o.words, o.offered));
        let goal = self.first_goal.as_ref().map(|f| (&f.g, &f.doubt));
        let mut of = DefaultHasher::new();
        format!("{opener:?} {goal:?}").hash(&mut of);
        (10, of.finish().cast_signed())
    }

    /// Whether what is picked takes the words above it, so that they must have been on the screen.
    pub(crate) fn pick_takes_words(&self) -> bool {
        let choices = self.goal_choices();
        if choices.is_empty() {
            return self.chat.pick.is_some_and(Choice::takes_words);
        }
        let pick = match &self.opener {
            Some(o) => o.pick,
            None => self.first_goal.as_ref().and_then(|f| f.pick),
        };
        pick.is_some_and(|i| choices[i.min(choices.len() - 1)].takes_words())
    }

    pub(crate) fn first_goal_hint(&self) -> Option<&'static str> {
        if self.view != View::Chat {
            return self.first_goal_elsewhere();
        }
        if let Some(o) = &self.opener {
            return Some(match o.offered {
                true => self.lang.first.type_or_choose,
                false => self.lang.first.choose_or_reword,
            });
        }
        let f = self.first_goal.as_ref()?;
        match f.g.stage {
            _ if f.g.is_over() => None,
            _ if f.holds() => Some(self.lang.first.type_message),
            Stage::Asking if f.doubt.is_some() => Some(self.lang.first.choose_or_reword),
            Stage::Asking => Some(self.lang.first.choose_or_own),
            Stage::Card if f.folded => Some(self.lang.first.enter_shows),
            Stage::Card if f.on.is_some() || f.reworded.is_some() => {
                Some(self.lang.first.choose_or_type)
            }
            Stage::Card => Some(self.lang.first.change_or_agree),
            _ => None,
        }
    }

    /// What the box says on another view, where nothing of the first goal is there to choose.
    fn first_goal_elsewhere(&self) -> Option<&'static str> {
        if let Some(o) = &self.opener {
            return Some(match o.offered {
                true => self.lang.first.type_message,
                false => self.lang.first.question_in_chat,
            });
        }
        let f = self.first_goal.as_ref()?;
        match f.g.stage {
            _ if f.g.is_over() => None,
            _ if f.holds() => Some(self.lang.first.type_message),
            Stage::Asking => Some(self.lang.first.question_in_chat),
            Stage::Card => Some(self.lang.first.card_in_chat),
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
        let seen = self.seen_lit();
        if k.code != Enter {
            self.lit = None;
        }
        let now = self.so_far();
        let pick = match (&mut self.opener, &mut self.first_goal) {
            (Some(o), _) => &mut o.pick,
            (None, Some(f)) => {
                if !f.folded {
                    f.read = now;
                }
                &mut f.pick
            }
            (None, None) => return false,
        };
        let last = choices.len() - 1;
        // on the card the arrows begin between its lines and the agreement
        let agree = choices.iter().position(|c| c.agrees());
        let (down, up) = agree.map_or((0, last), |i| (i, i - 1));
        self.chat.reveal = true;
        match (k.code, *pick) {
            (Down | Right, at) => *pick = Some(at.map_or(down, |i| (i + 1).min(last))),
            (Up | Left, at) => *pick = Some(at.map_or(up, |i| i.saturating_sub(1))),
            (Enter, None) if choices == [GoalPick::Show] => self.choose_goal(GoalPick::Show),
            (Enter, None) => self.notice = Some((self.lang.first.pick_first.into(), false)),
            (Enter, Some(_)) if !seen => {}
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
        if let Some(words) = f.reworded.take().or_else(|| f.doubt.take()) {
            f.pick = None;
            self.console.line = Typed::new(words);
            return;
        }
        if let Some(line) = f.on.take() {
            f.pick = CARD.iter().position(|l| *l == line);
            return;
        }
        if f.folded {
            return self.choose_goal(GoalPick::Show);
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
        let was = |c: &GoalPick| match answer.text() {
            Some(text) => matches!(c, GoalPick::Suggested(..)) && c.is_named(Some(&f.g), text),
            None => *c == GoalPick::Skip,
        };
        f.pick = choices.iter().position(was);
        if f.pick.is_none() {
            self.console.line = Typed::new(answer.text().unwrap_or_default().to_owned());
        }
    }

    /// The question comes at once.
    fn release(&mut self) {
        if let Some(f) = &mut self.first_goal {
            f.held = Some(Instant::now());
        }
        self.watch_first_goal();
    }

    /// How much was said so far, beside the conversation and in it.
    fn so_far(&self) -> (usize, i64) {
        (self.console.asides.len(), self.snap.talk.last())
    }

    /// Opens the card again to see how much room it takes. Returns whether it was folded, for
    /// [`Tui::fold_card`].
    pub(crate) fn unfold_card(&mut self) -> bool {
        let f = self.first_goal.as_mut();
        f.is_some_and(|f| std::mem::take(&mut f.folded))
    }

    /// Folds the card when something was said since it was read and the two do not fit on the
    /// screen together, so that neither hides the other. `true`: it is folded now.
    pub(crate) fn fold_card(&mut self, was: bool, fits: bool) -> bool {
        let now = self.so_far();
        let Some(f) = self.first_goal.as_mut() else {
            return false;
        };
        let busy = f.on.is_some() || f.reworded.is_some();
        f.folded = f.g.stage == Stage::Card && !busy && !fits && now > f.read;
        if was != f.folded {
            f.pick = None;
        }
        f.folded
    }

    fn choose_goal(&mut self, choice: GoalPick) {
        let now = self.so_far();
        let Some(f) = &mut self.first_goal else {
            return;
        };
        let event = match (choice, f.g.asking()) {
            (GoalPick::Show, _) => {
                (f.read, f.folded, f.pick) = (now, false, None);
                self.chat.top = None;
                return;
            }
            (GoalPick::Asked, Some(q)) => {
                let words = f.doubt.take().unwrap_or_default();
                f.pick = None;
                return self.ask_back(&words, q);
            }
            (GoalPick::Meant, Some(question)) => Event::Answered {
                question,
                text: f.doubt.take(),
            },
            (GoalPick::Agree, _) => Event::Agreed { card: f.shown },
            (GoalPick::ConnectFirst, _) => {
                let card = f.shown;
                self.connect_one();
                if let Some(f) = &mut self.first_goal {
                    f.agreeing = Some(card);
                }
                return;
            }
            (GoalPick::Over, _) => Event::StartedOver,
            (GoalPick::NoLine, _) => {
                let words = f.reworded.take().unwrap_or_default();
                f.pick = None;
                if self.blocked().is_none() {
                    self.talk_of(&words);
                    return;
                }
                self.aside(Speaker::You, words.into());
                return self.hear(Ok(self.how_to_agree()));
            }
            (GoalPick::Again, _) => {
                f.pick = None;
                let reply = self.submits("/genesis");
                return self.hear(reply);
            }
            (GoalPick::Skip, Some(question)) => Event::Answered {
                question,
                text: None,
            },
            (GoalPick::Suggested(..), Some(question)) => {
                let text = choice.word(Some(&f.g), self.lang);
                Event::Answered {
                    question,
                    text: Some(text.into()),
                }
            }
            (GoalPick::Keep, None) => return self.step_back(),
            (GoalPick::Widen | GoalPick::Narrow, None) => {
                let Some(line) = f.on.take() else { return };
                let everywhere = choice == GoalPick::Widen;
                Event::Held { line, everywhere }
            }
            (GoalPick::Reword, None) => {
                let Some(line) = f.on.take() else { return };
                f.pick = None;
                return self.ask(Prompt::Change(line), None);
            }
            (GoalPick::Line(line), None) => {
                // what was typed goes into the box, to be trimmed to what the line shall say
                if let Some(words) = f.reworded.take() {
                    f.pick = None;
                    return self.ask(Prompt::Change(line), Some(&words));
                }
                if f.g.answer_of(line).is_none() {
                    return self.ask(Prompt::Change(line), None);
                }
                (f.on, f.pick) = (Some(line), Some(0));
                return;
            }
            _ => return,
        };
        self.tell(event);
    }

    fn tell(&mut self, event: Event) {
        let reply = self.has_engine(move |b| b.first_goal(event));
        self.hear(reply);
        self.chat.top = None;
        self.refresh();
    }

    /// A question of the sovereign's own while Theseus waits for an answer to `q`.
    fn ask_back(&mut self, words: &str, q: Line) {
        if self.blocked().is_none() {
            self.talk_of(words);
            return;
        }
        self.aside(Speaker::You, words.into());
        self.hear(Ok(Phrase::with(|l| l.first.can_skip(&reason(q, l)))));
        self.chat.top = None;
    }

    fn how_to_agree(&self) -> Phrase {
        let agree = self.agreement();
        let word = |pick: GoalPick, lang| pick.word(None, lang);
        Phrase::with(|l| {
            l.first
                .how_to_agree(&word(agree, l), &word(GoalPick::Over, l))
        })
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
        let g = self.first_goal.as_ref().map(|f| &f.g);
        let says = |choice: GoalPick| choice.is_named(g, text);
        let choices = self.goal_choices();
        // an agreement is no such choice, nor is an answer
        let simple = |c: &GoalPick| {
            use GoalPick::{Asked, Keep, Meant, Narrow, Over, Reword, Show, Skip, Widen};
            matches!(
                c,
                Skip | Over | Show | Widen | Narrow | Keep | Reword | Meant | Asked
            )
        };
        if self.blocked().is_some() && says(GoalPick::Connect) {
            self.clear_box();
            self.connect_one();
        } else if let Some(choice) = choices.iter().copied().find(|c| simple(c) && says(*c)) {
            self.clear_box();
            self.choose_goal(choice);
        } else if agrees(text) && !choices.is_empty() && !self.asks_first_goal() {
            self.clear_box();
            let how = match choices.iter().find(|c| c.agrees()) {
                Some(choice) => self.lang.first.pick_this(&self.goal_word(*choice)),
                None if choices == [GoalPick::Show] => {
                    self.choose_goal(GoalPick::Show);
                    return true;
                }
                None if self.opener.is_none() => self.lang.first.pick_one.into(),
                None => self.lang.first.pick_this(&self.goal_word(choices[0])),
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
                .is_some_and(|f| f.g.stage == Stage::Asking && f.doubt.is_none())
    }

    /// The card shows again what it offers.
    pub(crate) fn card_changed(&mut self) {
        if let Some(f) = &mut self.first_goal {
            f.reworded = None;
            f.on = None;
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
        let held = f.holds();
        // what it asks is in the conversation, and so is what comes of the line
        let elsewhere = self.view != View::Chat;
        self.go(View::Chat);
        if held {
            // sent before the question was on screen, which comes now
            self.release();
            if asks(text) != Asks::Yes && self.answers_unseen(text) {
                return true;
            }
        }
        if self.names_a_choice(text) {
            return true;
        }
        // the sovereign typed on: what was asked back about was neither
        let earlier = self.first_goal.as_mut().and_then(|f| f.doubt.take());
        if let Some(earlier) = earlier {
            self.aside(Speaker::You, earlier.into());
        }
        if elsewhere && asks(text) != Asks::Yes && self.answers_unseen(text) {
            return true;
        }
        let Some(f) = &mut self.first_goal else {
            return true;
        };
        let doubt = asks(text) == Asks::Maybe;
        let asks = asks(text) == Asks::Yes;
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
            // it may be either: only a pick tells
            (Stage::Asking, Some(_)) if doubt => {
                (f.doubt, f.pick) = (Some(text.to_owned()), None);
                self.clear_box();
                self.chat.top = None;
                return true;
            }
            (Stage::Asking, Some(question)) if !asks => {
                self.clear_box();
                self.tell(Event::Answered {
                    question,
                    text: Some(text.into()),
                });
                return true;
            }
            (Stage::Asking, Some(q)) => Phrase::with(|l| l.first.can_skip(&reason(q, l))),
            (Stage::Card, _) if asks => {
                let how = self.how_to_agree();
                Phrase::with(|l| l.first.guide(&how.is(l)))
            }
            (Stage::Card, _) => {
                // the sovereign typed on: what came back before was talk
                let earlier = f.reworded.replace(text.to_owned());
                (f.pick, f.on, f.folded) = (None, None, false);
                self.clear_box();
                if let Some(earlier) = earlier {
                    self.aside(Speaker::You, earlier.into());
                }
                self.chat.top = None;
                return true;
            }
            _ => Phrase::of(|l| l.first.writing),
        };
        self.clear_box();
        self.aside(Speaker::You, text.into());
        self.hear(Ok(reply));
        self.chat.top = None;
        true
    }

    /// `text` was sent while the question it may answer was not on screen: too early, or from
    /// another view. It waits under the question, lit, for one more Enter. `false`: no question
    /// is open.
    fn answers_unseen(&mut self, text: &str) -> bool {
        let Some(f) = &mut self.first_goal else {
            return false;
        };
        if f.g.stage != Stage::Asking {
            return false;
        }
        (f.doubt, f.pick) = (Some(text.to_owned()), Some(0));
        self.lit = Some(Instant::now());
        self.clear_box();
        self.chat.top = None;
        self.notice = Some((
            self.lang
                .first
                .under_question(&self.goal_word(GoalPick::Meant)),
            false,
        ));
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
        .filter(|q| *g.answer(**q) != Answer::None)
        .count();
    0.7 * settled as f64 / Line::QUESTIONS.len() as f64
}
