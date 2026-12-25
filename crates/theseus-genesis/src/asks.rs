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
/// Korean words that ask.
const ASKING: [&str; 18] = [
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
    "뭣",
];
/// Those of them that as often tell of something: `몇 명이에요`, a few people.
const TELLING: [&str; 4] = ["어떤", "누가", "몇", "어느"];
/// What a Korean question is written on to: `이거뭐야`.
const BEFORE: [&str; 10] = [
    "너는",
    "너",
    "넌",
    "네가",
    "니가",
    "이거",
    "이건",
    "이게",
    "여기서",
    "여긴",
];
/// How a Korean line ends that wants something made, whatever it asks on the way there.
const WISHES: &[&str] = &[
    "줘",
    "줘요",
    "주라",
    "주세요",
    "줄래",
    "줄래요",
    "주실래요",
    "싶어",
    "싶어요",
    "싶다",
    "싶네요",
    "부탁해",
    "부탁해요",
    "부탁드려요",
    "부탁합니다",
    "하자",
    "합시다",
];
/// Whoever wants to be told something asks it.
const TELL: [&str; 4] = ["알려", "말해", "설명", "가르쳐"];

/// Words that greet, and those that only go along with one.
const GREETINGS: &[&str] = &[
    "hi",
    "hello",
    "hey",
    "hiya",
    "heya",
    "yo",
    "howdy",
    "hola",
    "bonjour",
    "hallo",
    "안녕",
    "안녕하세요",
    "안녕하십니까",
    "안녕하신가요",
    "안뇽",
    "하이",
    "하이요",
    "헬로",
    "헬로우",
    "ㅎㅇ",
    "ㅎㅇㅎㅇ",
    "ㅎㅇㅇ",
    "반가워",
    "반가워요",
    "반갑습니다",
    "여보세요",
    "저기요",
    "こんにちは",
    "你好",
];
const ALONG: &[&str] = &[
    "there",
    "theseus",
    "테세우스",
    "테세우스야",
    "again",
    "all",
    "everyone",
];

/// `text` without the greeting it begins with. `None`: it only greets.
fn past_greeting(text: &str) -> Option<&str> {
    let (mut rest, mut greeted) = (text, false);
    loop {
        rest = rest.trim_start_matches(|c: char| !c.is_alphanumeric());
        let word = rest.split(|c: char| !c.is_alphanumeric()).next();
        let word = word.unwrap_or_default();
        let plain = word.to_lowercase();
        let plain = plain.as_str();
        let greets = GREETINGS.contains(&plain) || greeted && ALONG.contains(&plain);
        if word.is_empty() || !greets {
            break;
        }
        greeted = true;
        rest = &rest[word.len()..];
    }
    match (greeted, rest.is_empty()) {
        (true, true) => None,
        (true, false) => Some(rest),
        _ => Some(text),
    }
}

/// Whether `text` asks something. A greeting does: whoever greets wants an answer, and states no
/// goal.
pub fn asks(text: &str) -> Asks {
    let text = text.trim_end();
    if text.ends_with(['?', '？']) {
        return Asks::Yes;
    }
    let Some(text) = past_greeting(text) else {
        return Asks::Yes;
    };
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

/// `word` without what a question is written on to.
fn bared(word: &str) -> &str {
    let on = |w: &&str| word.strip_prefix(*w).filter(|rest| starts(rest));
    BEFORE.iter().find_map(on).unwrap_or(word)
}

fn starts(word: &str) -> bool {
    ASKING.iter().any(|w| word.starts_with(w))
}

/// Whether `word` asks, with the word after it: `뭐 하나` and `뭐 좀` are something, `누구나`
/// anyone, `언제든지` at any time, `왜냐하면` because.
fn asks_in(word: &str, next: Option<&str>) -> bool {
    let any = ["나", "든", "든지", "든가", "라도", "이나", "뭔가"];
    let word = bared(word);
    let much = word.starts_with("얼마나");
    let some = word == "뭐" && matches!(next, Some("하나" | "좀" | "라도"));
    let anyone = any.iter().any(|end| word.ends_with(end));
    starts(word) && (much || !anyone) && !some && !word.starts_with("왜냐")
}

fn korean(text: &str) -> Asks {
    /// ㄴ, ㄹ and ㅂ in that order.
    const N: u32 = 4;
    const L: u32 = 8;
    const B: u32 = 17;
    let words: Vec<&str> = text.split_whitespace().collect();
    let first = words.first().copied().unwrap_or_default();
    let end = words.last().copied().unwrap_or_default();
    // the word that asks, and whether it stands first
    let asking = (0..words.len()).find(|&i| asks_in(words[i], words.get(i + 1).copied()));
    let opens = asking == Some(0);
    let polite = text.strip_suffix('요').unwrap_or(text);
    let said = polite.len() < text.len();
    let mut back = polite.chars().rev();
    let (last, before) = (back.next().unwrap_or(' '), back.next().unwrap_or(' '));
    let third = back.next().unwrap_or(' ');
    if text.contains("물어봐도") {
        return Asks::Yes;
    }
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
    if let Some(i) = asking {
        let telling = TELLING.iter().any(|w| bared(words[i]).starts_with(w));
        // `언제 올지 몰라요` tells, and may still want to know
        let doubts = ["모르", "몰라"].iter().any(|w| text.contains(w));
        let wishes = WISHES.iter().any(|w| end.ends_with(w));
        // how somebody ends a line who talks to somebody
        let spoken = said
            || "어아해야데써돼까려와워봐니냐죠".contains(last) && !end.ends_with("머니")
            || end == "가"
            || ["는거", "는 거"].iter().any(|e| text.ends_with(e));
        if TELL.iter().any(|w| text.contains(w)) && !doubts {
            return Asks::Yes;
        }
        if wishes {
            return Asks::No;
        }
        if !doubts && (spoken && !telling || i + 1 == words.len() && i > 0) {
            return Asks::Yes;
        }
        if doubts {
            return Asks::Maybe;
        }
    }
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
            // how people who do not know it yet begin
            "안녕 너 뭐 할 수 있어",
            "뭐 할 수 있어",
            "너 누구야",
            "넌 뭐야",
            "이거뭐야",
            "이거 어떻게 써",
            "여기서 뭘 할 수 있는데",
            "이거 왜 물어보는거야",
            "이거 쓰려면 돈은 얼마나 들어요",
            "뭐 할 수 있는지 알려줘",
            "뭐 하나 물어봐도 돼",
            "hey, what can you do",
            "안녕",
            "안녕하세요!",
            "안녕~",
            "ㅎㅇ",
            "hi",
            "Hello there",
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
            "이게 뭔지 모르겠어",
            "누가 언제 왔는지 적는 일지",
            "hi, can you fix the login",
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
            "뭐 하나 만들어줘",
            "뭐 좀 만들고 싶어",
            "뭐라도 하나 써줘",
            "언제든 쓸 수 있는 앱 만들어줘",
            "안녕 카드 한 장 만들어줘",
            "일지에 언제 왔는지 적는 칸",
            "손님이 어디서 왔는지 적는 표 만들어줘",
            "우리 단골 손님들",
            "단골 몇 명",
            "Hello world program",
            "",
        ];
        for text in no {
            assert_eq!(asks(text), Asks::No, "{text}");
        }
    }
}
