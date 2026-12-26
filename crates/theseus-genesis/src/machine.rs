//! The state machine of `spec/Genesis.tla`. Events carry the spec's action names in the past
//! tense; what the spec calls volatile (the screen, the pen) belongs to the caller.

use std::fmt;

use serde::{Deserialize, Serialize};
use theseus_lang::Lang;

use crate::Result;

/// A line of the card. All but the goal are asked, in the order of [`Line::QUESTIONS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    Goal,
    Who,
    Why,
    Rule,
}

impl Line {
    pub const QUESTIONS: [Line; 3] = [Line::Who, Line::Why, Line::Rule];

    /// What the sovereign is asked for this line. A letter has an answer to it as well as a program.
    pub fn question(self, lang: Lang) -> &'static str {
        match self {
            Line::Who => lang.first.q_who,
            Line::Why => lang.first.q_why,
            Line::Rule => lang.first.q_rule,
            Line::Goal => lang.first.q_goal,
        }
    }

    /// The same as it was asked when nothing said which project it was ([`Genesis::project`]).
    fn asked_before(self, lang: Lang) -> &'static str {
        match self {
            Line::Who => lang.first.q_who_before,
            Line::Why => lang.first.q_why_before,
            Line::Rule => lang.first.q_wins,
            Line::Goal => self.question(lang),
        }
    }

    /// Whether an answer to it holds for everything done in the project, until the sovereign says
    /// otherwise: why the work matters is what the project is for, the rest is about the one goal.
    fn is_wide(self) -> bool {
        self == Line::Why
    }
}

/// What became of a question.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum Answer {
    #[default]
    None,
    Given(String),
    Skipped,
}

impl Answer {
    pub fn text(&self) -> Option<&str> {
        match self {
            Answer::Given(t) => Some(t),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    /// A question is open.
    Asking,
    /// The card waits for the sovereign.
    Card,
    /// Agreed; the World is being written.
    Agreed,
    /// The World stands and the first Task exists.
    Launched,
    /// The sovereign wrote the World by hand, and theirs stands.
    Yielded,
    /// The sovereign started over: there is no goal, and another may be stated.
    Dropped,
}

/// What happened, as the store keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// `offer`: the card it was picked on, when Theseus put it in words (GenesisTalk.tla
    /// `BeginByPick`).
    Begun {
        goal: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offer: Option<i64>,
        /// What the project is called.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<String>,
    },
    /// `text`: `None` when the question was skipped.
    Answered {
        question: Line,
        text: Option<String>,
    },
    Edited {
        line: Line,
        text: String,
    },
    /// An answered line of the card holds for everything done in the project from then on, or for
    /// the first goal alone.
    Held {
        line: Line,
        everywhere: bool,
    },
    /// The answer given last was taken back: its question is open again.
    SteppedBack,
    /// That was not the goal: it is dropped, with all that was answered.
    StartedOver,
    /// `card`: the version that was on the sovereign's screen.
    Agreed {
        card: u32,
    },
    /// They were told that a commit hook changed these planks on their way into git: all of them
    /// there are now.
    Tidied {
        planks: Vec<Plank>,
    },
    Launched {
        task: i64,
    },
    Yielded,
}

/// Why an event does not fit the state it met. Nothing changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    AlreadyBegun,
    NotBegun,
    Empty,
    NothingBefore,
    NotAsked,
    NoCard,
    NothingToHold,
    StaleCard,
    OutOfPlace,
}

impl Refusal {
    pub fn said(self, lang: Lang) -> &'static str {
        match self {
            Refusal::AlreadyBegun => lang.first.e_already_begun,
            Refusal::NotBegun => lang.first.e_not_begun,
            Refusal::Empty => lang.first.e_empty,
            Refusal::NothingBefore => lang.first.e_nothing_before,
            Refusal::NotAsked => lang.first.e_not_asked,
            Refusal::NoCard => lang.first.e_no_card,
            Refusal::NothingToHold => lang.first.e_nothing_to_hold,
            Refusal::StaleCard => lang.first.e_stale_card,
            Refusal::OutOfPlace => lang.first.e_out_of_place,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.said(Lang::En))
    }
}

impl std::error::Error for Refusal {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Genesis {
    pub stage: Stage,
    pub goal: String,
    /// The goal as it was stated, before its line of the card was changed.
    pub stated: String,
    /// What the project is called, which its World is titled with. `None`: the goal was stated
    /// when nobody kept this. Its World is titled with the goal, and every answer holds for all of
    /// the project.
    pub project: Option<String>,
    /// The card the goal was picked on; `None`: the sovereign typed it.
    pub offer: Option<i64>,
    pub who: Answer,
    pub why: Answer,
    pub rule: Answer,
    /// Whether each answer holds for all of the project, in the order of [`Line::QUESTIONS`].
    wide: [bool; 3],
    /// The version of the card laid last; 0 before there was one. None is used twice, so a screen
    /// that shows an earlier card cannot agree to this one.
    pub card: u32,
    /// The version agreed to and when.
    pub agreed: Option<(u32, String)>,
    /// The planks that a commit hook changed on their way into git, as the sovereign was told
    /// (Genesis.tla `told`). Nobody signed what it made of them.
    pub tidied: Vec<Plank>,
    pub task: Option<i64>,
}

/// One line of plain words: no line breaks, no spaces around it.
fn words(text: &str) -> std::result::Result<String, Refusal> {
    let line = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if line.is_empty() {
        Err(Refusal::Empty)
    } else {
        Ok(line)
    }
}

impl Genesis {
    pub fn answer(&self, q: Line) -> &Answer {
        match q {
            Line::Who => &self.who,
            Line::Why => &self.why,
            Line::Rule => &self.rule,
            Line::Goal => &Answer::None,
        }
    }

