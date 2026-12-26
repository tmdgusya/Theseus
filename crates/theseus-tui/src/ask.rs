//! What the terminal can draw: asked once, before any key is read, because it answers where keys
//! come from. What is typed meanwhile is kept, and is not taken for an answer. (`ratatui-image`
//! can ask by itself, but drops what is typed, for up to two seconds where nothing answers.)

use std::io::{self, IsTerminal, Write};
use std::time::{Duration, Instant};

use ratatui_image::FontSize;
use ratatui_image::picker::cap_parser::{Parser, QueryStdioOptions};
use ratatui_image::picker::{Picker, ProtocolType};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

/// The answer to the last question, which every terminal knows. See [`whole`].
const LAST: &[u8] = b"\x1b[0n";

/// A question that was put to the terminal, and what came back so far.
pub(crate) struct Asked {
    heard: Vec<u8>,
}

/// What a terminal said of itself.
#[derive(Debug, Default, PartialEq, Eq)]
struct Answer {
    kitty: bool,
    sixel: bool,
    /// Width and height of a cell in pixels.
    cell: Option<(u16, u16)>,
    /// It said what it is, which every terminal does. That comes after what it says of kitty's
    /// pictures.
    itself: bool,
}

impl Asked {
    /// Puts the question. `None`: there is no terminal to ask.
    pub fn new() -> Option<Asked> {
        if !io::stdin().is_terminal() {
            return None;
        }
        // lets the question through to the terminal outside tmux
        let in_tmux = Picker::halfblocks().tmux_detected();
        let set = |name| std::env::var(name).is_ok_and(|v: String| !v.is_empty());
        let mut options = QueryStdioOptions::default();
        if set("WEZTERM_EXECUTABLE") || set("KONSOLE_VERSION") {
            // they say yes to what they draw badly
            options.blacklist_protocols = vec![ProtocolType::Kitty, ProtocolType::Sixel];
        }
        let mut out = io::stdout();
        out.write_all(Parser::query(in_tmux, options).as_bytes())
            .and_then(|()| out.flush())
            .ok()?;
        Some(Asked { heard: Vec::new() })
    }

    /// Listens until the answer is whole, or `most` is over. Whether it is whole.
    pub fn listen(&mut self, most: Duration) -> bool {
        let until = Instant::now() + most;
        loop {
            if whole(&self.heard) {
                return true;
            }
            let left = until.saturating_duration_since(Instant::now());
            let stdin = io::stdin();
            let mut ready = [PollFd::new(&stdin, PollFlags::IN)];
            let wait = Timespec {
                tv_sec: left.as_secs() as i64,
                tv_nsec: i64::from(left.subsec_nanos()),
            };
            if left.is_zero() || !matches!(poll(&mut ready, Some(&wait)), Ok(1..)) {
                return false;
            }
            // not through `Stdin`, which would keep back more than it gives
            let mut some = [0; 256];
            match rustix::io::read(&stdin, &mut some) {
                Ok(n @ 1..) => self.heard.extend(&some[..n]),
                _ => return false,
            }
        }
    }

    /// What it can draw with, if anything, and what was typed meanwhile.
    pub fn end(self) -> (Option<Picker>, Vec<u8>) {
        let (answer, typed) = sort(&self.heard);
        let picker = answer.cell.map(|(w, h)| {
            // the one way to make a picker from what is known; it also sees iTerm2 and its like
            #[allow(deprecated)]
            let mut picker = Picker::from_fontsize(FontSize::new(w, h));
            if answer.kitty {
                picker.set_protocol_type(ProtocolType::Kitty);
            } else if answer.sixel {
                picker.set_protocol_type(ProtocolType::Sixel);
            }
            picker
        });
        (picker, typed)
    }
}

/// Nothing more is to come. The answer to the last question is not enough: in the Herdr app two
/// programs answer, and the one that knows about pictures comes after the one that answers that.
fn whole(heard: &[u8]) -> bool {
    heard.windows(LAST.len()).any(|w| w == LAST) && sort(heard).0.itself
}

/// Tells the terminal's answers from what was typed between them.
fn sort(heard: &[u8]) -> (Answer, Vec<u8>) {
    let (mut answer, mut typed) = (Answer::default(), Vec::new());
    let mut rest = heard;
    while let Some(first) = rest.first() {
        match reply(rest, &mut answer) {
            Some(len) => rest = &rest[len..],
            None => {
                typed.push(*first);
                rest = &rest[1..];
            }
        }
    }
    (answer, typed)
}

/// How long the answer is that `bytes` begin with, if one does. What it says goes to `answer`.
fn reply(bytes: &[u8], answer: &mut Answer) -> Option<usize> {
    let find = |end: &[u8]| bytes.windows(end.len()).position(|w| w == end);
    if bytes.starts_with(b"\x1b_G") {
        let end = find(b"\x1b\\")?;
        answer.kitty |= bytes[..end].ends_with(b";OK");
        return Some(end + 2);
    }
    let body = bytes.strip_prefix(b"\x1b[")?;
    let len = body.iter().position(|b| (b'@'..=b'~').contains(b))?;
    let text = std::str::from_utf8(&body[..len]).ok()?;
    match body[len] {
        b'c' if text.starts_with('?') => {
            answer.itself = true;
            answer.sixel |= text[1..].split(';').any(|n| n == "4");
        }
        b't' if text.starts_with("6;") => {
            let mut sides = text[2..]
                .split(';')
                .map(|n| n.parse().ok().filter(|n| *n > 0));
            if let (Some(Some(h)), Some(Some(w))) = (sides.next(), sides.next()) {
                answer.cell = Some((w, h));
            }
        }
        b't' | b'n' => {}
        _ => return None,
    }
    Some(len + 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_told_from_what_was_typed() {
        let heard = b"he\x1b_Gi=31;OK\x1b\\l\x1b[?62;4;22cl\x1b[6;20;10to\x1b[A\x1b[0n\r";
        let (answer, typed) = sort(heard);
        let all = Answer {
            kitty: true,
            sixel: true,
            cell: Some((10, 20)),
            itself: true,
        };
        assert_eq!(answer, all);
        assert_eq!(typed, b"hello\x1b[A\r");
        // a terminal that draws nothing, and one that says nothing
        let (answer, typed) = sort(b"\x1b_Gi=31;ENOTSUPPORTED\x1b\\\x1b[?62;22c\x1b[6;0;0t\x1b[0n");
        let nothing = Answer {
            itself: true,
            ..Answer::default()
        };
        assert_eq!((answer, typed), (nothing, Vec::new()));
        assert_eq!(sort(b"\x1bOP\xea\xb0\x80").1, b"\x1bOP\xea\xb0\x80");
    }

    /// As the Herdr app was recorded to answer, in two parts.
    #[test]
    fn what_is_said_of_pictures_is_waited_for_after_the_last_answer() {
        let mut heard = b"\x1b[6;18;8t\x1b[0n".to_vec();
        assert!(!whole(&heard));
        heard.extend(b"\x1b_Gi=31;OK\x1b\\");
        assert!(!whole(&heard));
        heard.extend(b"\x1b[?62;22c");
        assert!(whole(&heard));
        let (answer, typed) = sort(&heard);
        assert!(answer.kitty && typed.is_empty());
        // all others answer in the order they were asked in
        assert!(!whole(b"\x1b[?62;22c\x1b[6;18;8t"));
        assert!(whole(b"\x1b[?62;22c\x1b[6;18;8t\x1b[0n"));
    }
}
