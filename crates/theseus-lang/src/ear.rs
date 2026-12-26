//! Which language somebody writes in, told from their messages.
//!
//! One message rarely proves it: people paste errors, name files and commands, and say "ok" in
//! any language. So only what reads as a sentence counts, the first one decides, and after that
//! it takes two in a row to change.

use crate::Lang;

/// What tells that a language is written.
pub struct Tells {
    /// A letter of its script.
    pub letter: fn(char) -> bool,
    /// Small words that no sentence of it does without, for a script it shares with others. Empty:
    /// the script alone tells it.
    pub marks: &'static [&'static str],
}

/// Words of a sentence, at the least, in a language that is told by its small words.
const SENTENCE: usize = 3;

/// How a line of a program's output begins that reads like a sentence.
const OUTPUT: [&str; 12] = [
    "error",
    "warning",
    "warn",
    "fatal",
    "panic",
    "panicked",
    "thread",
    "traceback",
    "exception",
    "caused",
    "note",
    "help",
];

/// The language `text` is written in. `None`: it does not say, as a command, a file name, code,
/// the output of a program or a word such as "ok" does not.
pub fn heard(text: &str) -> Option<Lang> {
    let mut code = false;
    let mut said = None;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            code = !code;
            continue;
        }
        if code || line.trim_start().starts_with('>') {
            continue;
        }
        let Some(lang) = written(&unquoted(line)) else {
            continue;
        };
        // a language with a script of its own is what they write around what they paste
        if lang.ear.marks.is_empty() {
            return Some(lang);
        }
        said = said.or(Some(lang));
    }
    said
}

/// `line` without what stands in quotes: it may be anybody's.
fn unquoted(line: &str) -> String {
    let mut out = String::new();
    let mut until = None;
    let mut before = ' ';
    for c in line.chars() {
        let opens = match c {
            '`' | '"' => Some(c),
            '“' => Some('”'),
            '‘' => Some('’'),
            // within a word it is an apostrophe
            '\'' if !before.is_alphanumeric() => Some(c),
            _ => None,
        };
        match (until, opens) {
            (Some(end), _) if c == end => until = None,
            (Some(_), _) => {}
            (None, Some(end)) => {
                until = Some(end);
                out.push(' ');
            }
            (None, None) => out.push(c),
        }
        before = c;
    }
    out
}

fn written(line: &str) -> Option<Lang> {
    // names of files and commands, addresses, numbers and code are the same in every language
    let (words, other): (Vec<&str>, Vec<&str>) =
        (line.split_whitespace().map(bare)).partition(|w| {
            let plain = |c: char| c.is_alphabetic() || matches!(c, '\'' | '’' | '-' | '~');
            let shouts = w.len() > 1 && w.chars().all(|c| c.is_ascii_uppercase());
            !w.is_empty() && !shouts && w.chars().all(plain)
        });
    let own = |l: &Lang| l.ear.marks.is_empty();
    let of = |l: Lang| move |w: &&&str| w.chars().any(l.ear.letter);
    // a name in Latin letters often has a particle of the other script right after it
    let all = words.iter().chain(&other);
    let count = |l: Lang| all.clone().filter(of(l)).count();
    for lang in Lang::ALL.into_iter().filter(own) {
        let mine = count(lang);
        let foreign = words.iter().filter(|w| !of(lang)(w)).count();
        if mine > 0 && mine * 2 >= foreign {
            return Some(lang);
        }
    }
    let first = words.first().map(|w| w.to_lowercase()).unwrap_or_default();
    if OUTPUT.contains(&first.as_str()) || other.len() * 2 > words.len() {
        return None;
    }
    let marks = |lang: &Lang| {
        let is = |w: &&&str| lang.ear.marks.contains(&w.to_lowercase().as_str());
        words.iter().filter(is).count()
    };
    let most = Lang::ALL.into_iter().filter(|l| !own(l)).max_by_key(marks);
    most.filter(|l| marks(l) > 0 && words.iter().filter(of(*l)).count() >= SENTENCE)
}

/// `word` without the marks of a sentence around it.
fn bare(word: &str) -> &str {
    let mark = |c: char| {
        matches!(
            c,
            '.' | ',' | '!' | '?' | ':' | ';' | '(' | ')' | '…' | '？' | '！' | '、' | '。'
        )
    };
    word.trim_matches(mark)
}

/// The language somebody writes in, from all they wrote so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ear {
    is: Option<Lang>,
    /// The last message that told was in this other one.
    turning: Option<Lang>,
}

impl Ear {
    /// They wrote `text`.
    pub fn hear(&mut self, text: &str) {
        let Some(lang) = heard(text) else {
            return;
        };
        if self.is.is_none() || self.turning == Some(lang) {
            self.is = Some(lang);
        }
        self.turning = Some(lang).filter(|_| self.is != Some(lang));
    }

    /// `None`: nothing they wrote tells.
    pub fn lang(&self) -> Option<Lang> {
        self.is
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_tells_its_language_and_nothing_else_does() {
        let korean = [
            "살롱 예약 앱 만들어줘",
            "main 브랜치에 push 하고 PR 올려줘",
            "네",
            "ㅇㅇ",
            "README.md를 고쳐줘",
            "/goal 할 일 목록 만들기",
            "이거 왜 이래?\nerror[E0308]: mismatched types in the call to the function",
            "```\nlet it be the one\n```\n이 코드 설명해줘",
            "PR을 올려",
        ];
        let english = [
            "Make this easier to use",
            "What can you do?",
            "build a booking app for salons, please",
            "rename the button “한국어로 보기” on the settings page",
            "Please look at src/main.rs and tell me what it does",
            "It's fine, but don't touch the tests",
        ];
        let neither = [
            "",
            "ok",
            "yes",
            "ok go",
            "/status",
            "/open goals/a.md",
            "cargo test --workspace",
            "src/main.rs",
            "https://example.com/the/page",
            "README",
            "error: could not compile the crate because of an earlier error",
            "thread 'main' panicked at the disco",
            "warning: this is the last one",
            "[image 1]",
            "je veux une application pour salons",
            "12:30",
        ];
        for text in korean {
            assert_eq!(heard(text), Some(Lang::Ko), "{text}");
        }
        for text in english {
            assert_eq!(heard(text), Some(Lang::En), "{text}");
        }
        for text in neither {
            assert_eq!(heard(text), None, "{text}");
        }
    }

    #[test]
    fn one_message_in_another_language_changes_nothing() {
        let mut ear = Ear::default();
        ear.hear("ok");
        assert_eq!(ear.lang(), None);
        ear.hear("이 프로젝트 좀 봐줘");
        assert_eq!(ear.lang(), Some(Lang::Ko));
        for text in [
            "What does this error mean to you?",
            "/status",
            "이 에러 말이야",
            "I can not find the file in the folder",
            "ok",
            "고쳐줘",
        ] {
            ear.hear(text);
            assert_eq!(ear.lang(), Some(Lang::Ko), "{text}");
        }
        ear.hear("Let us go on in English from here");
        ear.hear("ok");
        assert_eq!(ear.lang(), Some(Lang::Ko));
        ear.hear("What is there to do in this project?");
        assert_eq!(ear.lang(), Some(Lang::En));
    }
}