    /// What the sovereign was asked for `line`.
    pub fn question(&self, line: Line, lang: Lang) -> &'static str {
        match self.project {
            Some(_) => line.question(lang),
            None => line.asked_before(lang),
        }
    }

    /// What was answered on `line` of the card; nothing for the goal itself.
    pub fn answer_of(&self, line: Line) -> Option<&str> {
        Line::QUESTIONS
            .contains(&line)
            .then(|| self.answer(line))?
            .text()
    }

    /// What was answered to `q`, if it holds for everything done in the project (`true`) or for
    /// the first goal alone (`false`).
    pub fn holds(&self, q: Line, everywhere: bool) -> Option<&str> {
        let here = self.is_wide(q) == everywhere;
        self.answer(q).text().filter(|_| here)
    }

    /// An answer to `q` holds for everything done in the project.
    pub fn is_wide(&self, q: Line) -> bool {
        let at = Line::QUESTIONS.iter().position(|l| *l == q);
        at.is_some_and(|i| self.wide[i])
    }

    fn widen(&mut self, q: Line, wide: bool) {
        if let Some(i) = Line::QUESTIONS.iter().position(|l| *l == q) {
            self.wide[i] = wide;
        }
    }

    fn set(&mut self, q: Line, a: Answer) {
        match q {
            Line::Who => self.who = a,
            Line::Why => self.why = a,
            Line::Rule => self.rule = a,
            Line::Goal => {}
        }
    }

    /// The question that is open.
    pub fn asking(&self) -> Option<Line> {
        (self.stage == Stage::Asking)
            .then(|| {
                Line::QUESTIONS
                    .into_iter()
                    .find(|q| *self.answer(*q) == Answer::None)
            })
            .flatten()
    }

    /// The question whose answer can be taken back.
    pub fn last_answered(&self) -> Option<Line> {
        self.is_open()
            .then(|| {
                let mut asked = Line::QUESTIONS.into_iter().rev();
                asked.find(|q| *self.answer(*q) != Answer::None)
            })
            .flatten()
    }

    /// Nothing is agreed on yet: a question or the card waits for the sovereign.
    pub fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Asking | Stage::Card)
    }

    pub fn is_over(&self) -> bool {
        matches!(self.stage, Stage::Launched | Stage::Yielded)
    }

    /// Takes one event that happened at `at`, or refuses it and stays as it was. `None` is the
    /// state before anything was said.
    pub fn apply(
        before: Option<&Genesis>,
        event: &Event,
        at: &str,
    ) -> std::result::Result<Genesis, Refusal> {
        // a dropped goal leaves only the number its card had
        let last = before.map_or(0, |g| g.card);
        let Some(g) = before.filter(|g| g.stage != Stage::Dropped) else {
            let Event::Begun {
                goal,
                offer,
                project,
            } = event
            else {
                return Err(Refusal::NotBegun);
            };
            let goal = words(goal)?;
            let project = project.as_deref().and_then(|p| words(p).ok());
            return Ok(Genesis {
                stage: Stage::Asking,
                stated: goal.clone(),
                goal,
                offer: *offer,
                wide: Line::QUESTIONS.map(|q| project.is_none() || q.is_wide()),
                project,
                who: Answer::None,
                why: Answer::None,
                rule: Answer::None,
                card: last,
                agreed: None,
                tidied: Vec::new(),
                task: None,
            });
        };
        let mut g = g.clone();
        match event {
            Event::Begun { .. } => return Err(Refusal::AlreadyBegun),
            Event::Answered { question, text } => {
                if g.asking() != Some(*question) {
                    return Err(Refusal::NotAsked);
                }
                let answer = match text {
                    Some(t) => Answer::Given(words(t)?),
                    None => Answer::Skipped,
                };
                g.set(*question, answer);
                if g.asking().is_none() {
                    g.stage = Stage::Card;
                    g.card += 1;
                }
            }
            Event::SteppedBack => {
                let last = g.last_answered().ok_or(Refusal::NothingBefore)?;
                g.set(last, Answer::None);
                g.widen(last, g.project.is_none() || last.is_wide());
                g.stage = Stage::Asking;
            }
            Event::StartedOver => {
                if !g.is_open() {
                    return Err(Refusal::OutOfPlace);
                }
                g = Genesis {
                    stage: Stage::Dropped,
                    goal: String::new(),
                    stated: String::new(),
                    project: None,
                    wide: [false; 3],
                    offer: None,
                    who: Answer::None,
                    why: Answer::None,
                    rule: Answer::None,
                    ..g
                };
            }
            Event::Edited { line, text } => {
                if g.stage != Stage::Card {
                    return Err(Refusal::NoCard);
                }
                let text = words(text)?;
                match line {
                    Line::Goal => g.goal = text,
                    q => g.set(*q, Answer::Given(text)),
                }
                g.card += 1;
            }
            Event::Held { line, everywhere } => {
                if g.stage != Stage::Card {
                    return Err(Refusal::NoCard);
                }
                if g.holds(*line, !everywhere).is_none() {
                    return Err(Refusal::NothingToHold);
                }
                g.widen(*line, *everywhere);
                g.card += 1;
            }
            Event::Agreed { card } => {
                if g.stage != Stage::Card {
                    return Err(Refusal::NoCard);
                }
                if *card != g.card {
                    return Err(Refusal::StaleCard);
                }
                g.stage = Stage::Agreed;
                g.agreed = Some((*card, at.to_owned()));
            }
            Event::Tidied { planks } => {
                if g.stage != Stage::Agreed {
                    return Err(Refusal::OutOfPlace);
                }
                g.tidied.clone_from(planks);
            }
            Event::Launched { task } => {
                if g.stage != Stage::Agreed {
                    return Err(Refusal::OutOfPlace);
                }
                g.stage = Stage::Launched;
                g.task = Some(*task);
            }
            Event::Yielded => {
                if g.is_over() {
                    return Err(Refusal::OutOfPlace);
                }
                g.stage = Stage::Yielded;
            }
        }
        Ok(g)
    }
}

