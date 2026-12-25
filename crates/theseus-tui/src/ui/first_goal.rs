//! Drawing the first goal: the globe over the conversation, what was answered, and the question
//! or the card that is open, which always comes last.

use super::chat::{Said, column};
use super::*;
use crate::genesis::{CARD, label, line};
use crate::globe::{self, Look};
use theseus_genesis::{Answer, Genesis, Stage};

/// Rows of sky below which the globe is not drawn, and the most it takes.
const SKY: (u16, u16) = (8, 23);
/// How many rows a question takes with its choices.
const QUESTION: usize = 8;
/// What stands on the card for a question that was skipped.
const UNDECIDED: &str = "not decided yet";

impl Tui {
    /// The globe in the sky over the conversation, and the thread from it to the margin. `talk`:
    /// how many rows the talk takes, the question or the card included. The globe has what is
    /// left over, and none when the talk does not fit. Returns how many rows it took.
    pub(super) fn globe(&mut self, buf: &mut Buffer, body: Rect, talk: usize, s: Sty) -> u16 {
        let still = !self.motion;
        let waits = self.awaits_agreement();
        let Some(f) = &mut self.first_goal else {
            return 0;
        };
        if f.g.stage == Stage::Card {
            f.shown = f.g.card;
        }
        let holds = f.holds();
        let Some(show) = &mut f.globe else {
            return 0;
        };
        // the question that is on its way has its room already
        let talk = talk + if holds { QUESTION } else { 0 };
        let room = |rows: u16| body.height.saturating_sub(rows).min(SKY.1);
        let (small, big) = (room(talk as u16).min(17), room(5));
        let small = if small < SKY.0 { 0 } else { small };
        let size = if still { 0.0 } else { show.size() };
        let full = f64::from(small) + (f64::from(big) - f64::from(small)) * size;
        let rows = (full * (1.0 - show.gone())).round() as u16;
        show.seen = small > 0;
        if rows < 3 || full.round() < f64::from(SKY.0) || body.width < 40 {
            return 0;
        }
        let tall = full.round() as i32 - 1;
        let radius = (tall * 4 - 3) / 2;
        let since = |at: std::time::Instant| at.elapsed().as_secs_f64();
        let streams: Vec<f64> = show.streams.iter().map(|at| since(*at)).collect();
        let look = if still {
            Look {
                radius,
                spin: 0.35,
                age: Look::GATHERED,
                streams: &[],
                lit: 1.0,
                agreed: None,
            }
        } else {
            Look {
                radius: radius.min(i32::from(body.width) - 2),
                spin: show.spin(),
                age: since(show.born),
                streams: &streams,
                lit: show.lit(),
                agreed: show.agreed.map(since),
            }
        };
        // it leaves over the top
        let whole = Rect::new(0, 0, body.width, tall as u16);
        let mut sky = Buffer::empty(whole);
        sky.set_style(whole, s.base);
        globe::draw(
            &mut sky,
            whole,
            &look,
            self.renderer,
            self.palette,
            self.mode,
        );
        let up = (tall as u16 + 1).saturating_sub(rows);
        for y in up..whole.height {
            for x in 0..whole.width {
                buf[(body.x + x, body.y + y - up)] = sky[(x, y)].clone();
            }
        }
        let left = column(buf.area).x;
        let (mid, turn) = (body.x + body.width / 2, body.y + rows - 1);
        let red = if waits { s.red } else { s.dim };
        let along = "─".repeat(usize::from(mid.saturating_sub(left + 1)));
        buf.set_string(left, turn, format!("╭{along}╯"), red);
        rows
    }

    /// The card is open: the one thing here that is the sovereign's to decide.
    pub(super) fn awaits_agreement(&self) -> bool {
        self.first_goal_open()
            .is_some_and(|f| f.g.stage == Stage::Card)
    }

    /// What is settled: the goal as it was said, each question with its answer, and the card
    /// once it was agreed to.
    pub(super) fn first_goal_told(&self, w: usize, s: Sty) -> Vec<Said> {
        let Some(f) = &self.first_goal else {
            return Vec::new();
        };
        let bare = || Said::new(span("│", s.dim), "");
        let mut out = Vec::new();
        let say = |out: &mut Vec<Said>, text: &str, style: Style| {
            for part in wrap(text, w) {
                out.push(Said::new(span("│", s.dim), span(part, style)));
            }
        };
        for (i, part) in wrap(&f.g.goal, w).into_iter().enumerate() {
            let knot = if i == 0 {
                span("●", s.base)
            } else {
                span("│", s.dim)
            };
            out.push(Said::new(knot, span(part, s.bold)));
        }
        out.push(bare());
        say(
            &mut out,
            "Good. Three short questions, then I start.",
            s.base,
        );
        out.push(bare());
        for q in theseus_genesis::Line::QUESTIONS {
            let answer = match f.g.answer(q) {
                Answer::None => break,
                Answer::Given(text) => text,
                Answer::Skipped => "skipped",
            };
            say(&mut out, q.question(), s.dim);
            for (i, part) in wrap(answer, w).into_iter().enumerate() {
                let knot = if i == 0 {
                    span("●", s.base)
                } else {
                    span("│", s.dim)
                };
                out.push(Said::new(knot, span(part, s.bold)));
            }
            out.push(bare());
        }
        if f.g.agreed.is_some() {
            out.push(Said::new(
                span("○", s.dim),
                span("What we agreed on", s.dim),
            ));
            out.extend(card(&f.g, w, s));
            out.push(bare());
            say(
                &mut out,
                "Agreed. I hold the work to this, and ask you before I change it.",
                s.base,
            );
            if f.g.stage == Stage::Launched {
                say(
                    &mut out,
                    "I sent a crew to it. What comes of it shows here.",
                    s.base,
                );
            }
            out.push(bare());
        }
        out
    }

