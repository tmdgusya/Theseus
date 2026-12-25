//! Drawing a crew's question: its card in the conversation, the card of words that came back,
//! how a question was answered, and its choices on the Deck.

use super::chat::Said;
use super::*;

impl Tui {
    /// A question that waits: what is asked, the work that waits for it, and what can be picked.
    pub(super) fn question(&self, out: &mut Vec<Said>, p: &reader::Petition, w: usize, s: Sty) {
        super::chat::block(out, span("⚑", s.red), &p.question, s.bold, w, s);
        if let Some(t) = self.snap.work_of(p.id) {
            let line = format!("“{}” waits for your answer", t.title);
            super::chat::block(out, span("│", s.dim), &line, s.dim, w, s);
        }
        out.extend(self.choice_rows(&self.question_choices(p.id), w, s));
        out.push(super::chat::bare(s));
    }

    /// The words that came back: `Answer “8”?`, and what they would answer.
    pub(super) fn held_card(&self, out: &mut Vec<Said>, w: usize, s: Sty) {
        let Some(h) = &self.held else {
            return;
        };
        let waits = self.snap.waits(h.petition);
        let head = if waits {
            format!("Answer “{}”?", h.words)
        } else {
            format!("“{}” was not sent", h.words)
        };
        super::chat::block(out, span("◇", s.red), &head, s.bold, w, s);
        let question = self
            .snap
            .petition(h.petition)
            .map_or("", |p| p.question.as_str());
        let about = if waits {
            "Nothing is sent until you pick. The question: "
        } else {
            "This question has its answer: "
        };
        let about = fit(&format!("{about}{question}"), w);
        out.push(Said::new(span("│", s.dim), span(about, s.dim)));
        out.extend(self.choice_rows(&self.held_choices(), w, s));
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
        for p in &self.snap.petitions {
            let after = self.snap.asked.get(&p.id).and_then(|a| a.after);
            let (Some(answer), Some(after)) = (&p.answer, after) else {
                continue;
            };
            if after < from || after >= before || self.given.contains(&p.id) {
                continue;
            }
            super::chat::block(out, span("│", s.dim), &p.question, s.base, w, s);
            super::chat::block(out, span("●", s.base), answer, s.bold, w, s);
            out.push(super::chat::bare(s));
        }
    }

    /// The choices under the Deck's cursor, broken into rows that fit `w` columns.
    pub(super) fn deck_choice_rows(&self, p: PetitionId, w: usize, s: Sty) -> Vec<Line<'static>> {
        let choices = self.deck_choices(p);
        let words: Vec<String> = choices.into_iter().map(|(_, word)| word).collect();
        rows_of(&words, w.saturating_sub(2), 0)
            .into_iter()
            .map(|row| {
                let mut line = vec![span("  ", s.base)];
                for i in row {
                    let style = if i == self.answer {
                        self.cursor(s)
                    } else {
                        s.dim
                    };
                    line.push(span(
                        format!(" {} ", fit(&words[i], w.saturating_sub(4))),
                        style,
                    ));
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
