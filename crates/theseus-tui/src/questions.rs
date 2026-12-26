//! A crew's question (a petition) in the conversation: the options it can be answered with, and
//! what becomes of words typed while it waits (`spec/ConversationAnswers.tla`).
//!
//! Only a pick answers a question: one of its options, or "Answer with this" under words
//! that were typed. A yes or no that a program reads takes no words as its answer: its card offers
//! the verdicts, and the words only go along with the one that is picked. A typed yes lights
//! "Approve" there, as it lights the button of an offer, and the pick is still theirs to make.
//!
//! Which typed words come back to be asked about is [`Tui::hold`]'s rule. It is there so that an
//! answer is never lost in the talk, and so that talk is not asked about over and over:
//!
//! - words that are one of the options always come back: they are hardly anything else;
//! - other words come back once for each question. After "Just talking", or when the sovereign
//!   simply types on, they are talk, and the footer says that the question still waits;
//! - a line that ends in a question mark, and a command, never do: neither is an answer. Nor does
//!   a bare "yes" while another card has something to do on it: it may be meant for that one.
//!
//! In the box of opened work the same holds for the questions of that work, and what is no answer
//! goes to its crew.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use rusqlite::{Connection, params};
use theseus_genesis::{Asks, asks};
use theseus_lang::{Lang, Phrase};
use theseus_ledger::{PetitionId, Ref, TaskId, VERDICTS, Verdict};

use crate::Reply;
use crate::app::{Choice, Prompt, Speaker, Tui, View};
use crate::connect::Typed;
use crate::reader::{Cite, Petition, Snapshot, Task, collect, has_table, json};
use crate::talk::{self, What};

/// What the ledger knows about a petition beside its question and its answer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asked {
    /// The answers it offers. Any other may be given too.
    pub options: Vec<String>,
    /// The Task whose crew asks, or that a dispatcher asks about.
    pub work: Option<TaskId>,
    /// The line of the conversation it was answered after. `None`: it waits, or it was answered
    /// before this conversation began.
    pub after: Option<i64>,
}

/// [`Asked`] of every petition; `talk`: the conversation on screen.
pub(crate) fn read(
    conn: &Connection,
    talk: Option<TaskId>,
) -> rusqlite::Result<BTreeMap<PetitionId, Asked>> {
    let options: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('petitions') WHERE name = 'options')",
        [],
        |r| r.get(0),
    )?;
    let options = if options { "p.options" } else { "NULL" };
    let mut work = Vec::new();
    if has_table(conn, "run_calls")? {
        work.push(
            "SELECT r.task_id FROM run_calls c JOIN runs r ON r.id = c.run_id
             WHERE c.execution_id = p.execution_id",
        );
    }
    if has_table(conn, "dispatches")? {
        work.push("SELECT d.task_id FROM dispatches d WHERE d.gate = p.execution_id");
    }
    let work = match work.as_slice() {
        [] => "NULL".to_owned(),
        some => format!("({} LIMIT 1)", some.join(" UNION ALL ")),
    };
    let said = match has_table(conn, "talk")? {
        true => collect(
            conn,
            "SELECT at, max(id) OVER (ORDER BY at, id) FROM talk WHERE conversation = ?1 ORDER BY at, id",
            params![talk.map(|t| t.0)],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
        )?,
        false => Vec::new(),
    };
    let last_before = |at: &String| {
        let n = said.partition_point(|(said, _)| said <= at);
        n.checked_sub(1).map(|i| said[i].1)
    };
    let rows = collect(
        conn,
        &format!("SELECT p.id, {options}, {work}, p.answered_at FROM petitions p"),
        [],
        |r| {
            let options = json(1, r.get(1)?)?.unwrap_or_default();
            let asked = Asked {
                options: serde_json::from_value(options).unwrap_or_default(),
                work: r.get::<_, Option<i64>>(2)?.map(TaskId),
                after: r
                    .get::<_, Option<String>>(3)?
                    .as_ref()
                    .and_then(last_before),
            };
            Ok((PetitionId(r.get(0)?), asked))
        },
    )?;
    Ok(rows.into_iter().collect())
}

impl Snapshot {
    /// The Task a petition is about.
    pub(crate) fn work_of(&self, p: PetitionId) -> Option<&Task> {
        self.task(self.asked.get(&p)?.work?)
    }