    /// The question or the card that is open, and what can be picked.
    pub(super) fn first_goal_rows(&self, w: usize, s: Sty) -> Vec<Said> {
        let choices = self.goal_choices();
        if choices.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Some(o) = &self.opener {
            if let Some(before) = &o.before {
                let text = format!("before it: {before}");
                out.push(Said::new(span("│", s.dim), span(fit(&text, w), s.dim)));
            }
            self.block(&mut out, span("●", s.base), &o.words, s.bold, w, s);
            out.push(Said::new(span("│", s.dim), ""));
            let ask = "Is this your first goal?";
            out.push(Said::new(span("│", s.dim), span(ask, s.bold)));
            return self.with_choices(out, choices, o.pick, s);
        }
        let Some(f) = self.first_goal_open() else {
            return Vec::new();
        };
        match (f.g.stage, f.g.asking()) {
            (_, Some(q)) => out.extend(
                wrap(q.question(), w)
                    .into_iter()
                    .map(|part| Said::new(span("│", s.dim), span(part, s.bold))),
            ),
            (Stage::Card, _) => {
                let red = s.red.add_modifier(Modifier::BOLD);
                out.push(Said::new(
                    span("⚑", s.red),
                    span("This is what I understood", red),
                ));
                let lines = self.under_their_questions(f, w, s);
                out.extend(lines);
                if f.reworded.is_none() {
                    self.block(&mut out, span("│", s.dim), &f.writes, s.dim, w, s);
                }
                if let Some(words) = &f.reworded {
                    self.block(&mut out, span("●", s.base), words, s.bold, w, s);
                    let ask = "Which line shall say that?";
                    out.push(Said::new(span("│", s.dim), span(ask, s.base)));
                }
            }
            _ => {}
        }
        // the lines of the card are choices too, drawn where they stand
        let drawn = if f.g.stage == Stage::Card {
            CARD.len()
        } else {
            0
        };
        let pick = f.pick.and_then(|i| i.checked_sub(drawn));
        self.with_choices(out, choices.into_iter().skip(drawn).collect(), pick, s)
    }

    /// The lines of the open card, each under the question it answers: nothing here can tell
    /// whether it does, so whoever agrees to it must see at once when it does not.
    fn under_their_questions(&self, f: &crate::genesis::FirstGoal, w: usize, s: Sty) -> Vec<Said> {
        let mut out = Vec::new();
        let new = f.preview();
        for (i, l) in CARD.into_iter().enumerate() {
            let ask = wrap(l.question(), w).into_iter();
            out.extend(ask.map(|part| Said::new(span("│", s.dim), span(part, s.dim))));
            let picked = f.pick == Some(i);
            let words = new.filter(|(at, _)| *at == l).map(|(_, words)| words);
            let (text, style) = match words.or(line(&f.g, l)) {
                Some(text) => (text, s.bold),
                None => (UNDECIDED, s.dim),
            };
            for (k, part) in wrap(text, w.saturating_sub(4)).into_iter().enumerate() {
                let mark = if picked && k == 0 { "› " } else { "  " };
                let part = format!(" {part} ");
                let line = vec![
                    span(mark, s.red),
                    span(part, if picked { s.sel } else { style }),
                ];
                let mut said = Said::new(span("│", s.dim), Line::from(line));
                said.picked = picked;
                out.push(said);
            }
        }
        out
    }

    /// `out` with what can be picked under it, one to a line.
    fn with_choices(
        &self,
        mut out: Vec<Said>,
        choices: Vec<&'static str>,
        pick: Option<usize>,
        s: Sty,
    ) -> Vec<Said> {
        for (i, choice) in choices.into_iter().enumerate() {
            let picked = pick == Some(i);
            let line = Line::from(vec![
                span(if picked { "› " } else { "  " }, s.red),
                span(format!(" {choice} "), if picked { s.sel } else { s.base }),
            ]);
            let mut said = Said::new(span("│", s.dim), line);
            said.picked = picked;
            out.push(said);
        }
        out.push(Said::new(span("│", s.dim), ""));
        out
    }
}

/// The lines of the card that was agreed to. Who it is for shows only when it was said.
fn card(g: &Genesis, w: usize, s: Sty) -> Vec<Said> {
    let mut out = Vec::new();
    for l in CARD {
        let (text, style) = match line(g, l) {
            Some(text) => (text, s.bold),
            None if l == theseus_genesis::Line::Who => continue,
            None => (UNDECIDED, s.dim),
        };
        for (i, part) in wrap(text, w.saturating_sub(16)).into_iter().enumerate() {
            let name = if i == 0 { label(l) } else { "" };
            out.push(Said::new(
                span("│", s.dim),
                Line::from(vec![span(cell(name, 16), s.dim), span(part, style)]),
            ));
        }
    }
    out
}
