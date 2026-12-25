//! Whether words are the sovereign's own. What a script quotes is looked up in what they said. It
//! has to stand there word for word, spaces, case and punctuation aside, or with a small slip of
//! spelling in a longer word. What counts either way is how they typed it, never how it was quoted.
//!
//! When in doubt it is no quote: [`nearest`] says what they did say, and the next try gets it right.

use std::collections::HashSet;

use theseus_ledger::{MessageId, Spoken};

/// Words found in a message, as the sovereign typed them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    pub message: MessageId,
    /// What was quoted, out to the ends of its first and last word.
    pub words: String,
    /// The whole sentence it stands in.
    pub sentence: String,
    /// What of that sentence they pasted, the longest piece of it.
    pub pasted: Option<String>,
}

/// Where the sovereign said `said`; the latest message with it, for what they said last holds. Words
/// that only nearly match count when a single passage of theirs does.
pub fn find(spoken: &[Spoken], said: &str) -> Option<Quote> {
    let quote = |m: &Spoken, (from, to): (usize, usize)| {
        let sentence = sentence(&m.text, from, to);
        Quote {
            message: m.message,
            words: line(&m.text[from..to]),
            sentence: line(sentence),
            pasted: pasted(m, sentence),
        }
    };
    let exact = |m: &Spoken| place(&m.text, said).map(|at| quote(m, at));
    if let Some(found) = spoken.iter().rev().find_map(exact) {
        return Some(found);
    }
    let wanted = words(said);
    if wanted.is_empty() {
        return None;
    }
    let typed: HashSet<String> = spoken
        .iter()
        .flat_map(|m| words(&m.text))
        .map(|w| w.letters)
        .collect();
    let near: Vec<Quote> = spoken
        .iter()
        .rev()
        .flat_map(|m| {
            let found = nearly(&m.text, said, &wanted, &typed);
            found.into_iter().map(move |at| quote(m, at))
        })
        .collect();
    let first = near.first()?.clone();
    let letters = |q: &Quote| all_letters(&q.words);
    let one = near.iter().all(|q| letters(q) == letters(&first));
    one.then_some(first)
}

