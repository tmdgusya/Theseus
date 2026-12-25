//! A yes or no that a program reads. Which of the two it is, is never read out of what somebody
//! wrote: a friendly "yes, please" in any language would be taken for a no. The answer is one of
//! [`VERDICTS`], and words may only go along with it: `reject: not this week`.

use crate::{Petition, Verdict};

/// The answers such a question offers. Only the first lets the thing happen.
pub const VERDICTS: [&str; 2] = ["approve", "reject"];

impl Verdict {
    /// The verdict `answer` begins with, and the words that go along with it. `None`: it is
    /// neither, whatever it may mean.
    pub fn said(answer: &str) -> Option<(Verdict, Option<&str>)> {
        let (head, words) = match answer.split_once([':', '\u{ff1a}']) {
            Some((head, words)) => (head, Some(words.trim()).filter(|w| !w.is_empty())),
            None => (answer, None),
        };
        let verdict = match head.trim().to_ascii_lowercase().as_str() {
            "approve" => Verdict::Approved,
            "reject" => Verdict::Rejected,
            _ => return None,
        };
        Some((verdict, words))
    }

    /// The word a question takes for it.
    pub fn word(self) -> &'static str {
        match self {
            Verdict::Approved => VERDICTS[0],
            Verdict::Rejected => VERDICTS[1],
        }
    }

    /// The answer that says it, with `words` along.
    pub fn with(self, words: Option<&str>) -> String {
        match words {
            Some(words) => format!("{}: {words}", self.word()),
            None => self.word().to_owned(),
        }
    }
}

impl Petition {
    /// It is a yes or no that a program reads.
    pub fn asks_verdict(&self) -> bool {
        self.options == VERDICTS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_word_itself_is_a_verdict() {
        assert_eq!(Verdict::said(" Approve "), Some((Verdict::Approved, None)));
        assert_eq!(
            Verdict::said("reject\u{ff1a}다음 주에"),
            Some((Verdict::Rejected, Some("다음 주에")))
        );
        assert_eq!(Verdict::said("reject: "), Some((Verdict::Rejected, None)));
        for unclear in [
            "네 좋아요",
            "yes",
            "approve it",
            "I approve",
            "no: approve",
            "",
        ] {
            assert_eq!(Verdict::said(unclear), None, "{unclear}");
        }
        let said = Verdict::Approved.with(Some("but blue: dark"));
        let again = Some((Verdict::Approved, Some("but blue: dark")));
        assert_eq!(Verdict::said(&said), again);
    }
}
