//! Letters, and the room they take.

/// A letter of Korean, whole or in its parts.
pub fn hangul(c: char) -> bool {
    matches!(c, '가'..='힣' | 'ㄱ'..='ㆎ' | 'ᄀ'..='ᇿ')
}

/// The columns `text` takes on a terminal, where Hangul and the like take two each.
pub fn columns(text: &str) -> usize {
    let wide = |c: char| match c {
        '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{ffdc}' => 2,
        _ => 1,
    };
    text.chars().map(wide).sum()
}

/// `text` with spaces after it until it takes `width` columns, and one at least.
pub fn padded(text: &str, width: usize) -> String {
    let rest = width.saturating_sub(columns(text)).max(1);
    format!("{text}{}", " ".repeat(rest))
}

/// `1234567` as `1,234,567`.
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_stands_straight_in_every_language() {
        for word in ["may", "하는 일", "", "a → b"] {
            assert_eq!(columns(&padded(word, 9)), 9, "{word}");
        }
        assert_eq!(padded("wider than that", 4), "wider than that ");
    }
}
