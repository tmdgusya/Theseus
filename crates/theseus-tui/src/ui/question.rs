//! Drawing a crew's question: its card in the conversation, the card of words that came back,
//! how a question was answered, and its choices on the Deck.

use super::chat::Said;
use super::*;
use crate::acts::State;
use crate::app::Choice;
use crate::talk::What;

impl Tui {
    /// A question that waits: what is asked, the work that waits for it, and what can be picked.
    pub(super) fn question(&self, out: &mut Vec<Said>, p: &reader::Petition, w: usize, s: Sty) {
        let work = self.snap.work_of(p.id);
        let known: Vec<String> = work
            .map(|t| self.lang.ask.waits_for_answer(&t.title))
            .into_iter()
            .collect();
        let choices = self.question_choices(p.id);
        self.written(
            out,
            span("⚑", s.red),
            p.question.is(self.lang),
            s.bold,
            w,
            s,
        );
        self.under_head(out, &known, &choices, w, s);
        out.push(super::chat::bare(s));
    }

    /// The words that came back: `Answer “8”?`, and what they would answer.
    pub(super) fn held_card(&self, out: &mut Vec<Said>, w: usize, s: Sty) {
        let Some(h) = &self.held else {
            return;
        };
        let waits = self.snap.waits(h.petition);
        let head = if waits && self.snap.options(h.petition) == theseus_ledger::VERDICTS {
            self.lang.ask.yes_or_no(&h.words)
        } else if waits {
            self.lang.ask.answer_this(&h.words)
        } else {
            self.lang.ask.not_sent(&h.words)
        };
        let options = self.snap.options(h.petition);
        let named = options
            .iter()
            .any(|o| crate::questions::plain(o) == crate::questions::plain(&h.words));
        let question = self
            .snap
            .petition(h.petition)
            .map_or("", |p| p.question.is(self.lang));
        let question = md::flat(question);
        let about = if waits {
            self.lang.ask.until_you_pick(&question)
        } else {
            self.lang.ask.answered_already(&question)
        };
        let about = fit(&about, w);
        let mut lines = vec![about];
        if waits && !options.is_empty() && !named {
            lines.push(self.lang.ask.none_of_its.into());
        }
        let choices = self.held_choices();
        self.card(out, span("◇", s.red), &head, &lines, &choices, w, s);
        out.push(super::chat::bare(s));
    }

    /// A message whose model takes no pictures, and the ways on.
    pub(super) fn unseen_card(&self, out: &mut Vec<Said>, w: usize, s: Sty) {
        let Some((words, why)) = self.unseen() else {
            return;
        };
        let choices = self.unseen_choices();
        self.card(out, span("◇", s.red), &words, &[why], &choices, w, s);
        out.push(super::chat::bare(s));
    }

    /// Questions answered between the line `from` of the conversation and `before`, as the ledger
    /// has them. Those answered on this screen show beside it already.
    pub(super) fn answers_told(
        &self,
        out: &mut Vec<Said>,
        from: i64,
        before: i64,
        w: usize,
        s: Sty,
    ) {
        let answered = &self.snap.answered;
        let begins = answered.partition_point(|(after, _)| *after < from);
        for (_, p) in answered[begins..]
            .iter()
            .take_while(|(after, _)| *after < before)
        {
            let Some(p) = self
                .snap
                .petition(*p)
                .filter(|p| !self.given.contains(&p.id))
            else {
                continue;
            };
            let Some(answer) = &p.answer else {
                continue;
            };
            // a card that offered to send it says so itself
            let on_card = format!("/answer {} ", p.id);
            let sent = self.snap.talk.lines.iter().any(|l| {
                matches!(&l.what, What::Said { acts, .. } if acts.iter().any(|a| {
                    matches!(&a.state, State::Chosen(n, Some(Ok(_)))
                        if a.options.get(*n).is_some_and(|o| o.line.starts_with(&on_card)))
                }))
            });
            if sent {
                continue;
            }
            self.written(
                out,
                span("│", s.dim),
                p.question.is(self.lang),
                s.base,
                w,
                s,
            );
            out.push(super::chat::bare(s));
            let answer = self.snap.answered_as(p.id, answer);
            self.block(out, span("●", s.base), answer.is(self.lang), s.bold, w, s);
            out.push(super::chat::bare(s));
        }
    }

    /// The choices under the Deck's cursor, broken into rows that fit `w` columns.
    pub(super) fn deck_choice_rows(
        &self,
        choices: Vec<(Choice, String)>,
        w: usize,
        s: Sty,
    ) -> Vec<Line<'static>> {
        let (picks, words): (Vec<Choice>, Vec<String>) = choices.into_iter().unzip();
        rows_of(&words, w.saturating_sub(2), 1)
            .into_iter()
            .map(|row| {
                let mut line = vec![span("  ", s.base)];
                for i in row {
                    let style = if Some(picks[i]) == self.answer {
                        self.cursor(s)
                    } else {
                        s.button
                    };
                    let word = format!(" {} ", fit(&words[i], w.saturating_sub(4)));
                    line.extend([span(word, style), span(" ", s.base)]);
                }
                Line::from(line)
            })
            .collect()
    }
}

/// Which of `words` share a row of `w` columns, each with a space on both sides and `gap`
/// columns to the next.
pub(super) fn rows_of(words: &[String], w: usize, gap: usize) -> Vec<Vec<usize>> {
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut used = 0;
    for (i, word) in words.iter().enumerate() {
        let need = width(word) + 2;
        match rows.last_mut() {
            Some(row) if used + gap + need <= w => {
                row.push(i);
                used += gap + need;
            }
            _ => {
                rows.push(vec![i]);
                used = need;
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_break_into_rows_and_none_is_lost() {
        let words: Vec<String> = ["8", "9", "Something else…", "Talk it over"]
            .map(str::to_owned)
            .into();
        assert_eq!(rows_of(&words, 80, 2), [vec![0, 1, 2, 3]]);
        assert_eq!(rows_of(&words, 28, 2), [vec![0, 1, 2], vec![3]]);
        assert_eq!(rows_of(&words, 3, 2).concat(), [0, 1, 2, 3]);
    }
}
