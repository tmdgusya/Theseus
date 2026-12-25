//! What goes into the box, as text: what a paste brings, what is sent of it, and whether a line is
//! a command.

use std::path::Path;

/// Columns between tab stops.
pub(crate) const TAB: usize = 4;

/// `line` is a command: `/` and a word. A sentence that begins with a path, such as `/etc/hosts`
/// or `/tmp`, is talk.
pub fn is_command(line: &str) -> bool {
    let Some(rest) = line.strip_prefix('/') else {
        return false;
    };
    let word = rest.split_whitespace().next().unwrap_or_default();
    let word = word.trim_end_matches(|c: char| c.is_ascii_punctuation());
    word.is_empty() || !(word.contains('/') || Path::new("/").join(word).exists())
}

/// A paste as the box takes it: its lines and their indentation, without what a terminal would
/// act on. Terminals send a line break as a carriage return.
pub(crate) fn pasted(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| matches!(c, '\n' | '\t') || !c.is_control())
        .collect()
}

/// What is sent of `typed`: no blank lines or spaces around it, but the indentation of several
/// lines kept.
pub(crate) fn message(typed: &str) -> String {
    if !typed.trim().contains('\n') {
        return typed.trim().to_owned();
    }
    let mut lines = typed.trim_end().lines().skip_while(|l| l.trim().is_empty());
    let first = lines.next().unwrap_or_default();
    // a command is one however far in it starts
    let first = if first.trim_start().starts_with('/') {
        first.trim_start()
    } else {
        first
    };
    std::iter::once(first)
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `text` on one line, for what is a title or an answer.
pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_that_begins_with_a_path_is_no_command() {
        for line in [
            "/task",
            "/task Sort it",
            "/launch the boats",
            "/",
            "/log seal",
        ] {
            assert!(is_command(line), "{line}");
        }
        for line in [
            "/etc/hosts has a stale line",
            "/tmp is full",
            "/tmp, is it full?",
            "hello",
        ] {
            assert!(!is_command(line), "{line}");
        }
    }

    #[test]
    fn a_message_keeps_its_lines_and_their_indentation() {
        assert_eq!(
            pasted("if x:\r\ty()\r\n\u{1b}[31mz\u{7}"),
            "if x:\n\ty()\n[31mz"
        );
        assert_eq!(message("  hello  "), "hello");
        assert_eq!(message("\n\n    a\n  b\n\n"), "    a\n  b");
        assert_eq!(
            message("  /task Sort\n the notes"),
            "/task Sort\n the notes"
        );
        assert_eq!(one_line("/task Sort\n\tthe notes "), "/task Sort the notes");
    }
}
