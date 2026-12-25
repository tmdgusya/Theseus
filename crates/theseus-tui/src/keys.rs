//! Keys as they were pressed. `Esc` and, right after it, a key whose code begins with the same
//! byte (`F2` is `ESC O Q`) may be read in one go when the computer is busy. crossterm takes the
//! two bytes for one `Esc` and gives the rest of the second key as letters, which would land in
//! the box. Here they become that key again.

use std::collections::VecDeque;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};

use crate::woke::{Woke, worker};

/// Longest rest of a key: `[24~`.
const REST: usize = 4;
/// How long it takes at most until nobody listens any more.
const STOPS: Duration = Duration::from_millis(100);

/// The thread that reads keys. Without it the bridge cannot go on.
pub(crate) const KEYS: &str = "keys";

/// Reads keys on a thread of its own, so that each is known by when it was pressed, whatever the
/// screen is busy with. Dropped, it leaves the keys that come after to whoever is next.
pub(crate) struct Listener {
    over: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    pub fn new(mut keys: Keys, told: Sender<Woke>) -> io::Result<Listener> {
        let over = Arc::new(AtomicBool::new(false));
        let (ends, to) = (over.clone(), told.clone());
        let listen = move || {
            while !ends.load(Ordering::Relaxed) {
                let heard = match keys.next(STOPS) {
                    Ok(None) => continue,
                    Ok(Some(event)) => Woke::Event(event, Instant::now()),
                    Err(e) => Woke::Deaf(e),
                };
                let deaf = matches!(heard, Woke::Deaf(_));
                if to.send(heard).is_err() || deaf {
                    return;
                }
            }
        };
        Ok(Listener {
            over,
            thread: Some(worker(KEYS, told, listen)?),
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub(crate) struct Keys(VecDeque<Event>);

impl Keys {
    /// Begins with what was typed before anyone listened.
    pub fn after(typed: &[u8]) -> Keys {
        Keys(typed_keys(&String::from_utf8_lossy(typed)))
    }

    /// What happens next, if anything does within `wait`.
    pub fn next(&mut self, wait: Duration) -> io::Result<Option<Event>> {
        if let Some(event) = self.0.pop_front() {
            return Ok(Some(event));
        }
        if !event::poll(wait)? {
            return Ok(None);
        }
        let event = event::read()?;
        if matches!(&event, Event::Key(k) if k.code == KeyCode::Esc) {
            // only what was read together with it
            while self.0.len() < REST && event::poll(Duration::ZERO)? {
                self.0.push_back(event::read()?);
            }
            rejoin(&mut self.0);
        }
        Ok(Some(event))
    }
}

/// The keys whose codes `text` is.
fn typed_keys(mut text: &str) -> VecDeque<Event> {
    let mut keys = VecDeque::new();
    while let Some(c) = text.chars().next() {
        text = &text[c.len_utf8()..];
        let ctrl = |c: u8| KeyEvent::new(KeyCode::Char(c.into()), KeyModifiers::CONTROL);
        let press = match c {
            '\x1b' => match key(text) {
                Some((code, len)) => {
                    text = &text[len..];
                    code.into()
                }
                None => KeyCode::Esc.into(),
            },
            '\r' => KeyCode::Enter.into(),
            '\t' => KeyCode::Tab.into(),
            '\x7f' => KeyCode::Backspace.into(),
            '\x01'..='\x1a' => ctrl(c as u8 - 1 + b'a'),
            c if c.is_control() => continue,
            c => KeyCode::Char(c).into(),
        };
        keys.push_back(Event::Key(press));
    }
    keys
}

/// Puts the key that `events` begin with, as letters, back in one piece.
fn rejoin(events: &mut VecDeque<Event>) {
    let letters: String = events
        .iter()
        .map_while(|e| match e {
            Event::Key(KeyEvent {
                code: KeyCode::Char(c),
                modifiers,
                ..
            }) if (*modifiers - KeyModifiers::SHIFT).is_empty() => Some(*c),
            _ => None,
        })
        .collect();
    let Some((code, len)) = key(&letters) else {
        return;
    };
    events.drain(..len);
    events.push_front(Event::Key(code.into()));
}

/// The key whose code is `ESC` and then what `rest` begins with, and how much of it that is.
fn key(rest: &str) -> Option<(KeyCode, usize)> {
    let mut chars = rest.chars();
    let (lead, next) = (chars.next()?, chars.next()?);
    let code = match (lead, next) {
        ('O' | '[', 'A') => KeyCode::Up,
        ('O' | '[', 'B') => KeyCode::Down,
        ('O' | '[', 'C') => KeyCode::Right,
        ('O' | '[', 'D') => KeyCode::Left,
        ('O' | '[', 'H') => KeyCode::Home,
        ('O' | '[', 'F') => KeyCode::End,
        ('[', 'Z') => KeyCode::BackTab,
        ('O', 'P'..='S') => KeyCode::F(next as u8 - b'P' + 1),
        ('[', '0'..='9') => {
            let (number, _) = rest[1..].split_once('~')?;
            let code = match number.parse().ok()? {
                1 | 7 => KeyCode::Home,
                2 => KeyCode::Insert,
                3 => KeyCode::Delete,
                4 | 8 => KeyCode::End,
                5 => KeyCode::PageUp,
                6 => KeyCode::PageDown,
                n @ 11..=15 => KeyCode::F(n - 10),
                n @ 17..=21 => KeyCode::F(n - 11),
                n @ 23..=24 => KeyCode::F(n - 12),
                _ => return None,
            };
            return Some((code, number.len() + 2));
        }
        _ => return None,
    };
    Some((code, 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(rest: &str) -> Vec<KeyCode> {
        let press = |c| Event::Key(KeyCode::Char(c).into());
        let mut events: VecDeque<Event> = rest.chars().map(press).collect();
        rejoin(&mut events);
        events
            .iter()
            .filter_map(|e| Some(e.as_key_event()?.code))
            .collect()
    }

    #[test]
    fn what_was_typed_early_is_typed() {
        let codes = |text: &str| -> Vec<KeyCode> {
            let keys = Keys::after(text.as_bytes()).0;
            keys.iter()
                .filter_map(|e| Some(e.as_key_event()?.code))
                .collect()
        };
        assert_eq!(
            codes("aB\x7f\x1b[A\x1bOQ\x1b\r"),
            [
                KeyCode::Char('a'),
                KeyCode::Char('B'),
                KeyCode::Backspace,
                KeyCode::Up,
                KeyCode::F(2),
                KeyCode::Esc,
                KeyCode::Enter
            ]
        );
        let quit = Keys::after(b"\x03").0.pop_front().unwrap();
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(quit, Event::Key(ctrl_c));
    }

    #[test]
    fn a_key_read_together_with_esc_is_that_key() {
        assert_eq!(after("OQ"), [KeyCode::F(2)]);
        assert_eq!(
            after("[Aab"),
            [KeyCode::Up, KeyCode::Char('a'), KeyCode::Char('b')]
        );
        assert_eq!(after("[15~"), [KeyCode::F(5)]);
        assert_eq!(after("[24~"), [KeyCode::F(12)]);
        assert_eq!(after("[6~x"), [KeyCode::PageDown, KeyCode::Char('x')]);
        // words are words
        let same = |t: &str| t.chars().map(KeyCode::Char).collect::<Vec<_>>();
        for text in ["", "O", "OK", "[", "[1", "[x]", "[99~"] {
            assert_eq!(after(text), same(text));
        }
    }
}
