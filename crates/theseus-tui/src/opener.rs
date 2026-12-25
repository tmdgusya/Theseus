//! The first message where nobody has stated a goal yet. A greeting or a call for help looks like
//! a goal, and no list of words tells them apart in every language. So what is typed comes back
//! once, with "Is this your first goal?", and only a pick makes it one. A line that asks
//! something is answered, and an example that was picked has been picked already.
//!
//! With a model connected Theseus answers for real (`spec/GenesisTalk.tla`), and once it has, all
//! that is typed is talk: it puts a goal on a card itself when that is what is wanted. Whoever
//! types on without a pick is answered too, and can still pick what they said, below the answer.

use std::time::Instant;

use theseus_genesis::{Asks, asks};

use crate::app::{Speaker, Tui, View};
use crate::attach::WithPictures;
use crate::connect::Typed;
use crate::genesis::{CONNECT, plain};
use crate::talk::What;

pub(crate) const YES: &str = "Yes, start with this";
pub(crate) const EARLIER: &str = "No, what I said before it";
const TALK: &str = "No, just talking";

/// What Theseus is for, said to whoever was not stating a goal while no model can answer them.
const ABOUT: &str = "Then nothing is saved. I take one goal, ask a few short questions, and start \
    the work once you agree. So tell me one thing you want done, in your own words. /help says \
    what else you can do.";

/// The words that may be the first goal.
#[derive(Debug, Clone, Default)]
pub(crate) struct Opener {
    pub words: String,
    /// What was typed before them, which may be the goal just as well.
    pub before: Option<String>,
    pub pick: Option<usize>,
    /// They were answered as talk, because whoever typed them went on without a pick. They are in
    /// the talk now, and can still be picked below it.
    pub offered: bool,
}

impl Opener {
    pub fn new(words: String) -> Opener {
        Opener {
            words,
            ..Opener::default()
        }
    }
}

impl Tui {
    /// Something was said to Theseus in this conversation.
    pub(crate) fn talks(&self) -> bool {
        let mut lines = self.snap.talk.lines.iter();
        lines.any(|l| matches!(l.what, What::Said { .. }))
    }

    /// A line typed before there is a goal. `true`: it came back, and nothing was sent.
    pub(crate) fn first_words(&mut self, text: &str) -> bool {
        let picked = self.example.is_some_and(|i| self.examples()[i] == text);
        let asks = asks(text) == Asks::Yes;
        let offered = self.opener.as_ref().is_some_and(|o| o.offered);
        if self.first_goal.is_some() || !self.is_blank() || picked || offered {
            return false;
        }
        if self.opener.is_some() {
            // the question is there, and so is what comes of the line
            self.go(View::Chat);
        }
        let mentioned = self.attached.mentioned(text);
        if self.opener.is_some() && !mentioned && !asks && self.names_a_choice(text) {
            return true;
        }
        if self.opener.is_some() && !mentioned && self.blocked().is_none() {
            self.answer_anyway(text, asks);
            return true;
        }
        if asks {
            return false;
        }
        if self.opener.is_none() && (self.talks() || mentioned) {
            return false;
        }
        let earlier = self.opener.take();
        if let Some(first) = earlier.as_ref().and_then(|o| o.before.clone()) {
            self.aside(Speaker::You, first);
        }
        let before = earlier.map(|o| o.words);
        if self.at_home() && self.motion {
            self.cast_off = Some(Instant::now());
        }
        self.go(View::Chat);
        self.opener = Some(Opener {
            before: before.filter(|b| plain(b) != plain(text)),
            ..Opener::new(text.to_owned())
        });
        self.clear_box();
        self.chat.top = None;
        true
    }

