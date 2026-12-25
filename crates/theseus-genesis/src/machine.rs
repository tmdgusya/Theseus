//! The state machine of `spec/Genesis.tla`. Events carry the spec's action names in the past
//! tense; what the spec calls volatile (the screen, the pen) belongs to the caller.

use serde::{Deserialize, Serialize};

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

    /// What the sovereign is asked for this line.
    pub fn question(self) -> &'static str {
        match self {
            Line::Who => "Who will use it first?",
            Line::Why => "What gets better when it works?",
            Line::Rule => "If I can't have both, which wins: easy to use, or doing more?",
            Line::Goal => "What shall we work on?",
        }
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
    /// The answer given last was taken back: its question is open again.
    SteppedBack,
    /// That was not the goal: it is dropped, with all that was answered.
    StartedOver,
    /// `card`: the version that was on the sovereign's screen.
    Agreed {
        card: u32,
    },
    Launched {
        task: i64,
    },
    Yielded,
}

/// Why an event does not fit the state it met. Nothing changes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("the first goal is already being talked over")]
    AlreadyBegun,
    #[error("there is no first goal yet")]
    NotBegun,
    #[error("that needs a few words")]
    Empty,
    #[error("there is no answer to take back")]
    NothingBefore,
    #[error("that question is not open")]
    NotAsked,
    #[error("the card is not open")]
    NoCard,
    #[error("the card changed since you saw it; look again")]
    StaleCard,
    #[error("the first goal is not at that point")]
    OutOfPlace,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Genesis {
    pub stage: Stage,
    pub goal: String,
    /// The card the goal was picked on; `None`: the sovereign typed it.
    pub offer: Option<i64>,
    pub who: Answer,
    pub why: Answer,
    pub rule: Answer,
    /// The version of the card laid last; 0 before there was one. None is used twice, so a screen
    /// that shows an earlier card cannot agree to this one.
    pub card: u32,
    /// The version agreed to and when.
    pub agreed: Option<(u32, String)>,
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
            let Event::Begun { goal, offer } = event else {
                return Err(Refusal::NotBegun);
            };
            return Ok(Genesis {
                stage: Stage::Asking,
                goal: words(goal)?,
                offer: *offer,
                who: Answer::None,
                why: Answer::None,
                rule: Answer::None,
                card: last,
                agreed: None,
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
                g.stage = Stage::Asking;
            }
            Event::StartedOver => {
                if !g.is_open() {
                    return Err(Refusal::OutOfPlace);
                }
                g = Genesis {
                    stage: Stage::Dropped,
                    goal: String::new(),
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Plank {
    Principle,
    World,
    Voyage,
}

impl Plank {
    pub const ALL: [Plank; 3] = [Plank::Principle, Plank::World, Plank::Voyage];

    /// No Principle is written for a rule that was skipped.
    fn needed(self, g: &Genesis) -> bool {
        self != Plank::Principle || g.rule.text().is_some()
    }

    /// A Vision that was skipped stays a draft: nobody vouches for it.
    fn vouchable(self, g: &Genesis) -> bool {
        self != Plank::World || g.why.text().is_some()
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
    /// Something else: the sovereign's own hand.
    Hand,
}

/// Where the planks go and the first Task is kept.
pub trait World {
    fn find(&self, g: &Genesis, p: Plank) -> Result<Found>;
    fn write(&mut self, g: &Genesis, p: Plank) -> Result<()>;
    fn vouch(&mut self, p: Plank) -> Result<()>;
    /// The first Task, if it is there already.
    fn task(&self) -> Result<Option<i64>>;
    fn create_task(&mut self, g: &Genesis) -> Result<i64>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    Write(Plank),
    Vouch(Plank),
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
    let mut todo = None;
    for p in Plank::ALL.into_iter().filter(|p| p.needed(g)) {
        let step = match w.find(g, p)? {
            Found::Hand => return Ok(Some(Step::Yield)),
            Found::Blank => Step::Write(p),
            Found::Written if p.vouchable(g) => Step::Vouch(p),
            Found::Written | Found::Vouched => continue,
        };
        todo = todo.or(Some(step));
    }
    Ok(Some(todo.unwrap_or(Step::CreateTask)))
}