    pub(crate) fn options(&self, p: PetitionId) -> &[String] {
        self.asked.get(&p).map_or(&[], |a| &a.options)
    }

    pub(crate) fn petition(&self, id: PetitionId) -> Option<&Petition> {
        self.petitions.get(id)
    }

    /// `answer` as it was given to the petition: a verdict in words of the bridge.
    pub(crate) fn answered_as(&self, id: PetitionId, answer: &str) -> Phrase {
        match self.options(id) == VERDICTS {
            true => Phrase::with(|lang| said_answer(answer, lang)),
            false => answer.into(),
        }
    }

    pub(crate) fn waits(&self, id: PetitionId) -> bool {
        self.petition(id).is_some_and(|p| p.answer.is_none())
    }
}

/// A verdict, and the words that went along with it, in the words of the bridge.
fn said_answer(answer: &str, lang: Lang) -> String {
    let Some((verdict, words)) = Verdict::said(answer) else {
        return answer.to_owned();
    };
    let verdict = match verdict {
        Verdict::Approved => lang.act.approve_word,
        Verdict::Rejected => lang.act.reject_word,
    };
    match words {
        Some(words) => format!("{verdict}: {words}"),
        None => verdict.to_owned(),
    }
}

/// How long a button that a "yes" lit takes no `Enter`: some send a line with two, and the second
/// must decide nothing the person has not seen.
const GLANCE: Duration = Duration::from_millis(500);

/// Words that may be the answer to a question, until the sovereign says what they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Held {
    pub petition: PetitionId,
    pub words: String,
    /// They were typed as an answer, after "Something else…".
    pub meant: bool,
    /// They were typed in the box of this work, and go there when they are no answer.
    pub to: Option<TaskId>,
}

/// `text` without what does not change its meaning, to compare it with an option.
pub(crate) fn plain(text: &str) -> String {
    text.trim()
        .trim_matches(['"', '\'', '`', '“', '”', '.', '!'])
        .trim()
        .to_lowercase()
}

/// Agreement with what is on screen, which is no answer of its own: one such word, or several,
/// such as "네 좋아요".
pub(crate) fn agrees(text: &str) -> bool {
    let text = plain(text);
    is_yes(&text)
        || (Lang::ALL.iter()).any(|lang| plain(lang.act.answer_with_this) == text)
        || text
            .split_once([' ', ','])
            .is_some_and(|(first, rest)| is_yes(first) && agrees(rest))
}

fn is_yes(text: &str) -> bool {
    matches!(
        text,
        "yes"
            | "y"
            | "ok"
            | "okay"
            | "sure"
            | "yes please"
            | "do it"
            | "yes, do it"
            | "send"
            | "send it"
            | "yes, send it"
            | "answer with this"
            | "go ahead"
            | "sounds good"
            | "네"
            | "넵"
            | "네네"
            | "예"
            | "응"
            | "ㅇㅇ"
            | "ㅇㅋ"
            | "좋아"
            | "좋아요"
            | "그래"
            | "그래요"
            | "해줘"
            | "해 줘"
            | "해주세요"
            | "해 주세요"
            | "그렇게 해"
            | "그렇게 해줘"
            | "그렇게 하자"
            | "그걸로 해"
            | "그걸로 해줘"
            | "그걸로 하자"
            | "이걸로 해"
            | "이걸로 하자"
    )
}

impl Tui {
    /// What can be picked about a question: its own options, words of one's own, a talk.
    pub(crate) fn question_choices(&self, p: PetitionId) -> Vec<(Choice, String)> {
        let options = self.snap.options(p);
        let act = &self.lang.act;
        let other = match options {
            [] => act.write_answer,
            some if some == VERDICTS => act.in_words,
            _ => act.something_else,
        };
        let word = |o: &String| match options == VERDICTS {
            true => said_answer(o, self.lang),
            false => o.clone(),
        };
        options
            .iter()
            .enumerate()
            .map(|(i, o)| (Choice::Reply(p, i), word(o)))
            .chain([
                (Choice::Other(p), other.to_owned()),
                (Choice::Discuss(p), act.talk_over.to_owned()),
            ])
            .collect()
    }

    /// The same on the Deck, with why it was asked after them: as many presses pick the same
    /// answer as in the talk.
    pub(crate) fn deck_choices(&self, p: PetitionId) -> Vec<(Choice, String)> {
        let mut out = self.question_choices(p);
        out.push((Choice::Why(p), self.lang.act.why_it_asks.to_owned()));
        out
    }