    /// Whoever types on instead of picking gets an answer to all they said. What may be a goal
    /// among it can still be picked, below the answer. `asks`: `text` states none.
    fn answer_anyway(&mut self, text: &str, asks: bool) {
        let Some(o) = self.opener.clone() else {
            return;
        };
        let said = [o.before.as_deref(), Some(&o.words), Some(text)];
        let said: Vec<&str> = said.into_iter().flatten().collect();
        // refused, the line stays in the box and the words where they were
        if !self.talk_of(&said.join("\n")) {
            return;
        }
        self.clear_box();
        let (before, words) = match asks || plain(&o.words) == plain(text) {
            true => (None, o.words),
            false => (Some(o.words), text.to_owned()),
        };
        self.opener = Some(Opener {
            before,
            words,
            pick: None,
            offered: true,
        });
    }

    pub(crate) fn opener_choices(&self) -> Vec<&'static str> {
        let Some(o) = &self.opener else {
            return Vec::new();
        };
        if o.offered {
            // a card of the talk takes its place
            return match self.choices().is_empty() {
                true if o.before.is_some() => vec![EARLIER, YES],
                true => vec![YES],
                false => Vec::new(),
            };
        }
        let mut out = vec![YES];
        out.extend(o.before.is_some().then_some(EARLIER));
        out.push(TALK);
        let connects = self.blocked().is_some() && self.unread().is_none();
        out.extend(connects.then_some(CONNECT));
        out
    }

    pub(crate) fn choose_opener(&mut self, choice: &str) {
        let Some(o) = &self.opener else {
            return;
        };
        let words = match choice {
            CONNECT => return self.connect_one(),
            TALK if self.blocked().is_none() => {
                let words = o.before.iter().chain([&o.words]);
                let words = words.map(String::as_str).collect::<Vec<_>>().join("\n");
                if self.talk_of(&words) {
                    self.opener = None;
                }
                return;
            }
            TALK => {
                self.leave_opener("");
                return self.hear(Ok(ABOUT.into()));
            }
            EARLIER => o.before.clone().unwrap_or_default(),
            _ => o.words.clone(),
        };
        let reply = self.submits(&format!("/genesis {words}"));
        // refused, it waits to be picked again
        if reply.is_ok() {
            self.leave_opener(&words);
        }
        self.hear(reply);
        self.chat.top = None;
        self.refresh();
    }

    /// Sends `words` as talk, whatever they look like. `false`: it was refused, and the reason
    /// is on screen.
    pub(crate) fn talk_of(&mut self, words: &str) -> bool {
        let said = WithPictures {
            words: words.to_owned(),
            pasted: self.pasted_in(words),
            ..WithPictures::default()
        };
        let reply = self.has_engine(move |b| b.say_with(said));
        let sent = reply.is_ok();
        self.hear(reply);
        self.chat.top = None;
        self.refresh();
        sent
    }

    /// Nothing waits to be asked about any more, because `goal` was stated or it was all talk.
    /// What was typed on the way and is not the goal stays in the talk.
    pub(crate) fn leave_opener(&mut self, goal: &str) {
        let Some(o) = self.opener.take() else {
            return;
        };
        if o.offered {
            return;
        }
        for words in o.before.into_iter().chain([o.words]) {
            if plain(&words) != plain(goal) {
                self.aside(Speaker::You, words);
            }
        }
    }

    /// Esc: the words are in the box again, as they were before they were sent, and those before
    /// them wait again.
    pub(crate) fn unsay(&mut self) {
        if let Some(o) = self.opener.take_if(|o| !o.offered) {
            self.console.line = Typed::new(o.words);
            self.opener = o.before.map(Opener::new);
        }
        self.opener.take_if(|o| o.offered);
    }

    /// `/new` before there is a goal: the opening screen again. `false`: there is a goal, or a
    /// talk on record, which the engine closes.
    pub(crate) fn open_afresh(&mut self) -> bool {
        let afresh = self.first_goal.is_none() && self.is_blank();
        if afresh {
            self.opener = None;
            self.console.asides.clear();
        }
        afresh && !self.talks()
    }
}
