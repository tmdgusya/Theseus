//! Whether words are the sovereign's own. What a script quotes is looked up in what they said:
//! spaces, case and punctuation aside, it has to stand there word for word.

use theseus_ledger::{MessageId, Spoken};

/// Words found in a message, as the sovereign typed them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    pub message: MessageId,
    /// What was quoted, out to the ends of its first and last word.
    pub words: String,
    /// The whole sentence it stands in.
    pub sentence: String,
}

/// Where the sovereign said `said`; the latest message with it, for what they said last holds.
pub fn find(spoken: &[Spoken], said: &str) -> Option<Quote> {
    let wanted: String = letters(said).map(|(_, c)| c).collect();
    if wanted.is_empty() {
        return None;
    }
    spoken.iter().rev().find_map(|m| {
        let (from, to) = place(&m.text, &wanted)?;
        let sentence = sentence(&m.text, from, to);
        Some(Quote {
            message: m.message,
            words: line(&m.text[from..to]),
            sentence: line(sentence),
        })
    })
}

/// Whether `words` stand in `text`, spaces, case and punctuation aside.
pub fn stands_in(text: &str, words: &str) -> bool {
    let wanted: String = letters(words).map(|(_, c)| c).collect();
    let all: String = letters(text).map(|(_, c)| c).collect();
    !wanted.is_empty() && all.contains(&wanted)
}

/// Whether both say the same in the same words.
pub fn same(a: &str, b: &str) -> bool {
    letters(a).map(|(_, c)| c).eq(letters(b).map(|(_, c)| c))
}

/// The letters and digits of `text`, in lower case, each with the place of the one it is from.
fn letters(text: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    text.char_indices()
        .filter(|(_, c)| c.is_alphanumeric())
        .flat_map(|(at, c)| c.to_lowercase().map(move |l| (at, l)))
}

/// Where `wanted`, which is letters alone, stands in `text`, out to whole words.
fn place(text: &str, wanted: &str) -> Option<(usize, usize)> {
    let (mut all, mut at) = (String::new(), Vec::new());
    for (from, c) in letters(text) {
        at.resize(all.len() + c.len_utf8(), from);
        all.push(c);
    }
    let start = all.find(wanted)?;
    let (first, last) = (at[start], at[start + wanted.len() - 1]);
    let from = text[..first]
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8());
    let to = text[last..]
        .find(char::is_whitespace)
        .map_or(text.len(), |n| last + n);
    Some((from, to))
}

/// The sentence, or the sentences, around `from..to`. A line break ends one, and so does a stop
/// with a space after it.
fn sentence(text: &str, from: usize, to: usize) -> &str {
    let ends = |i: usize, c: char| {
        let after = text[i + c.len_utf8()..].chars().next();
        c == '\n'
            // the full stop, ! and ? of Chinese and Japanese, which no space follows
            || matches!(u32::from(c), 0x3002 | 0xff01 | 0xff1f)
            || (".!?".contains(c) && after.is_none_or(char::is_whitespace))
    };
    let start = text[..from]
        .char_indices()
        .rev()
        .find(|&(i, c)| ends(i, c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    // The last word may have the stop in it already.
    let last = text[..to].char_indices().next_back().map_or(0, |(i, _)| i);
    let end = text[last..]
        .char_indices()
        .map(|(i, c)| (last + i, c))
        .find(|&(i, c)| ends(i, c))
        .map_or(text.len(), |(i, c)| i + c.len_utf8());
    &text[start..end]
}

/// On one line.
fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(texts: &[&str]) -> Vec<Spoken> {
        let message = |(n, text): (usize, &&str)| Spoken {
            message: MessageId(n as i64 + 1),
            text: (*text).to_owned(),
        };
        texts.iter().enumerate().map(message).collect()
    }

    fn words(texts: &[&str], quoted: &str) -> Option<(i64, String)> {
        find(&said(texts), quoted).map(|q| (q.message.0, q.words))
    }

    #[test]
    fn a_quote_is_found_as_it_was_typed() {
        let talk = [
            "hi",
            "Ok do it again, but use the  median\ninsted of average. And DON'T push!",
        ];
        assert_eq!(
            words(&talk, "use the median insted of average"),
            Some((2, "use the median insted of average.".into()))
        );
        assert_eq!(words(&talk, "dont push"), Some((2, "DON'T push!".into())));
        assert_eq!(words(&talk, "use the median instead of average"), None);
        assert_eq!(words(&talk, "push it"), None);
        assert_eq!(words(&talk, "…"), None);
    }

    #[test]
    fn a_quote_is_whole_words_in_every_script() {
        let talk = ["평균 말고 중앙값으로 해줘", "sum of 1.5 is fine"];
        assert_eq!(words(&talk, "중앙값"), Some((1, "중앙값으로".into())));
        assert_eq!(words(&talk, "1.5"), Some((2, "1.5".into())));
        assert_eq!(words(&["İstanbul'da kal"], "istanbul'da KAL"), None);
        assert_eq!(
            words(&["İstanbul'da kal"], "İSTANBUL'DA kal"),
            Some((1, "İstanbul'da kal".into()))
        );
    }

    #[test]
    fn the_last_time_it_was_said_counts() {
        assert_eq!(
            words(&["ask me first", "yes, ask me first"], "ask me first")
                .unwrap()
                .0,
            2
        );
    }

    #[test]
    fn the_sentence_shows_what_a_quote_leaves_out() {
        let sentence = |text: &str, q: &str| find(&said(&[text]), q).unwrap().sentence;
        assert_eq!(
            sentence("Fine. Never push to main. Thanks", "push to main"),
            "Never push to main."
        );
        assert_eq!(
            sentence("절대 푸시하지 마\n고마워", "푸시하지"),
            "절대 푸시하지 마"
        );
        assert_eq!(
            sentence("use v1.5 of it, not 2", "v1.5"),
            "use v1.5 of it, not 2"
        );
        assert_eq!(sentence("no. yes", "yes"), "yes");
        assert_eq!(sentence("One. Two. Three.", "one two"), "One. Two.");
    }
}
