//! The Korean particle that goes with a word somebody else chose: which of two it is depends on
//! whether the word ends in a consonant as it is spoken.

use std::fmt::Display;

/// How the last syllable of a word ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Vowel,
    /// ㄹ, which `로` takes as it takes a vowel.
    L,
    Consonant,
}

fn end(word: &dyn Display) -> End {
    let word = word.to_string();
    let spoken: Vec<char> = (word.chars().rev())
        .skip_while(|c| !c.is_alphanumeric())
        .take_while(|c| c.is_alphanumeric())
        .collect();
    let at = |i: usize| spoken.get(i).map_or(' ', char::to_ascii_lowercase);
    match at(0) {
        c @ '가'..='힣' => match (c as u32 - '가' as u32) % 28 {
            0 => End::Vowel,
            8 => End::L,
            _ => End::Consonant,
        },
        '1' | '7' | '8' => End::L,
        '0' | '3' | '6' => End::Consonant,
        'l' => End::L,
        'm' | 'n' => End::Consonant,
        // file, name, line
        'e' if at(1) == 'l' => End::L,
        'e' if matches!(at(1), 'm' | 'n') => End::Consonant,
        'g' if at(1) == 'n' => End::Consonant,
        // git, book, app; but test, work, desk
        c @ ('b' | 'c' | 'k' | 'p' | 't') => {
            let before = if at(1) == c { at(2) } else { at(1) };
            match matches!(before, 'a' | 'e' | 'i' | 'o' | 'u') {
                true => End::Consonant,
                false => End::Vowel,
            }
        }
        _ => End::Vowel,
    }
}

fn pick(word: &dyn Display, consonant: &'static str, vowel: &'static str) -> &'static str {
    match end(word) {
        End::Vowel => vowel,
        End::L | End::Consonant => consonant,
    }
}

pub fn eun(word: &dyn Display) -> &'static str {
    pick(word, "은", "는")
}

pub fn i(word: &dyn Display) -> &'static str {
    pick(word, "이", "가")
}

pub fn eul(word: &dyn Display) -> &'static str {
    pick(word, "을", "를")
}

pub fn wa(word: &dyn Display) -> &'static str {
    pick(word, "과", "와")
}

pub fn euro(word: &dyn Display) -> &'static str {
    match end(word) {
        End::Consonant => "으로",
        End::Vowel | End::L => "로",
    }
}

pub fn ira(word: &dyn Display) -> &'static str {
    pick(word, "이라", "라")
}

pub fn ieyo(word: &dyn Display) -> &'static str {
    pick(word, "이에요", "예요")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_particle_goes_by_how_the_word_is_spoken() {
        for (word, particle) in [
            ("예약 앱", "을"),
            ("할 일 목록", "을"),
            ("지도", "를"),
            ("“지도”", "를"),
            ("목록 (초안)", "을"),
            ("main", "을"),
            ("git", "을"),
            ("app", "을"),
            ("test", "를"),
            ("README.md", "를"),
            ("file", "을"),
            ("task/3", "을"),
            ("task/12", "를"),
            ("", "를"),
        ] {
            assert_eq!(eul(&word), particle, "{word}");
        }
        assert_eq!(
            [euro(&"서울"), euro(&"집"), euro(&"학교")],
            ["로", "으로", "로"]
        );
        assert_eq!(
            [wa(&"집"), wa(&"학교"), i(&"집"), eun(&"학교")],
            ["과", "와", "이", "는"]
        );
        assert_eq!([ira(&"집"), ieyo(&"학교")], ["이라", "예요"]);
    }
}