    /// What can be picked about the words that came back.
    pub(crate) fn held_choices(&self) -> Vec<(Choice, String)> {
        let Some(h) = &self.held else {
            return Vec::new();
        };
        let act = &self.lang.act;
        let back = if h.meant {
            (Choice::Reword, act.change_it)
        } else {
            (Choice::JustTalk, act.just_talking)
        };
        let options = self.snap.options(h.petition);
        let named = options.iter().any(|o| plain(o) == plain(&h.words));
        let mut out = match self.snap.waits(h.petition) {
            true if options == VERDICTS => vec![
                (Choice::Verdict(Verdict::Approved, !named), act.approve),
                (Choice::Verdict(Verdict::Rejected, false), act.reject),
            ],
            true => vec![(Choice::Send, act.answer_with_this)],
            false => Vec::new(),
        };
        if options == VERDICTS && !named && !out.is_empty() {
            out.push((Choice::Verdict(Verdict::Rejected, true), act.reject_saying));
        }
        out.push(back);
        out.into_iter().map(|(c, w)| (c, w.to_owned())).collect()
    }

    /// The question `text` may answer (the rule is at the top of this file).
    fn meant_for(&self, text: &str, to: Option<TaskId>) -> Option<PetitionId> {
        // the one nearest the box first
        let open: Vec<PetitionId> = match to {
            Some(work) => self.asked_by(work),
            None => self.snap.open_petitions().map(|p| p.id).collect(),
        };
        let is_option = |p: &&PetitionId| {
            let options = self.snap.options(**p);
            options.iter().any(|o| plain(o) == plain(text))
        };
        if let Some(p) = open.iter().rev().find(is_option) {
            return Some(*p);
        }
        if asks(text) == Asks::Yes {
            return None;
        }
        // agreement with something else on offer: Theseus says how to pick it
        let others = match to {
            Some(work) => !self.offered_here(work).is_empty(),
            None => self.choices().iter().any(|c| c.proposes()),
        };
        if agrees(text) && others {
            return None;
        }
        open.into_iter().rev().find(|p| !self.talked.contains(p))
    }

    /// Lights a button because of a typed "yes". `Enter` picks it, but not the `Enter` that only
    /// follows the one after "yes" out of habit ([`GLANCE`]).
    fn light(&mut self, choice: Choice, button: &str) {
        self.chat.pick = Some(choice);
        self.chat.reveal = true;
        self.lit = Some(Instant::now());
        self.notice = Some((self.lang.ask.enter_picks(&button), false));
    }

    /// Whether an `Enter` on what is lit is a pick: a "yes" did not light it only just now.
    pub(crate) fn seen_lit(&self) -> bool {
        self.lit.is_none_or(|at| at.elapsed() >= GLANCE)
    }

    /// A bare "yes" typed right under the card of the newest answer: its first button is lit, so
    /// that `Enter` picks it. Nothing is sent and nothing decided (ConversationActs.tla `Nod`).
    /// Said once more it goes out as talk, for it may have been meant so.
    pub(crate) fn nod(&mut self, text: &str) -> bool {
        // a question that waits, or words on a card, may be what it answers
        if !agrees(text) || self.held.is_some() || self.snap.open_petitions().next().is_some() {
            return false;
        }
        let Some((line, card)) = self.newest_card() else {
            return false;
        };
        if self.nodded.replace(line) == Some(line) {
            self.chat.pick = None;
            return false;
        }
        let Some(button) = self.button(card) else {
            return false;
        };
        self.clear_box();
        self.light(card, &button);
        true
    }

    /// The first choice of the last card under the newest answer, if that ends the talk, and the
    /// line it stands in.
    fn newest_card(&self) -> Option<(i64, Choice)> {
        let line = self.snap.talk.lines.last()?;
        let What::Said {
            reply,
            offers,
            acts,
            ..
        } = &line.what
        else {
            return None;
        };
        if !matches!(
            reply,
            talk::Reply::Given {
                failed: None,
                stopped: false,
                ..
            }
        ) {
            return None;
        }
        let here = |c: &&Choice| match **c {
            Choice::Start(t) => offers.iter().any(|o| o.task == t && !o.put_off),
            Choice::Do(o, _) => acts.iter().any(|a| a.id == o),
            _ => false,
        };
        let choices = self.choices();
        let last = choices.iter().rfind(here)?.card();
        let first = choices.iter().find(|c| here(c) && c.card() == last)?;
        Some((line.id, *first))
    }

