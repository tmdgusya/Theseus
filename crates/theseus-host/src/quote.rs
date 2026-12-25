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
    /// The whole sentence it stands in, or the whole list ([`sentences`]). This is what goes on a
    /// card and to a crew: what was quoted may leave out the "never" before it, or the "not" after.
    pub sentence: String,
    /// What of that sentence they pasted, the longest piece of it.
    pub pasted: Option<String>,
    /// Where that sentence is in the message.
    pub at: (usize, usize),
}

/// Where the sovereign said `said`; the latest message with it, for what they said last holds. Words
/// that only nearly match count when a single passage of theirs does. Words they said more than once
/// in a message stand in every sentence from the first to the last of these.
pub fn find(spoken: &[Spoken], said: &str) -> Option<Quote> {
    let quote = |m: &Spoken, places: &[(usize, usize)]| {
        let (&(from, to), &(_, end)) = (places.first()?, places.last()?);
        let at = sentence(&m.text, from, end);
        Some(Quote {
            message: m.message,
            words: line(&m.text[from..to]),
            sentence: line(&m.text[at.0..at.1]),
            pasted: pieces(m, at).max_by_key(|p| p.chars().count()),
            at,
        })
    };
    let exact = |m: &Spoken| quote(m, &places(&m.text, said));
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
    let near: Vec<(&Spoken, Vec<(usize, usize)>)> = spoken
        .iter()
        .rev()
        .map(|m| (m, nearly(&m.text, said, &wanted, &typed)))
        .filter(|(_, places)| !places.is_empty())
        .collect();
    let mut passages = near
        .iter()
        .flat_map(|(m, places)| places.iter().map(|&(from, to)| &m.text[from..to]))
        .map(all_letters);
    let one = passages.next()?;
    if passages.any(|other| other != one) {
        return None;
    }
    let (m, places) = near.first()?;
    quote(m, places)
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
        for (start, end) in sentences(&m.text) {
            let one = &m.text[start..end];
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
fn places(text: &str, said: &str) -> Vec<(usize, usize)> {
    let wanted = all_letters(said);
    if wanted.is_empty() {
        return Vec::new();
    }
    let (mut all, mut at) = (String::new(), Vec::new());
    for (from, c) in letters(text) {
        at.resize(all.len() + c.len_utf8(), from);
        all.push(c);
    }
    let numbers_said = numbers(said, 0, said.len());
    let whole = |start: usize, last: usize| {
        let from = text[..start]
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        let to = text[last..]
            .find(char::is_whitespace)
            .map_or(text.len(), |n| last + n);
        (from, to)
    };
    all.match_indices(&wanted)
        .map(|(i, _)| (at[i], at[i + wanted.len() - 1]))
        .filter(|&(start, last)| {
            let end = after(text, last);
            begins(text, start) && stops(text, end) && numbers(text, start, end) == numbers_said
        })
        .map(|(start, last)| whole(start, last))
        .collect()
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
    let (mut at, mut took, mut slips) = (0, 0, 0);
    while let Some(w) = wanted.get(at) {
        let t = theirs.get(took)?;
        let two = |one: &str, all: &[Word], n: usize, second: usize| {
            all.get(second)
                .is_some_and(|s| all[n].letters.len() + s.letters.len() == one.len())
                && one.starts_with(&all[n].letters)
                && one.ends_with(&all[second].letters)
        };
        let particle = |left: &str| at + 1 == wanted.len() && PARTICLES.contains(&left);
        let left = t.letters.strip_prefix(&w.letters);
        // a space more, or one less
        if two(&w.letters, theirs, took, took + 1) {
            (at, took) = (at + 1, took + 2);
        } else if two(&t.letters, wanted, at, at + 1) {
            (at, took) = (at + 2, took + 1);
        } else if w.letters == t.letters
            || left.is_some_and(|l| w.letters.ends_with(char::is_alphabetic) && particle(l))
        {
            (at, took) = (at + 1, took + 1);
        // a word they typed that way elsewhere is another word, not a better spelling of this one
        } else if !typed.contains(&w.letters) && slipped(&w.letters, &t.letters) {
            (at, took, slips) = (at + 1, took + 1, slips + 1);
        } else {
            return None;
        }
    }
    Some((took, slips))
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
    /// No word is longer; what is, is an address or a key, and has no slips.
    const LONGEST: usize = 40;
    let plain = |w: &str| w.bytes().all(|c| c.is_ascii_lowercase()) && !TURNS.contains(&w);
    let (a_, b_) = (a.as_bytes(), b.as_bytes());
    let shorter = a.len().min(b.len());
    plain(a)
        && plain(b)
        && shorter >= 6
        && a.len().max(b.len()) <= LONGEST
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

/// Short words whose stop ends no sentence.
const SHORT: [&str; 18] = [
    "etc", "vs", "approx", "incl", "excl", "resp", "esp", "cf", "ca", "fig", "min", "max", "mr",
    "mrs", "ms", "dr", "st", "prof",
];

/// Whether the stop at `at` only shortens a word or trails off ("i.e.", "no. 5", "never... that"),
/// so that the sentence goes on. When in doubt it does: too much of a sentence misleads nobody.
fn goes_on(text: &str, at: usize) -> bool {
    let typed = text[..at].rsplit(char::is_whitespace).next().unwrap_or("");
    let word = typed.trim_start_matches(|c: char| !c.is_alphanumeric());
    let word = word.to_lowercase();
    // a Korean word of one letter ("마.") is a whole one
    let one = |part: &str| part.len() == 1 && part.chars().all(|c| c.is_ascii_alphabetic());
    let next = text[at + 1..].trim_start().chars().next();
    // "1. push 2. delete"
    let number = (1..=3).contains(&typed.len()) && typed.chars().all(|c| c.is_ascii_digit());
    text[..at].ends_with('.')
        || number
        || word.split('.').all(one)
        || SHORT.contains(&word.as_str())
        || word == "no" && next.is_some_and(char::is_numeric)
}

/// Lines with no empty one between them.
struct Block {
    from: usize,
    to: usize,
    /// It is told whole: there is a list in it, or something that it introduces.
    whole: bool,
    /// Its last line introduces what comes after it.
    leads: bool,
}

/// `text` in the pieces that are told whole: its sentences, and its lists together with what stands
/// around them. Too much of what they said misleads nobody, too little may say the opposite. So:
///
/// - A line break ends nothing: people break lines anywhere, and many never type a stop.
/// - A stop with a space after it ends a sentence, and so does an empty line. A question goes on
///   to its answer, and what has a colon in it to the end of the paragraph.
/// - "Never do these:" may stand above a list, over an item with others below it, or after the last
///   one. So a list is never taken apart, and the lines before and after it come along.
fn sentences(text: &str) -> Vec<(usize, usize)> {
    let mut blocks: Vec<Block> = Vec::new();
    let (mut at, mut apart) = (0, true);
    for one in text.split_inclusive('\n') {
        let to = at + one.len();
        at = to;
        let words = one.trim();
        if words.is_empty() {
            apart = true;
            // nobody quotes an empty line; it goes with what is above it
            if let Some(last) = blocks.last_mut() {
                last.to = to;
            }
            continue;
        }
        let item = is_item(words);
        let leads = words.starts_with('#')
            || (words.chars().next_back()).is_some_and(|c| is_colon(c) || is_comma(c));
        let inside = one.starts_with(char::is_whitespace);
        match blocks.last_mut() {
            Some(last) if !apart || item || last.leads || inside && last.whole => {
                last.whole |= apart || item;
                last.leads = leads;
                last.to = to;
            }
            before => {
                let from = before.map_or(0, |b| b.to);
                blocks.push(Block {
                    from,
                    to,
                    whole: item,
                    leads,
                })
            }
        }
        apart = false;
    }
    let mut found = Vec::new();
    for b in &blocks {
        let first = found.len();
        let mut from = b.from;
        let mut colon = false;
        for (i, c) in text[b.from..b.to].char_indices() {
            let (at, end) = (b.from + i, b.from + i + c.len_utf8());
            let spaced = text[end..].chars().next().is_none_or(char::is_whitespace);
            colon |= is_colon(c) && spaced;
            // the full stop and ! of Chinese and Japanese, which no space follows
            let stop = matches!(u32::from(c), 0x3002 | 0xff01)
                || ".!".contains(c) && spaced && !(c == '.' && goes_on(text, at));
            if stop && !colon && !text[end..b.to].trim().is_empty() {
                found.push((from, end));
                from = end;
            }
        }
        found.push((from, b.to));
        // "Never do these. 1) push to main. 2) delete files."
        let listed = |&(from, to): &(usize, usize)| is_item(text[from..to].trim_start());
        if b.whole || found[first..].iter().any(listed) {
            found.truncate(first);
            found.push((b.from, b.to));
        }
    }
    found
}

fn is_colon(c: char) -> bool {
    c == ':' || u32::from(c) == 0xff1a
}

fn is_comma(c: char) -> bool {
    c == ',' || matches!(u32::from(c), 0xff0c | 0x3001)
}

/// Whether `line` begins as an item of a list does: with a sign, or with a number or a letter that
/// has a stop, a bracket or a colon after it. In doubt it is one.
fn is_item(line: &str) -> bool {
    let line = line.strip_prefix('(').unwrap_or(line);
    let Some(first) = line.chars().next() else {
        return false;
    };
    if !first.is_alphanumeric() {
        // quotes, code, paths, names, money and trailing off
        let other = "\"'`/@#$<.,!?~&%".contains(first)
            || matches!(u32::from(first), 0x2018..=0x201f | 0x2026 | 0x3008..=0x300f)
            || money(first);
        return !other;
    }
    // numbers in a ring
    if first.is_numeric() && !first.is_ascii_digit() {
        return true;
    }
    let end = line.find(|c: char| !c.is_alphanumeric());
    let Some((mark, rest)) = end.map(|end| line.split_at(end)) else {
        return false;
    };
    let mut rest = rest.chars();
    let (after, next) = (rest.next().unwrap_or(' '), rest.next().unwrap_or(' '));
    let letters = mark.chars().count();
    // neither 1.5 nor e.g.
    let ends = ".)".contains(after) || is_colon(after);
    let number = letters <= 3 && mark.chars().all(|c| c.is_ascii_digit()) && !next.is_numeric();
    let letter = (letters == 1 && mark.chars().all(|c| c.is_ascii_alphabetic())
        || letters <= 4 && mark.chars().all(|c| "ivxIVX".contains(c))
        || letters == 1 && "가나다라바사아자차카타파하".contains(mark))
        && next.is_whitespace();
    letters <= 3 && after == ')' || ends && (number || letter)
}

/// The [`sentences`] around `from..to`: from where to where.
fn sentence(text: &str, from: usize, to: usize) -> (usize, usize) {
    let all = sentences(text);
    let start = all.iter().find(|(_, end)| from < *end);
    let end = all.iter().find(|(_, end)| to <= *end);
    (start.map_or(0, |s| s.0), end.map_or(text.len(), |s| s.1))
}

/// What was pasted of a [`Quote::sentence`] of theirs.
pub fn pasted_in(spoken: &[Spoken], sentence: &str) -> Vec<String> {
    let quote = find(spoken, sentence);
    let said = quote.and_then(|q| Some((spoken.iter().find(|m| m.message == q.message)?, q.at)));
    said.map_or_else(Vec::new, |(m, at)| pieces(m, at).collect())
}

/// What was pasted of the sentence at `start` to `end` of `m`.
fn pieces(m: &Spoken, (start, end): (usize, usize)) -> impl Iterator<Item = String> {
    let within = move |piece: &String| {
        let places = m.text.match_indices(piece.as_str());
        let cut = |(at, _): (usize, &str)| (at.max(start), end.min(at + piece.len()));
        let cuts = places.map(cut).filter(|(from, to)| from < to);
        cuts.map(|(from, to)| line(&m.text[from..to])).max()
    };
    let pieces = m.pasted.iter().filter_map(within);
    pieces.filter(|p| !p.is_empty())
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
            sentence("절대 푸시하지 마\n\n고마워", "푸시하지"),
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

    #[test]
    fn the_whole_sentence_comes_with_a_quote() {
        let sentence = |text: &str, q: &str| find(&said(&[text]), q).unwrap().sentence;
        for (text, quoted, whole) in [
            // the turn before it, after it, and at the end of it
            ("Never push to main", "push to main", "Never push to main"),
            (
                "ok. push to main? not before friday, no",
                "not before friday",
                "push to main? not before friday, no",
            ),
            (
                "main에 push하지는 마. 고마워",
                "main에 push하지는",
                "main에 push하지는 마.",
            ),
            (
                "push to main is what you must not do!",
                "push to main",
                "push to main is what you must not do!",
            ),
            // a stop that ends nothing
            (
                "Do not, e.g. on fridays, push to main.",
                "push to main",
                "Do not, e.g. on fridays, push to main.",
            ),
            (
                "Never... push to main",
                "push to main",
                "Never... push to main",
            ),
            (
                "Skip bosc, conference etc. and keep the rest. Bye",
                "keep the rest",
                "Skip bosc, conference etc. and keep the rest.",
            ),
            (
                "Never touch pear no. 5 again",
                "5 again",
                "Never touch pear no. 5 again",
            ),
            // several wishes in one
            (
                "Use the median and keep the csv as it is",
                "use the median",
                "Use the median and keep the csv as it is",
            ),
            // said twice, it cannot be known which was meant
            (
                "Never push to main. On fridays push to main. Bye",
                "push to main",
                "Never push to main. On fridays push to main.",
            ),
            // what stands beside it may belong to it: the card shows what it is, and that is all
            (
                "Only on Fridays. Push to main.",
                "push to main",
                "Push to main.",
            ),
            // a line break is no end, wherever it stands
            (
                "don't ever\npush to main",
                "push to main",
                "don't ever push to main",
            ),
            (
                "main에 push\n그건 하지마\n\n고마워",
                "main에 push",
                "main에 push 그건 하지마",
            ),
            // a list comes with what introduces it, and with what ends it
            (
                "Hi.\n\nFrom now on, never do any of these:\n- push to main\n- delete files\n\nThanks",
                "push to main",
                "From now on, never do any of these: - push to main - delete files",
            ),
            (
                "Never do these.\n\n1. push to main.\n2. delete files.",
                "delete files",
                "Never do these. 1. push to main. 2. delete files.",
            ),
            (
                "* 푸시\n* 삭제\n이건 절대 하지마",
                "푸시",
                "* 푸시 * 삭제 이건 절대 하지마",
            ),
            (
                "Never do these. 1) push to main. 2) delete files.",
                "delete files",
                "Never do these. 1) push to main. 2) delete files.",
            ),
            (
                "Never: push to main. Delete files.",
                "delete files",
                "Never: push to main. Delete files.",
            ),
            (
                "# Never\n\npush to main",
                "push to main",
                "# Never push to main",
            ),
        ] {
            assert_eq!(sentence(text, quoted), whole, "{quoted}");
        }
        let endless = format!("never {}push to main", "ever ".repeat(3_000));
        assert_eq!(sentence(&endless, "push to main"), endless);
    }

    /// The length of a quote, and of its words, is what a model makes it.
    #[test]
    fn a_long_quote_is_looked_up_without_going_deep() {
        let on_little_stack = || {
            let theirs = format!("insted {}", "ever push ".repeat(20_000));
            let quote = format!("instead {}", "ever push ".repeat(15_000));
            assert!(find(&said(&[&theirs]), &quote).is_some());
            let long = |middle: &str| format!("a{middle}{}b", "xe".repeat(50_000));
            assert!(find(&said(&[&long("i")]), &long("e")).is_none());
        };
        let little = std::thread::Builder::new().stack_size(256 * 1024);
        little.spawn(on_little_stack).unwrap().join().unwrap();
    }

    /// Briefing.tla NothingClipped: whatever is quoted, no more and no less comes of it than the
    /// sentences it stands in, as they were typed.
    #[test]
    fn no_line_is_a_part_of_the_sentence_it_came_from() {
        const WORDS: [&str; 24] = [
            "never",
            "don't",
            "push",
            "to",
            "main",
            "unless",
            "median",
            "insted",
            "csv",
            "keep",
            "only",
            "friday",
            "커밋하지",
            "마",
            "안",
            "돼",
            "중앙값으로",
            "e.g.",
            "etc.",
            "v1.5",
            "README.md",
            "$20",
            "seperate",
            "without",
        ];
        const ENDS: [&str; 5] = [". ", "! ", ".\n", "\n\n", " \n \n"];
        const GAPS: [&str; 4] = [" ", " ", "\n", "  \n"];
        let mut seed: u64 = 0x7e5e;
        let mut below = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut quoted = 0;
        for _ in 0..20_000 {
            // no word twice, so that it is known where a quote is from
            let mut words = WORDS.to_vec();
            for i in 1..words.len() {
                words.swap(i, below(i + 1));
            }
            words.truncate(2 + below(14));
            let (mut text, mut sentences) = (String::new(), vec![Vec::new()]);
            for (i, word) in words.iter().enumerate() {
                sentences.last_mut().unwrap().push(i);
                text.push_str(word);
                // a stop after a stop would shorten nothing
                if below(4) == 0 && !word.ends_with('.') {
                    text.push_str(ENDS[below(ENDS.len())]);
                    sentences.push(Vec::new());
                } else {
                    text.push_str(GAPS[below(GAPS.len())]);
                }
            }
            let from = below(words.len());
            let to = from + 1 + below(words.len() - from);
            let quote = words[from..to].join(" ");
            let Some(q) = find(&said(&[&text]), &quote) else {
                continue;
            };
            quoted += 1;
            let touched = |s: &&Vec<usize>| s.iter().any(|i| (from..to).contains(i));
            let of: Vec<usize> = sentences
                .iter()
                .filter(touched)
                .flatten()
                .copied()
                .collect();
            let wanted: Vec<&str> = of.iter().map(|i| words[*i]).collect();
            let bare = |w: &str| w.trim_end_matches(['.', '!', '?']).to_owned();
            let came: Vec<String> = q.sentence.split(' ').map(bare).collect();
            let wanted: Vec<String> = wanted.into_iter().map(bare).collect();
            assert_eq!(came, wanted, "{quote:?} in {text:?}");
            assert_eq!(line(&text[q.at.0..q.at.1]), q.sentence);
        }
        assert!(quoted > 15_000, "only {quoted} were found");
    }

    /// What they say in a message, with the words that are quoted of it: for each, the words that
    /// decide what it means.
    #[derive(Default)]
    struct Told {
        text: String,
        pasted: Vec<String>,
        /// What they typed, word by word.
        typed: Vec<String>,
        asked: Vec<(String, Vec<String>)>,
    }

    impl Told {
        fn say(&mut self, words: &str) {
            self.text.push_str(words);
            self.typed
                .extend(words.split_whitespace().map(str::to_owned));
        }
    }

    /// Lists, line breaks and pages that were pasted and changed since, in every mix: whatever is
    /// quoted, the words that turn it round come with it, and no word that they typed is taken out.
    #[test]
    fn no_quote_comes_without_the_words_that_turn_it() {
        const MARKS: [&str; 8] = ["- ", "* ", "• ", "1. ", "2) ", "(3) ", "a. ", "-"];
        const AFTER: [&str; 6] = [":\n", ":\n\n", "\n", "\n\n", ".\n", " "];
        let mut seed: u64 = 0x51_1ce;
        let mut below = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut checked = 0;
        for _ in 0..10_000 {
            let (mut told, mut n) = (Told::default(), 0);
            // no two alike, and none near another
            let mut word = |kind: &str| {
                n += 1;
                let tail: String = n
                    .to_string()
                    .chars()
                    .map(|d| (b'g' + d as u8 - b'0') as char)
                    .collect();
                format!("{kind}{tail}")
            };
            for _ in 0..1 + below(3) {
                match below(3) {
                    // a sentence with line breaks in it, turned before or after
                    0 => {
                        let (turn, ask) =
                            (word("never"), format!("{} {}", word("push"), word("main")));
                        let gap = ["\n", " ", " \n  "][below(3)];
                        let (a, b) = if below(2) == 0 {
                            (&turn, &ask)
                        } else {
                            (&ask, &turn)
                        };
                        told.say(&format!("{a}{gap}{b}"));
                        told.asked.push((ask, vec![turn]));
                    }
                    // a list, perhaps with one in it, turned above, below or both
                    1 => {
                        let mut turns = Vec::new();
                        let above = below(3) > 0;
                        if above {
                            turns.push(word("never"));
                            // an item after a space only stands in the same line
                            told.say(&format!("{}{}", turns[0], AFTER[below(AFTER.len() - 1)]));
                        }
                        let (mark, items) = (MARKS[below(MARKS.len())], 1 + below(4));
                        let first = told.asked.len();
                        for _ in 0..items {
                            let ask = format!("{} {}", word("push"), word("main"));
                            let end = [".\n", "\n", "\n", "\n\n"][below(4)];
                            if below(3) == 0 {
                                let turn = word("never");
                                let inner = format!("{} {}", word("drop"), word("files"));
                                told.say(&format!("{mark}{turn}\n   - {ask}\n   - {inner}{end}"));
                                told.asked.push((ask, vec![turn.clone()]));
                                told.asked.push((inner, vec![turn]));
                            } else {
                                told.say(&format!("{mark}{ask}{end}"));
                                told.asked.push((ask, Vec::new()));
                            }
                        }
                        if !told.text.ends_with("\n\n") && (!above || below(2) == 0) {
                            turns.push(word("nicht"));
                            told.say(turns.last().unwrap());
                        }
                        for (_, with) in &mut told.asked[first..] {
                            with.extend(turns.iter().cloned());
                        }
                    }
                    // a page, of which a line may be gone, and words of it that they typed too
                    _ => {
                        let all: Vec<String> = (0..2 + below(3))
                            .map(|_| match below(3) {
                                0 => word("dev"),
                                _ => format!("{} {}", word("push"), word("dev")),
                            })
                            .collect();
                        let gone = below(all.len() + 1);
                        let mut left = all.clone();
                        if gone < all.len() {
                            left.remove(gone);
                        }
                        let turn = word("never");
                        let (one, ask) = (&all[below(all.len())], word("delete"));
                        told.say(&format!("{turn} {ask} {one}\n"));
                        told.text.push_str(&left.join("\n"));
                        told.asked.push((ask, vec![turn, one.clone()]));
                        told.pasted.push(match left == all {
                            true => all.join("\n"),
                            // as it was written down before: whatever still stood anywhere
                            false => {
                                let stands = |l: &&String| told.text.contains(l.as_str());
                                let left: Vec<&str> =
                                    all.iter().filter(stands).map(|l| &**l).collect();
                                left.join("\n") + "\n"
                            }
                        });
                    }
                }
                told.text.push_str(["\n\n", "\n \n", ".\n\n"][below(3)]);
            }
            let spoken = [Spoken::new(
                MessageId(1),
                told.text.clone(),
                told.pasted.clone(),
            )];
            for typed in &told.typed {
                assert!(
                    spoken[0].text.contains(typed.as_str()),
                    "{typed:?} of {:?} in {:?}",
                    told.text,
                    spoken[0].text
                );
            }
            for (ask, with) in &told.asked {
                let q = find(&spoken, ask).unwrap_or_else(|| panic!("{ask:?} in {:?}", told.text));
                for turn in with {
                    assert!(
                        q.sentence.contains(turn.as_str()),
                        "{ask:?} of {:?} came as {:?}, without {turn:?}",
                        told.text,
                        q.sentence
                    );
                }
                checked += 1;
            }
        }
        assert!(checked > 20_000, "only {checked}");
    }
}