/// The sentence of the sovereign's that has the most of `said` in it, to be quoted instead.
pub fn nearest(spoken: &[Spoken], said: &str) -> Option<String> {
    /// The longest sentence told in full, in characters.
    const LONGEST: usize = 300;
    let pairs = |text: &str| -> HashSet<(char, char)> {
        let all: Vec<char> = all_letters(text).chars().collect();
        all.windows(2).map(|p| (p[0], p[1])).collect()
    };
    let wanted = pairs(said);
    let mut best: Option<(usize, &str)> = None;
    for m in spoken.iter().rev() {
        let mut from = 0;
        while from < m.text.len() {
            let one = sentence(&m.text, from, from);
            from += one.len().max(1);
            let shared = pairs(one).intersection(&wanted).count();
            // a third of it, or it only happens to share some letters
            if shared * 3 >= wanted.len().max(1) && best.is_none_or(|(most, _)| shared > most) {
                best = Some((shared, one));
            }
        }
    }
    let one = line(best?.1);
    Some(match one.char_indices().nth(LONGEST) {
        Some((cut, _)) => format!("{}…", &one[..cut]),
        None => one,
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

fn all_letters(text: &str) -> String {
    letters(text).map(|(_, c)| c).collect()
}

/// Where `said` stands in `text`, spaces, case and punctuation aside, out to whole words.
fn place(text: &str, said: &str) -> Option<(usize, usize)> {
    let wanted = all_letters(said);
    if wanted.is_empty() {
        return None;
    }
    let (mut all, mut at) = (String::new(), Vec::new());
    for (from, c) in letters(text) {
        at.resize(all.len() + c.len_utf8(), from);
        all.push(c);
    }
    let numbers_said = numbers(said, 0, said.len());
    let (start, last) = all
        .match_indices(&wanted)
        .map(|(i, _)| (at[i], at[i + wanted.len() - 1]))
        .find(|&(start, last)| {
            let end = after(text, last);
            begins(text, start) && stops(text, end) && numbers(text, start, end) == numbers_said
        })?;
    let from = text[..start]
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8());
    let to = text[last..]
        .find(char::is_whitespace)
        .map_or(text.len(), |n| last + n);
    Some((from, to))
}

/// The end of the character at `at`.
fn after(text: &str, at: usize) -> usize {
    at + text[at..].chars().next().map_or(0, char::len_utf8)
}

/// Particles that only say what a Korean noun does in its sentence. Those that change what is asked
/// (only, also, until, every, than) are not among them, and no ending of a verb is.
const PARTICLES: [&str; 18] = [
    "을", "를", "이", "가", "은", "는", "의", "에", "에서", "로", "으로", "와", "과", "랑", "이랑",
    "하고", "에게", "한테",
];

/// Whether a word begins at `at`: "ever" is not in "never", nor "empty" in "non-empty".
fn begins(text: &str, at: usize) -> bool {
    let here = text[at..].chars().next();
    let mut before = text[..at].chars().rev();
    match before.next() {
        Some(c) if c.is_alphanumeric() => unspaced(c) || here.is_some_and(unspaced),
        Some(c) => !joins(before.next(), c, here),
        None => true,
    }
}

/// Whether a word ends at `at`, or only a Korean particle is left of it.
fn stops(text: &str, at: usize) -> bool {
    let here = text[..at].chars().next_back();
    let mut next = text[at..].chars();
    match next.next() {
        Some(c) if c.is_alphanumeric() => {
            let rest = &text[at..];
            let rest = &rest[..rest
                .find(|c: char| !c.is_alphanumeric())
                .unwrap_or(rest.len())];
            unspaced(c)
                || here.is_some_and(unspaced)
                || (here.is_some_and(char::is_alphabetic) && PARTICLES.contains(&rest))
        }
        Some(c) => !joins(here, c, next.next()),
        None => true,
    }
}

/// Whether `mark` makes one word of what stands around it: `can't`, `non-empty`, `config.toml`, 1/2.
fn joins(before: Option<char>, mark: char, after: Option<char>) -> bool {
    let (Some(before), Some(after)) = (before, after) else {
        return false;
    };
    let both = |is: fn(char) -> bool| is(before) && is(after);
    both(char::is_numeric) && !mark.is_whitespace()
        || both(char::is_alphanumeric) && ("'-_.".contains(mark) || u32::from(mark) == CURLY)
}

/// The curly apostrophe. It and the signs of money are looked for by number: they are never printed
/// from here, so no font has to have them.
const CURLY: u32 = 0x2019;

/// Signs of money besides the dollar's.
fn money(c: char) -> bool {
    matches!(u32::from(c), 0xa2..=0xa5 | 0x20a0..=0x20cf)
}

/// Scripts written without spaces between words. The passage goes out to the next space there.
fn unspaced(c: char) -> bool {
    matches!(u32::from(c), 0x0e00..=0x0eff | 0x1000..=0x109f | 0x1780..=0x17ff
        | 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0x20000..=0x3ffff)
}

/// The numbers that begin in `from..to`, with their signs, points and units: 1.5 is not 15, nor $2 2%.
fn numbers(text: &str, from: usize, to: usize) -> Vec<&str> {
    let (mut found, mut at) = (Vec::new(), from);
    while let Some(n) = text[at..to].find(char::is_numeric) {
        let digit = at + n;
        let sign = |c: char| "-+$<>=~^#.".contains(c) || money(c);
        let start = text[..digit].trim_end_matches(sign).len();
        let mut end = digit;
        while let Some(c) = text[end..].chars().next() {
            let next = text[after(text, end)..].chars().next();
            let more = c.is_numeric()
                || c == '%'
                || !c.is_whitespace() && !c.is_alphabetic() && next.is_some_and(char::is_numeric);
            if !more {
                break;
            }
            end += c.len_utf8();
        }
        found.push(&text[start..end]);
        at = end;
        if at >= to {
            break;
        }
    }
    found
}

/// A word between spaces.
struct Word {
    from: usize,
    to: usize,
    letters: String,
}

fn words(text: &str) -> Vec<Word> {
    let word = |part: &str| {
        let from = part.as_ptr() as usize - text.as_ptr() as usize;
        Word {
            from,
            to: from + part.len(),
            letters: all_letters(part),
        }
    };
    let all = text.split_whitespace().map(word);
    all.filter(|w| !w.letters.is_empty()).collect()
}

/// Where in `text` the words `wanted` of `said` stand with a small slip in one or more. No word of
/// theirs is passed over, and at least half of the words are the same.
fn nearly(text: &str, said: &str, wanted: &[Word], typed: &HashSet<String>) -> Vec<(usize, usize)> {
    let theirs = words(text);
    let numbers_said = numbers(said, 0, said.len());
    let mut found = Vec::new();
    for start in 0..theirs.len() {
        if let Some((end, slips)) = along(wanted, &theirs[start..], typed)
            && slips * 2 <= wanted.len()
        {
            let (from, to) = (theirs[start].from, theirs[start + end - 1].to);
            if numbers(text, from, to) == numbers_said {
                found.push((from, to));
            }
        }
    }
    found
}

/// How many of `theirs` the words `wanted` take up, one after the other, and how many slipped.
fn along(wanted: &[Word], theirs: &[Word], typed: &HashSet<String>) -> Option<(usize, usize)> {
    let Some((w, rest)) = wanted.split_first() else {
        return Some((0, 0));
    };
    let (t, more) = theirs.split_first()?;
    let on = |rest: &[Word], more: &[Word], took: usize, slips: usize| {
        along(rest, more, typed).map(|(n, s)| (n + took, s + slips))
    };
    // a space more, or one less
    if let Some((second, more)) = more.split_first()
        && w.letters == format!("{}{}", t.letters, second.letters)
    {
        return on(rest, more, 2, 0);
    }
    if let Some((second, rest)) = rest.split_first()
        && t.letters == format!("{}{}", w.letters, second.letters)
    {
        return on(rest, more, 1, 0);
    }
    let particle = |left: &str| rest.is_empty() && PARTICLES.contains(&left);
    let ends_in_a_letter = w.letters.ends_with(char::is_alphabetic);
    let left = t.letters.strip_prefix(&w.letters);
    if w.letters == t.letters || left.is_some_and(|l| ends_in_a_letter && particle(l)) {
        return on(rest, more, 1, 0);
    }
    // a word they typed that way elsewhere is another word, not a better spelling of this one
    if !typed.contains(&w.letters) && slipped(&w.letters, &t.letters) {
        return on(rest, more, 1, 1);
    }
    None
}

/// Words that turn a sentence round, and are never a slip of another. Shorter ones are not needed:
/// only longer words may slip.
const TURNS: [&str; 17] = [
    "cannot", "without", "except", "unless", "before", "always", "nothing", "nobody", "minimum",
    "maximum", "doesnt", "neednt", "mustnt", "shouldnt", "wouldnt", "couldnt", "thorough",
];

/// Whether two spellings are of one word: the same but for a vowel left out, two letters the wrong
/// way round, a wrong vowel or a letter that is not doubled, or two of these in a long word. The
/// longer the word, the less likely that another one is as near. Korean and other scripts carry
/// too much in one letter for this.
fn slipped(a: &str, b: &str) -> bool {
    let plain = |w: &str| w.bytes().all(|c| c.is_ascii_lowercase()) && !TURNS.contains(&w);
    let (a_, b_) = (a.as_bytes(), b.as_bytes());
    let shorter = a.len().min(b.len());
    plain(a)
        && plain(b)
        && shorter >= 6
        && (a_[0], a_[a.len() - 1]) == (b_[0], b_[b.len() - 1])
        && mends(a_, b_, (0, 0), shorter, if shorter >= 9 { 2 } else { 1 })
}

/// Whether `a` from `i` on becomes `b` from `j` on with at most `left` slips.
fn mends(a: &[u8], b: &[u8], (i, j): (usize, usize), shorter: usize, left: usize) -> bool {
    let (x, y) = (a.get(i), b.get(j));
    if x.is_none() && y.is_none() {
        return true;
    }
    let on = |i, j, left| mends(a, b, (i, j), shorter, left);
    if x == y && x.is_some() && on(i + 1, j + 1, left) {
        return true;
    }
    if left == 0 {
        return false;
    }
    let vowel = |c: Option<&u8>| c.is_some_and(|c| b"aeiou".contains(c));
    // one letter more in `w` at `k`
    let extra = |w: &[u8], k: usize| {
        vowel(w.get(k)) || shorter >= 8 && k > 0 && k < w.len() && w[k] == w[k - 1]
    };
    let swapped =
        shorter >= 7 && x.is_some() && y.is_some() && x == b.get(j + 1) && y == a.get(i + 1);
    swapped && on(i + 2, j + 2, left - 1)
        || extra(a, i) && on(i + 1, j, left - 1)
        || extra(b, j) && on(i, j + 1, left - 1)
        || shorter >= 8 && vowel(x) && vowel(y) && on(i + 1, j + 1, left - 1)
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

/// What of `sentence`, a part of `m`, was pasted: the longest piece.
fn pasted(m: &Spoken, sentence: &str) -> Option<String> {
    let start = sentence.as_ptr() as usize - m.text.as_ptr() as usize;
    let end = start + sentence.len();
    let within = |piece: &String| {
        let places = m.text.match_indices(piece.as_str());
        let cut = |(at, _): (usize, &str)| (at.max(start), end.min(at + piece.len()));
        let cuts = places.map(cut).filter(|(from, to)| from < to);
        cuts.map(|(from, to)| line(&m.text[from..to])).max()
    };
    let pieces = m.pasted.iter().filter_map(within);
    pieces
        .filter(|p| !p.is_empty())
        .max_by_key(|p| p.chars().count())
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
            pasted: Vec::new(),
        };
        texts.iter().enumerate().map(message).collect()
    }

    fn quoted(texts: &[&str], words: &str) -> Option<(i64, String)> {
        find(&said(texts), words).map(|q| (q.message.0, q.words))
    }

    #[test]
    fn a_quote_is_found_as_it_was_typed() {
        let talk = [
            "hi",
            "Ok do it again, but use the  median\ninsted of average. And DON'T push!",
        ];
        assert_eq!(
            quoted(&talk, "use the median insted of average"),
            Some((2, "use the median insted of average.".into()))
        );
        assert_eq!(quoted(&talk, "dont push"), Some((2, "DON'T push!".into())));
        assert_eq!(quoted(&talk, "push it"), None);
        assert_eq!(quoted(&talk, "…"), None);
    }

    #[test]
    fn a_quote_is_whole_words_in_every_script() {
        let talk = ["평균 말고 중앙값으로 해줘", "sum of 1.5 is fine"];
        assert_eq!(quoted(&talk, "중앙값"), Some((1, "중앙값으로".into())));
        assert_eq!(quoted(&talk, "1.5"), Some((2, "1.5".into())));
        assert_eq!(quoted(&["İstanbul'da kal"], "istanbul'da KAL"), None);
        assert_eq!(
            quoted(&["İstanbul'da kal"], "İSTANBUL'DA kal"),
            Some((1, "İstanbul'da kal".into()))
        );
    }

    #[test]
    fn the_last_time_it_was_said_counts() {
        assert_eq!(
            quoted(&["ask me first", "yes, ask me first"], "ask me first")
                .unwrap()
                .0,
            2
        );
    }

    #[test]
    fn a_quote_tells_what_of_its_sentence_was_pasted() {
        let mut one = said(&["Hi. From now on run cargo fmt first. Bye"]);
        one[0].pasted = vec!["cargo fmt".into(), "Bye".into()];
        let pasted = |s: &[Spoken], q| find(s, q).unwrap().pasted;
        assert_eq!(pasted(&one, "run cargo").as_deref(), Some("cargo fmt"));
        assert_eq!(pasted(&one, "hi"), None);
        // of a paste that goes on beyond the sentence, what is in it
        one[0].pasted = vec!["first. Bye".into()];
        assert_eq!(pasted(&one, "from now on").as_deref(), Some("first."));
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

    #[test]
    fn a_small_slip_counts_as_they_typed_it() {
        let talk = [
            "ok do it again but use the median insted of average",
            "commited work is seperate, definately. Take the pears from apples .csv",
            "평균 insted of 중앙값으로 해줘",
        ];
        for (words, theirs) in [
            (
                "Use the median instead of average",
                "use the median insted of average",
            ),
            ("committed work is separate", "commited work is seperate,"),
            (
                "work is separate, definitely",
                "work is seperate, definately.",
            ),
            // a space, and a slip beside it
            (
                "definitely take the pears from apples.csv",
                "definately. Take the pears from apples .csv",
            ),
            ("평균 instead of 중앙값", "평균 insted of 중앙값으로"),
        ] {
            assert_eq!(
                quoted(&talk, words).map(|q| q.1).as_deref(),
                Some(theirs),
                "{words}"
            );
        }
    }

    #[test]
    fn a_word_that_carries_the_meaning_never_slips_through() {
        for (theirs, words) in [
            ("ever push to main", "never push to main"),
            ("never push to main", "ever push to main"),
            ("do not push to main", "do now push to main"),
            ("you cant push it", "you can push it"),
            ("you can't push it", "you can push it"),
            ("you can push it", "you can't push it"),
            ("dont push it", "do push it"),
            ("keep the non-empty ones", "empty ones"),
            ("it works without cache", "it works with cache"),
            ("spend 2 dollars a day", "spend 20 dollars a day"),
            ("spend 20 dollars a day", "spend 2 dollars a day"),
            ("spend 1.5 dollars a day", "spend 15 dollars a day"),
            ("stay under -5 degrees", "stay under 5 degrees"),
            ("at most \u{20ac}2 a day", "at most $2 a day"),
            ("you can\u{2019}t push it", "you can push it"),
            ("wait 10 minutes", "wait 1 0 minutes"),
            ("show the minimum price", "show the maximum price"),
            ("include the blank days", "exclude the blank days"),
            ("increase the font size", "decrease the font size"),
            ("import the prices", "export the prices"),
            ("run it on monday morning", "run it on sunday morning"),
            ("unused files can go", "used files can go"),
            ("show the posted prices", "show the pasted prices"),
            ("커밋 안 해도 돼", "커밋 못 해도 돼"),
            ("커밋하지 마", "커밋해"),
            ("커밋해", "커밋하지 마"),
            ("커밋해도 안 돼", "커밋해"),
            ("미안해", "안해"),
            ("파일이 있으면 지워", "파일이 없으면 지워"),
            ("중앙값만 보여줘", "중앙값"),
            ("1만 원까지", "1"),
        ] {
            assert_eq!(quoted(&[theirs], words), None, "{words:?} in {theirs:?}");
        }
    }

    #[test]
    fn a_slip_counts_only_when_one_passage_can_be_meant() {
        let quote = "use the median instead of average";
        let once = "use the median insted of average";
        assert_eq!(quoted(&[once, "ok", once], quote).unwrap().0, 3);
        let other = "use the median instaead of average";
        assert_eq!(quoted(&[once, other], quote), None);
        // they know the other word, so they meant this one
        assert_eq!(quoted(&[once, "tea instead"], quote), None);
        // most of it has to be theirs as it stands
        assert_eq!(quoted(&["insted"], "instead"), None);
    }

    #[test]
    fn the_nearest_sentence_is_told() {
        let talk = said(&[
            "hi there",
            "Use the median. Never push to main! 커밋하지 마",
            "thanks",
        ]);
        let near = |words| nearest(&talk, words);
        assert_eq!(
            near("always push to main").as_deref(),
            Some("Never push to main!")
        );
        assert_eq!(near("커밋해").as_deref(), Some("커밋하지 마"));
        assert_eq!(near("커밋하지마요").as_deref(), Some("커밋하지 마"));
        assert_eq!(near("qqq zzz"), None);
        let long = said(&[&"push ".repeat(100)]);
        assert_eq!(nearest(&long, "push it").unwrap().chars().count(), 301);
    }
}