/// What Genesis writes, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Plank {
    Principle,
    World,
    Voyage,
}

impl Plank {
    pub const ALL: [Plank; 3] = [Plank::Principle, Plank::World, Plank::Voyage];

    /// No Principle is written for a rule that was skipped, or that is about the one goal.
    pub fn needed(self, g: &Genesis) -> bool {
        self != Plank::Principle || g.holds(Line::Rule, true).is_some()
    }

    /// A Vision that nobody stated stays a draft: nobody vouches for it.
    pub fn vouchable(self, g: &Genesis) -> bool {
        self != Plank::World || g.holds(Line::Why, true).is_some()
    }
}

/// The planks an agreement to this card writes.
pub fn planks(g: &Genesis) -> impl Iterator<Item = Plank> {
    Plank::ALL.into_iter().filter(|p| p.needed(g))
}

/// What stands where a plank goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Found {
    Blank,
    /// This card's plank, a draft.
    Written,
    /// This card's plank, with the sovereign's verification.
    Vouched,
    /// This card's plank as a commit hook made it: it stands, and nobody signs it.
    Tidied,
    /// Something else: the sovereign's own hand.
    Hand,
}

/// Where the planks go and the first Task is kept.
pub trait World {
    fn find(&self, g: &Genesis, p: Plank) -> Result<Found>;
    /// Writes every plank that the card needs and that is not there, all of them or none, each
    /// with the sovereign's verification where [`Plank::vouchable`] says so and nothing can change
    /// the page on its way (Genesis.tla `hooked`).
    fn write(&mut self, g: &Genesis) -> Result<()>;
    fn vouch(&mut self, g: &Genesis, p: Plank) -> Result<()>;
    /// The first Task, if it is there already.
    fn task(&self) -> Result<Option<i64>>;
    fn create_task(&mut self, g: &Genesis) -> Result<i64>;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Step {
    Write,
    /// For a plank that [`Step::Write`] left without the verification, because something may change
    /// a page on its way, or that an earlier version wrote.
    Vouch(Plank),
    /// That a commit hook changed these.
    Tell(Vec<Plank>),
    CreateTask,
    Launch(i64),
    Yield,
}

/// What an agreement wants done next, from what is already there. `None`: nothing, for there is
/// no agreement or it is carried out.
pub fn next(g: &Genesis, w: &impl World) -> Result<Option<Step>> {
    if g.stage != Stage::Agreed {
        return Ok(None);
    }
    if let Some(task) = w.task()? {
        return Ok(Some(Step::Launch(task)));
    }
    let mut todo = Step::CreateTask;
    let mut tidied = Vec::new();
    for p in Plank::ALL.into_iter().filter(|p| p.needed(g)) {
        match w.find(g, p)? {
            Found::Hand => return Ok(Some(Step::Yield)),
            Found::Blank => todo = Step::Write,
            Found::Written if p.vouchable(g) && todo == Step::CreateTask => todo = Step::Vouch(p),
            Found::Written | Found::Vouched => {}
            Found::Tidied => tidied.push(p),
        }
    }
    if todo == Step::CreateTask && tidied != g.tidied {
        todo = Step::Tell(tidied);
    }
    Ok(Some(todo))
}
