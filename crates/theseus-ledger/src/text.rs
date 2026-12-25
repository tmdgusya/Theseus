//! Words somebody else wrote, a model or a page it read, made safe to print. A terminal obeys what
//! it is sent: an escape sequence can move the cursor and write over a line above, and a
//! bidirectional control can turn a file's name around.

/// Changes how the text around it is shown, and is not seen itself.
pub fn disguises(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t'))
        || matches!(
            c,
            // marks, embeddings, overrides and isolates of writing direction
            '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            // line and paragraph separators, a space without width, tags
            | '\u{2028}' | '\u{2029}' | '\u{200b}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}'
        )
}

/// `text` without anything a terminal would obey or that is there to mislead the eye: escape
/// sequences, control characters but for newline and tab, and controls of writing direction.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        // `ESC [ 2 K`: only its parameters go with it, never words that follow
        if c == '\u{9b}' || (c == '\u{1b}' && rest.next_if_eq(&'[').is_some()) {
            while rest.next_if(|c| matches!(c, ' '..='?')).is_some() {}
            rest.next_if(|c| matches!(c, '@'..='~'));
        } else if !disguises(c) {
            out.push(c);
        }
    }
    out
}

/// [`plain`], and what it would leave out is spelled instead, `⟨U+202E⟩`: for text that is
/// approved as it is shown.
pub fn revealed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if disguises(c) {
            out.push_str(&format!("⟨U+{:04X}⟩", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    out
}

/// A line of JSON that says the same and is safe to print.
pub fn plain_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    let mut units = [0; 2];
    for c in json.chars() {
        if disguises(c) {
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_a_terminal_obeys_is_left() {
        let evil = "a\u{1b}[1A\u{1b}[2Kb\r\u{9b}31mc\u{202e}d\u{1b}]0;title\u{7}\u{200b}\te\nf";
        assert_eq!(plain(evil), "abcd]0;title\te\nf");
        assert_eq!(
            plain("한글 · naïve 👩\u{200d}🚀"),
            "한글 · naïve 👩\u{200d}🚀"
        );
        assert_eq!(plain("\u{1b}["), "");
        assert_eq!(revealed("x\u{202e}\u{1b}y"), "x⟨U+202E⟩⟨U+001B⟩y");
        assert_eq!(plain(&revealed(evil)), revealed(evil));
        let json = serde_json::json!({ "a": evil, "b": "\u{e0041}" }).to_string();
        let safe = plain_json(&json);
        assert_eq!(plain(&safe), safe);
        let back: serde_json::Value = serde_json::from_str(&safe).unwrap();
        assert_eq!(back.to_string(), json);
    }
}
