//! Whether a line asks something. People who type fast leave the question mark out, in Korean as
//! well as in English, and no list of words settles it in every language. So there are three
//! answers, and what is in doubt is asked back. A question is never taken for a goal, nor for an
//! answer to what Theseus asks.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asks {
    Yes,
    /// It begins or ends as a question may, and as an answer may too.
    Maybe,
    No,
}

/// Words that begin a question when a verb or a pronoun follows them.
const OPENERS: [&str; 9] = [
    "why", "what", "how", "who", "when", "where", "which", "whose", "whom",
];
/// What follows an opener in a question: `why do`, `how much`, `what u`.
const AFTER: &[&str] = &[
    "is", "are", "am", "was", "were", "do", "does", "did", "can", "could", "should", "would",
    "will", "has", "have", "had", "about", "not", "much", "many", "long", "often", "come", "u",
    "you", "exactly", "else", "kind", "r",
];
/// Verbs that begin a question when a pronoun follows them.
const VERBS: &[&str] = &[
    "is", "are", "am", "was", "were", "does", "did", "should", "has", "isnt", "arent", "doesnt",
    "didnt",
];
/// The same, but `do it` and `have it ready` are orders.
const ORDERS: &[&str] = &["do", "have", "dont"];
const PEOPLE: &[&str] = &["i", "you", "u", "we", "they"];
/// The same, but with `you` they as often ask for work: `can you fix the login`.
const FAVOURS: &[&str] = &["can", "could", "will", "would", "may", "cant"];
const PRONOUNS: &[&str] = &[
    "i", "you", "u", "we", "they", "he", "she", "it", "this", "that", "these", "those", "there",
    "the", "my", "your", "our",
];
/// Korean words that ask, at the beginning of a line.
const ASKING: [&str; 17] = [
    "왜",
    "뭐",
    "뭘",
    "뭔",
    "무엇",
    "무슨",
    "어떻게",
    "어떡",
    "어떤",
    "어디",
    "언제",
    "누가",
    "누구",
    "얼마",
    "몇",
    "어느",
    "어째서",
];

/// Whether `text` asks something.
pub fn asks(text: &str) -> Asks {
    let text = text.trim_end();
    if text.ends_with(['?', '？']) {
        return Asks::Yes;
    }
    let bare = text.trim_end_matches(|c: char| c.is_ascii_punctuation() || c == '…');
    match (english(bare), korean(bare)) {
        (Asks::Yes, _) | (_, Asks::Yes) => Asks::Yes,
        (Asks::No, Asks::No) => Asks::No,
        _ => Asks::Maybe,
    }
}

fn english(text: &str) -> Asks {
    let mut words = text.split_whitespace().map(|w| {
        let letters = w.chars().filter(|c| c.is_alphanumeric());
        letters.collect::<String>().to_lowercase()
    });
    let (first, second) = (
        words.next().unwrap_or_default(),
        words.next().unwrap_or_default(),
    );
    let (first, second) = (first.as_str(), second.as_str());
    let short = ["whats", "whys", "hows", "whos", "wheres"].contains(&first);
    let verb = VERBS.contains(&first) && PRONOUNS.contains(&second)
        || ORDERS.contains(&first) && PEOPLE.contains(&second);
    if short || verb {
        Asks::Yes
    } else if OPENERS.contains(&first) {
        match second.is_empty() || AFTER.contains(&second) {
            true => Asks::Yes,
            false => Asks::Maybe,
        }
    } else if FAVOURS.contains(&first) && PRONOUNS.contains(&second) {
        Asks::Maybe
    } else {
        Asks::No
    }
}

/// The consonant a Korean syllable ends in, by its place in Unicode's order; 0: none.
fn closes(c: char) -> u32 {
    match c {
        '가'..='힣' => (c as u32 - '가' as u32) % 28,
        _ => 0,
    }
}

fn korean(text: &str) -> Asks {
    /// ㄴ, ㄹ and ㅂ in that order.
    const N: u32 = 4;
    const L: u32 = 8;
    const B: u32 = 17;
    let first = text.split_whitespace().next().unwrap_or_default();
    // `누구나`, `언제든지`: anyone, at any time
    let any = ["나", "든", "든지", "든가", "라도", "이나"];
    let because = first.starts_with("왜냐");
    let opens = ASKING.iter().any(|w| first.starts_with(w))
        && !any.iter().any(|end| first.ends_with(end))
        && !because;
    let polite = text.strip_suffix('요').unwrap_or(text);
    let said = polite.len() < text.len();
    let mut back = polite.chars().rev();
    let (last, before) = (back.next().unwrap_or(' '), back.next().unwrap_or(' '));
    let third = back.next().unwrap_or(' ');
    let ends = match last {
        // `비싸니까` gives a reason, `합니까` asks
        '까' if before == '니' => closes(third) == B,
        '까' => closes(before) == L,
        '나' => said && before != '만',
        // `전문가` is somebody
        '가' => closes(before) == N && (said || "인은는던".contains(before)),
        _ => false,
    };
    // `고쳐 줄 수 있나요` asks for work as often as about it
    let favour = ends && text.contains("수 있");
    let mut agrees = ["죠", "지요", "냐"].iter().any(|e| text.ends_with(e));
    // `어머니` is somebody too
    agrees |= opens && last == '니';
    if ends && !favour || opens && (agrees || first == text || "뭐야왜요".contains(last)) {
        Asks::Yes
    } else if favour || opens || agrees {
        Asks::Maybe
    } else {
        Asks::No
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_needs_no_question_mark() {
        let yes = [
            "why do u ask",
            "Why?",
            "what is this",
            "whats a goal",
            "how do i use this",
            "how much does it cost",
            "is it free",
            "do you read my files",
            "왜",
            "왜 물어보는 거예요？",
            "이게 뭔가요",
            "왜 물어보시나요",
            "이건 무료입니까",
            "나중에 바꿔도 될까요",
            "돈이 드는가요",
            "왜 물어보죠",
            "뭐야",
            "뭐하니",
            "이게 무료인가",
        ];
        for text in yes {
            assert_eq!(asks(text), Asks::Yes, "{text}");
        }
        let maybe = [
            "how to make bread at home",
            "when it rains we sell more",
            "can you fix the login",
            "로그인 고쳐 줄 수 있나요",
            "왜 묻는지 모르겠어요",
            "어떤 손님이 오시든",
            "단골 손님이죠",
        ];
        for text in maybe {
            assert_eq!(asks(text), Asks::Maybe, "{text}");
        }
        let no = [
            "Build a booking site",
            "Just me",
            "whoever walks in",
            "Do not promise a discount",
            "do it",
            "have it ready by noon",
            "is",
            "저 혼자 써요",
            "누구나",
            "누구든지 쓸 수 있게",
            "비싸니까",
            "손님이 전화를 안 해도 되니까요",
            "우리 어머니",
            "전문가",
            "왜냐하면 전화가 너무 많아서",
            "사과문을 써 주세요",
            "할인 준다는 말은 하지마",
            "다음 주에 만나요",
            "",
        ];
        for text in no {
            assert_eq!(asks(text), Asks::No, "{text}");
        }
    }
}