    /// The words on the button of work offered or of a card's option.
    fn button(&self, choice: Choice) -> Option<String> {
        Some(match choice {
            Choice::Start(_) => self.lang.act.start_it.to_owned(),
            Choice::Do(o, n) => {
                let (_, _, acts) = self.snap.talk.newest()?;
                let card = acts.iter().find(|a| a.id == o)?;
                card.options.get(n)?.button.is(self.lang).to_owned()
            }
            _ => return None,
        })
    }

    /// A line typed in the box while a question waits. `true`: it came back on a card, and
    /// nothing was sent.
    pub(crate) fn hold(&mut self, text: &str) -> bool {
        let to = self.work_open();
        if let Some(h) = &self.held {
            let options = self.snap.options(h.petition);
            if agrees(text) && !options.iter().any(|o| plain(o) == plain(text)) {
                let (_, first) = self.held_choices().swap_remove(0);
                self.clear_box();
                self.notice = Some((self.lang.ask.pick_with_arrows(&first), false));
                return true;
            }
            self.type_on();
        }
        let Some(p) = self.meant_for(text, to) else {
            return false;
        };
        self.put_on_card(p, text, false);
        if agrees(text) && self.snap.options(p) == VERDICTS {
            let (approve, button) = self.held_choices().swap_remove(0);
            self.light(approve, &button);
        }
        true
    }

    /// `words` wait on a card for the sovereign's pick.
    pub(crate) fn put_on_card(&mut self, petition: PetitionId, words: &str, meant: bool) {
        self.type_on();
        let pages = self.sessions.values_mut().map(|s| &mut s.read);
        for read in pages.chain([&mut self.chat.read]) {
            read.changes(Choice::Send.card());
        }
        // on the page of the work that asks, the card stands there
        let asks = self.snap.work_of(petition).map(|t| t.id);
        let to = self.work_open().filter(|t| Some(*t) == asks);
        self.held = Some(Held {
            petition,
            words: words.to_owned(),
            meant,
            to,
        });
        if self.console.prompt.is_open() {
            self.clear_box();
        } else {
            self.console.line = Typed::default();
            self.talk_again();
        }
        if let Some(s) = to.and_then(|t| self.sessions.get_mut(&t)) {
            s.pick = None;
            return s.follow();
        }
        self.chat.top = None;
        self.chat.pick = None;
        self.go(View::Chat);
    }

    /// The sovereign went on without a pick: what was held was talk. An answer they meant is
    /// kept as a draft instead.
    fn type_on(&mut self) {
        match self.held.take() {
            Some(h) if h.meant => {
                self.drafts.insert(Prompt::Answer(h.petition), h.words);
            }
            Some(h) => self.just_talk(&h.words, h.to),
            None => {}
        }
    }

    /// Words that came back, or could have, are talk after all; the questions that wait now are
    /// not asked about again.
    fn just_talk(&mut self, words: &str, to: Option<TaskId>) {
        let reply = match to {
            Some(work) => {
                self.talked.extend(self.asked_by(work));
                self.deliver(words, Some(Ref::Task(work)))
            }
            None => {
                self.talked.extend(self.snap.open_petitions().map(|p| p.id));
                self.converse(words, View::Chat)
            }
        };
        // refused, such as for want of a model: they go back where a refused line stays
        if reply.is_err() && !self.typing() {
            self.console.line = Typed::new(words.to_owned());
        }
        if to.is_some()
            && let Err(why) = &reply
        {
            self.notice = Some((format!("✗ {}", why.is(self.lang)), true));
        }
        self.hear(reply);
    }

    /// Says on the footer that a line went to the talk while a question waits.
    pub(crate) fn still_waits(&mut self) {
        if self.snap.open_petitions().next().is_some() {
            self.notice = Some((self.lang.ask.sent_as_talk.into(), false));
        }
    }

    /// Carries out a pick on a question or on words that came back.
    pub(crate) fn choose_answer(&mut self, choice: Choice) {
        match choice {
            Choice::Reply(p, i) => {
                if let Some(option) = self.snap.options(p).get(i).cloned() {
                    self.answer_with(p, &option);
                }
            }
            Choice::Other(p) => self.ask(Prompt::Answer(p), None),
            Choice::Discuss(p) => {
                self.talked.insert(p);
                self.ask(Prompt::Discuss(p), None);
            }
            Choice::Why(p) => self.read_why(Cite::Ref(Ref::Petition(p))),
            Choice::Send => {
                if let Some(h) = self.held.take()
                    && !self.answer_with(h.petition, &h.words)
                {
                    self.held = Some(h);
                }
            }
            Choice::Verdict(verdict, with) => {
                if let Some(h) = self.held.take() {
                    let words = with.then_some(h.words.as_str());
                    if !self.answer_with(h.petition, &verdict.with(words)) {
                        self.held = Some(h);
                    }
                }
            }
            Choice::Reword => {
                if let Some(h) = self.held.take() {
                    self.ask(Prompt::Answer(h.petition), Some(&h.words));
                }
            }
            Choice::JustTalk => {
                if let Some(h) = self.held.take() {
                    self.just_talk(&h.words, h.to);
                    self.refresh();
                }
            }
            _ => {}
        }
    }

    /// The sovereign's answer. `false`: it was refused, and the question still waits.
    fn answer_with(&mut self, p: PetitionId, answer: &str) -> bool {
        let question = self.snap.petition(p).map(|p| p.question.clone());
        let says = answer.to_owned();
        let reply: Reply = self.has_engine(move |b| b.answer_petition(p, &says));
        let given = reply.is_ok();
        if self.view != View::Chat {
            self.notice = match &reply {
                Ok(said) if said.is_empty() => None,
                Ok(said) => Some((said.is(self.lang).to_owned(), false)),
                Err(why) => Some((format!("✗ {}", why.is(self.lang)), true)),
            };
        }
        if given {
            self.given.insert(p);
            self.drafts.remove(&Prompt::Answer(p));
            self.aside(Speaker::Theseus, question.unwrap_or_default());
            self.aside(Speaker::You, self.snap.answered_as(p, answer));
        }
        self.hear(reply);
        if !given {
            return false;
        }
        self.answered.push(p);
        self.refresh();
        let woke = self.snap.petition(p).map(|q| q.execution);
        let woke = woke.and_then(|e| self.snap.execs.iter().find(|x| x.id == e));
        if let Some(e) = woke {
            self.deck = Some(self.row_of(e));
        }
        true
    }

    /// The question that words were held for has its answer now, from here or elsewhere: they go
    /// back to the box when it is free, and stay on their card until then.
    pub(crate) fn return_held(&mut self) {
        let over = |h: &mut Held| {
            self.reader.health == crate::reader::Health::Ok && !self.snap.waits(h.petition)
        };
        if !self.typing()
            && let Some(h) = self.held.take_if(over)
        {
            self.console.line = Typed::new(h.words);
            self.notice = Some((self.lang.ask.has_answer.into(), false));
        }
        self.return_draft();
    }

    /// The same for a draft: what it was for is over, and nothing would lead back to it.
    pub(crate) fn return_draft(&mut self) {
        if self.typing() || self.reader.health != crate::reader::Health::Ok {
            return;
        }
        let over = |prompt: &Prompt| match prompt {
            Prompt::Answer(p) | Prompt::Discuss(p) => !self.snap.waits(*p),
            Prompt::Reject(p) | Prompt::DiscussChange(p) => self.proposal(*p).is_none(),
            Prompt::Change(_) => self.first_goal_open().is_none(),
            Prompt::Say | Prompt::About(_) | Prompt::Correct(_) => false,
        };
        let Some(prompt) = self.drafts.keys().copied().find(over) else {
            return;
        };
        if let Some(words) = self.drafts.remove(&prompt) {
            self.console.line = Typed::new(words);
            self.notice = Some((self.lang.ask.settled.into(), false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_option_is_known_however_it_is_typed_and_agreement_is_no_answer() {
        assert_eq!(plain(" “Keep it.” "), plain("keep it"));
        assert_ne!(plain("8"), plain("9"));
        assert!(agrees("Yes!") && agrees("send it") && agrees("좋아요!") && agrees("ㅇㅇ"));
        assert!(agrees("네 좋아요") && agrees("네, 그렇게 해줘!") && agrees("ok, do it"));
        assert!(!agrees("좋아, 근데 기한은?") && !agrees("네?") && !agrees("네 다음"));
        assert!(!agrees("8") && !agrees("yes, but blue"));
    }
}
