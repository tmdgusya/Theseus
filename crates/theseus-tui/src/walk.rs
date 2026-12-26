//! A random walk over the bridge, for tests: whatever is pressed, pasted, resized or written by
//! somebody else, in whatever order, some things always hold. They are checked after every step
//! ([`Walker::check`]), and once more at the end, where every key the footer names must do
//! something and Esc must lead out ([`run`]).
//!
//! A walk is a list of [`Step`]s and nothing else, so it can be written down, run again and cut
//! down to the few steps that matter ([`shortest`]).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::str::FromStr;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::text::Line;
use theseus_lang::Lang;
use theseus_ledger::disguises;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar;

use crate::app::{Choice, DeckKey, LogKey, Prompt, Tui, View};
use crate::attach::spaced;
use crate::is_command;
use crate::model::Item;
use crate::ui::chat::{Spot, column};
use crate::ui::status::Place;
use crate::ui::width;

#[cfg(test)]
mod found;
#[cfg(test)]
mod ship;

// ── chance ──────────────────────────────────────────────────────────────────────

/// Numbers that look random and are the same for the same seed (splitmix64).
#[derive(Debug, Clone)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice(seed)
    }

    pub fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// 0 to `n` - 1.
    pub fn below(&mut self, n: usize) -> usize {
        (self.roll() % n.max(1) as u64) as usize
    }

    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }

    /// Text as people and models write it, and as nobody should.
    pub fn text(&mut self) -> String {
        const PIECES: [&str; 34] = [
            "fix the failing tests",
            "why?",
            "8",
            "라벨을 먼저 살펴 주세요",
            "다시 해줘",
            "한글",
            "한글자모", // letters in parts
            "👨\u{200d}👩\u{200d}👧 family",
            "🇰🇷 flag ❤️ heart 👍🏽",
            "e\u{301}a\u{308}\u{323}o\u{302}",
            "\u{301}alone",
            "tab\there\tand\there",
            "bell\u{7} esc\u{1b}[31m nul\0 del\u{7f} csi\u{9b}2K",
            "rtl \u{202e}txt.exe\u{202c} mark\u{200f} zero\u{200b}width\u{feff}",
            "مرحبا بالعالم שלום",
            "全角文字の長い文章がここに続きます",
            "one\ntwo\n\n\nthree\n",
            "\n",
            " ",
            "   spaces   ",
            "# Heading\n\n- item\n  - deeper **bold** _it_ `code`\n1. one\n",
            "| a | b |\n|---|:-:|\n| 한글 | `x` |\n| long cell with many words in it | 1 |\n",
            "```rust\nfn main() { let x = \"한글\"; }\n\tindented\n```\n",
            "```\nnever closed",
            "> quote\n> > deeper\n\n---\n\n[link](https://example.invalid/a_b?c=d&e) ![pic](no.png \"t\")",
            "![](pic.png)",
            "https://example.invalid/\u{ac00}\u{b098}/very/long/path/that/goes/on/and/on/and/on/and/on.html",
            "**단어(gloss)**를 읽다 **open",
            "/etc/hosts is stale",
            "/",
            "yes",
            "“quoted” ‘words’ … — dash",
            "a\u{ad}soft\u{a0}space\u{2028}line\u{2029}para",
            "<!-- hidden --> <b>html</b> &amp; &#x202e;",
        ];
        if in_korean() {
            return self.korean();
        }
        let mut out = String::new();
        for _ in 0..=self.below(3) {
            if !out.is_empty() {
                out.push(' ');
            }
            match self.below(12) {
                0 => {
                    let long = *self.pick(&["x", "가", "ab ", "👍", "e\u{301}", "\u{301}"]);
                    out.push_str(&long.repeat(1 + self.below(400)));
                }
                1 => (0..self.below(12)).for_each(|_| {
                    let c = char::from_u32(self.below(0x3000) as u32);
                    out.extend(c);
                }),
                _ => out.push_str(self.pick(&PIECES)),
            }
        }
        out
    }

    /// Text with no letter of English in it.
    fn korean(&mut self) -> String {
        const PIECES: [&str; 10] = [
            "실패하는 테스트를 고쳐 주세요",
            "왜요?",
            "8",
            "라벨을 먼저 살펴 주세요",
            "첫째 줄\n둘째 줄\n\n넷째 줄",
            "# 제목\n\n- 하나\n  - 더 깊은 **굵은** 글\n1. 둘\n",
            "| 가 | 나 |\n|---|:-:|\n| 한글 | 표 |\n",
            "**단어**를 읽어요",
            "“따옴표”와 … — 줄표",
            "아주 긴 문장은 한 줄에 다 들어가지 않아서 다음 줄로 넘어가기도 해요",
        ];
        let pieces: Vec<&str> = (0..=self.below(3)).map(|_| *self.pick(&PIECES)).collect();
        pieces.join(" ")
    }

    /// The same on one line and shorter: a title, a button.
    pub fn title(&mut self) -> String {
        let text = self.text();
        let text: Vec<&str> = text.split_whitespace().collect();
        let most = 1 + self.below(90);
        let text: String = text.join(" ").chars().take(most).collect();
        if text.trim().is_empty() {
            if in_korean() { "정리" } else { "Sort it" }.into()
        } else {
            text
        }
    }
}

thread_local! {
    static KOREAN: Cell<bool> = const { Cell::new(false) };
}

/// From now on everything that is written on the ships of this thread is Korean, so that a word of
/// English on the screen is one of the bridge's own.
pub fn write_korean() {
    KOREAN.set(true);
}

fn in_korean() -> bool {
    KOREAN.get()
}

/// Of a text of a ship, the one that is wanted now.
#[cfg(test)]
fn of_both(en: &'static str, ko: &'static str) -> &'static str {
    if in_korean() { ko } else { en }
}

// ── steps ───────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Press(KeyEvent),
    /// Letter by letter.
    Type(String),
    Paste(String),
    Size(u16, u16),
    /// Something happens on the ship ([`Ship::stir`]), and the bridge sees it.
    Ship(u64),
}

const CODES: [(KeyCode, &str); 18] = [
    (KeyCode::Enter, "Enter"),
    (KeyCode::Esc, "Esc"),
    (KeyCode::Up, "Up"),
    (KeyCode::Down, "Down"),
    (KeyCode::Left, "Left"),
    (KeyCode::Right, "Right"),
    (KeyCode::Home, "Home"),
    (KeyCode::End, "End"),
    (KeyCode::PageUp, "PgUp"),
    (KeyCode::PageDown, "PgDn"),
    (KeyCode::Tab, "Tab"),
    (KeyCode::BackTab, "BackTab"),
    (KeyCode::Backspace, "Backspace"),
    (KeyCode::Delete, "Delete"),
    (KeyCode::Insert, "Insert"),
    (KeyCode::Menu, "Menu"),
    (KeyCode::Null, "Null"),
    (KeyCode::CapsLock, "CapsLock"),
];

const MODIFIERS: [(KeyModifiers, &str); 4] = [
    (KeyModifiers::CONTROL, "Ctrl+"),
    (KeyModifiers::ALT, "Alt+"),
    (KeyModifiers::SHIFT, "Shift+"),
    (KeyModifiers::SUPER, "Super+"),
];

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let quoted = |text: &str| serde_json::Value::from(text).to_string();
        match self {
            Step::Press(k) => {
                f.write_str("press ")?;
                for (m, name) in MODIFIERS {
                    if k.modifiers.contains(m) {
                        f.write_str(name)?;
                    }
                }
                match k.code {
                    KeyCode::F(n) => write!(f, "F{n}"),
                    KeyCode::Char(c) => f.write_str(&quoted(&c.to_string())),
                    code => {
                        let name = CODES.iter().find(|(c, _)| *c == code);
                        f.write_str(name.map_or("Null", |(_, n)| n))
                    }
                }
            }
            Step::Type(text) => write!(f, "type {}", quoted(text)),
            Step::Paste(text) => write!(f, "paste {}", quoted(text)),
            Step::Size(w, h) => write!(f, "size {w}x{h}"),
            Step::Ship(n) => write!(f, "ship {n}"),
        }
    }
}

impl FromStr for Step {
    type Err = String;

    fn from_str(line: &str) -> Result<Step, String> {
        let bad = || format!("no step: {line}");
        let (what, rest) = line.trim().split_once(' ').ok_or_else(bad)?;
        let text = |t: &str| serde_json::from_str::<String>(t).map_err(|_| bad());
        Ok(match what {
            "type" => Step::Type(text(rest)?),
            "paste" => Step::Paste(text(rest)?),
            "ship" => Step::Ship(rest.parse().map_err(|_| bad())?),
            "size" => {
                let (w, h) = rest.split_once('x').ok_or_else(bad)?;
                let side = |n: &str| n.parse().map_err(|_| bad());
                Step::Size(side(w)?, side(h)?)
            }
            "press" => {
                let (mut rest, mut with) = (rest, KeyModifiers::NONE);
                for (m, name) in MODIFIERS {
                    if let Some(r) = rest.strip_prefix(name) {
                        (rest, with) = (r, with | m);
                    }
                }
                let code = match CODES.iter().find(|(_, name)| *name == rest) {
                    Some((code, _)) => *code,
                    None if rest.starts_with('"') => {
                        KeyCode::Char(text(rest)?.chars().next().ok_or_else(bad)?)
                    }
                    None => {
                        let n = rest.strip_prefix('F').ok_or_else(bad)?;
                        KeyCode::F(n.parse().map_err(|_| bad())?)
                    }
                };
                Step::Press(KeyEvent::new(code, with))
            }
            _ => return Err(bad()),
        })
    }
}

/// The steps written down in `text`, one a line.
pub fn steps(text: &str) -> Vec<Step> {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.map(|l| l.parse().unwrap()).collect()
}

fn press(code: KeyCode) -> Step {
    Step::Press(KeyEvent::new(code, KeyModifiers::NONE))
}

/// At least `n` steps of a walk, the same for the same dice. `lines`: commands and words that lead
/// somewhere.
pub fn plan(dice: &mut Dice, n: usize, lines: &[&str]) -> Vec<Step> {
    const MOVES: [KeyCode; 14] = [
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Right,
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Down,
        KeyCode::Enter,
        KeyCode::Enter,
        KeyCode::Enter,
        KeyCode::Esc,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::Home,
        KeyCode::End,
    ];
    // where the layout changes, and what people have
    const SIZES: [(u16, u16); 19] = [
        (80, 24),
        (80, 24),
        (120, 40),
        (200, 60),
        (40, 12),
        (39, 12),
        (40, 11),
        (59, 20),
        (60, 19),
        (89, 30),
        (90, 30),
        (56, 14),
        (100, 12),
        (41, 60),
        (300, 100),
        (155, 30),
        (156, 24),
        (170, 40),
        (1, 1),
    ];
    let mut out = Vec::new();
    while out.len() < n {
        match dice.below(20) {
            0..=4 => {
                for _ in 0..=dice.below(4) {
                    out.push(press(*dice.pick(&MOVES)));
                }
            }
            5..=9 => out.push(Step::Ship(dice.roll())),
            10 => out.push(press(KeyCode::F(1 + dice.below(5) as u8))),
            11 => {
                // to a choice, and it
                out.extend((0..=dice.below(4)).map(|_| press(KeyCode::Right)));
                out.push(press(KeyCode::Enter));
            }
            12 | 13 => {
                out.push(Step::Type((*dice.pick(lines)).to_owned()));
                out.extend((!dice.one_in(4)).then(|| press(KeyCode::Enter)));
            }
            14 => {
                let text = dice.text().chars().take(120).collect();
                out.push(Step::Type(text));
                out.extend(dice.one_in(2).then(|| press(KeyCode::Enter)));
            }
            15 => {
                out.push(Step::Paste(dice.text()));
                out.extend(dice.one_in(3).then(|| press(KeyCode::Enter)));
            }
            16 => {
                let edits = [
                    KeyCode::Backspace,
                    KeyCode::Delete,
                    KeyCode::Left,
                    KeyCode::Right,
                    KeyCode::Home,
                    KeyCode::End,
                ];
                out.extend((0..=dice.below(5)).map(|_| press(*dice.pick(&edits))));
            }
            17 => out.push(match dice.below(3) {
                0 => {
                    let side = |dice: &mut Dice, n| 1 + dice.below(n) as u16;
                    Step::Size(side(dice, 300), side(dice, 100))
                }
                _ => {
                    let (w, h) = *dice.pick(&SIZES);
                    Step::Size(w, h)
                }
            }),
            18 => {
                let code = match dice.below(4) {
                    0 => KeyCode::Char(
                        *dice.pick(&['c', 't', 'u', 'e', 'o', 'a', 'w', 'h', 'j', 'z']),
                    ),
                    1 => KeyCode::F(1 + dice.below(12) as u8),
                    _ => dice.pick(&CODES).0,
                };
                let with = dice.pick(&MODIFIERS).0;
                let with = match dice.one_in(4) {
                    true => with | dice.pick(&MODIFIERS).0,
                    false => with,
                };
                out.push(Step::Press(KeyEvent::new(code, with)));
            }
            _ => {
                let key = *dice.pick(&[
                    KeyCode::Tab,
                    KeyCode::BackTab,
                    KeyCode::Backspace,
                    KeyCode::BackTab,
                ]);
                out.push(press(key));
                if key == KeyCode::BackTab && dice.one_in(2) {
                    // it may have asked something
                    out.push(press(*dice.pick(&[KeyCode::Left, KeyCode::Right])));
                    out.push(press(KeyCode::Enter));
                }
            }
        }
    }
    out
}

// ── the ship ────────────────────────────────────────────────────────────────────

/// Something the bridge asked its engine for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    /// Words that went on: a message, a command, an answer.
    Heard(String),
    /// Something that only a pick may do, and what could stand on the button that did it.
    Decided(String, Vec<String>),
}

/// The world around the bridge.
pub trait Ship {
    /// Something happens there; `roll` says what.
    fn stir(&mut self, roll: u64);
    /// What the bridge asked for since the last call.
    fn calls(&mut self) -> Vec<Call>;
    /// Nothing happens there between two steps.
    fn rests(&self) -> bool {
        true
    }
}

/// What is called the same in every language: views, keys, the types of pages and how one goes with
/// another, roles, the two jobs of a model, the words of commands, and programs and formats by name.
const SAME: &[&str] = &[
    "Theseus",
    "World",
    "Chat",
    "Work",
    "History",
    "Knowledge",
    "Models", // views
    "Enter",
    "Esc",
    "Tab",
    "Ctrl",
    "Alt",
    "Shift",
    "PgUp",
    "PgDn",
    "End",
    "Backspace",
    "Vision",
    "Goal",
    "Always",
    "Decision",
    "Principle",
    "Philosophy",
    "Crew",
    "Role",
    "keel",
    "Note",
    "deep",
    "fast",
    "mock", // the model of the tests
    "null",
    "serves",
    "crew",
    "navigator",
    "theseus",
    "fg",
    "all",
    "now",
    "done",
    "drop",
    "reopen",
    "git",
    "API",
    "HTTP",
    "UTF",
    "PDF",
];

// ── the walk ────────────────────────────────────────────────────────────────────

/// A thing that did not hold: what kind it is, and what was there instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    /// After this many steps.
    pub at: usize,
    pub kind: &'static str,
    pub what: String,
}

type Check = Result<(), (&'static str, String)>;

fn fault(kind: &'static str, what: impl Into<String>) -> Check {
    Err((kind, what.into()))
}

pub struct Walker<S> {
    pub tui: Tui,
    pub ship: S,
    term: Terminal<TestBackend>,
    /// The last frame.
    last: Buffer,
    /// Every word the ship heard.
    heard: Vec<String>,
    /// Every row that was ever on the screen, only its letters and digits.
    seen: HashSet<String>,
    /// Every word of English that was typed: it comes back in what is said about it.
    typed: String,
}

/// What was there before a step.
struct Before {
    frame: Buffer,
    /// Everything typed that is kept somewhere, and where.
    words: Vec<(&'static str, String)>,
    typing: bool,
    models: bool,
    /// The question before yolo was open.
    asked: bool,
    line: String,
    /// The choice under the cursor says what the words on the card mean.
    means: bool,
    /// ↑ chooses in the first goal, so it brings nothing back.
    chooses: bool,
    cursors: Vec<(&'static str, String)>,
    /// What whoever scrolled up in the talk has on top.
    reads: Option<Spot>,
    /// The rows of the card in the talk whose words Enter would take.
    takes: Vec<String>,
}

/// The buffer as text, a line for each row.
pub fn shown(buf: &Buffer) -> String {
    let mut out = String::new();
    for y in buf.area.top()..buf.area.bottom() {
        let mut x = buf.area.left();
        while x < buf.area.right() {
            let symbol = bare(buf[(x, y)].symbol());
            out.push_str(symbol);
            x += (width(symbol) as u16).max(1);
        }
        out.truncate(out.trim_end_matches(' ').len());
        out.push('\n');
    }
    out
}

/// A cell's own text, without the link it may lead to.
fn bare(symbol: &str) -> &str {
    let Some(rest) = symbol.strip_prefix("\x1b]8;;") else {
        return symbol;
    };
    let inner = rest.split_once("\x1b\\").map_or(rest, |(_, inner)| inner);
    inner.strip_suffix("\x1b]8;;\x1b\\").unwrap_or(inner)
}

/// Only what counts to find words again: letters and digits.
fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

impl<S: Ship> Walker<S> {
    pub fn new(tui: Tui, ship: S) -> Walker<S> {
        let term = Terminal::new(TestBackend::new(80, 24)).expect("a test terminal");
        Walker {
            tui,
            ship,
            term,
            last: Buffer::default(),
            heard: Vec::new(),
            seen: HashSet::new(),
            typed: String::new(),
        }
    }

    /// The last frame.
    pub fn frame(&self) -> &Buffer {
        &self.last
    }

    pub fn draw(&mut self) {
        let mut drawn = self.term.draw(|f| self.tui.render(f));
        if self.tui.chat.glides.take().is_some() {
            // a jump is looked at where it ends
            self.tui.chat.seen = self.tui.chat.at;
            drawn = self.term.draw(|f| self.tui.render(f));
        }
        self.last = drawn.expect("a test terminal draws").buffer.clone();
        // what stands beside the talk is no part of its rows
        let mut talk = self.last.clone();
        if self.tui.place == Place::Panel {
            let area = talk.area;
            let beside = area.positions();
            let beside = beside.filter(|p| p.x >= column(area).right());
            beside.for_each(|p| talk[p].reset());
        }
        self.seen.extend(shown(&talk).lines().map(letters));
    }

    fn small(&self) -> bool {
        let area = self.frame().area;
        area.height < 12 || area.width < 40
    }

    /// Does `step` and checks what must hold after it. `false`: the bridge was quit.
    fn take(&mut self, step: &Step) -> Result<bool, (&'static str, String)> {
        let before = self.before();
        let mut goes = true;
        match step {
            Step::Press(k) => {
                self.typed.extend(k.code.as_char());
                goes = self.tui.key(*k);
            }
            Step::Type(text) => {
                self.typed.push_str(text);
                for c in text.chars().filter(|c| !c.is_control()) {
                    self.type_letter(c)?;
                }
            }
            Step::Paste(text) => self.tui.paste(text),
            Step::Size(w, h) => {
                self.term.backend_mut().resize(*w, *h);
                self.tui.touch();
            }
            Step::Ship(roll) => {
                self.ship.stir(*roll);
                self.tui.refresh();
            }
        }
        if !goes {
            return Ok(false);
        }
        self.tui.refresh_if_due();
        self.draw();
        let calls = self.ship.calls();
        for call in &calls {
            let words = match call {
                Call::Heard(words) => words,
                Call::Decided(words, _) => words,
            };
            self.heard.push(words.clone());
        }
        self.decided(step, &before, &calls)?;
        self.kept(step, &before, &calls)?;
        self.steady(step, &before)?;
        self.check()?;
        Ok(true)
    }

    /// A letter goes into the box, on every view.
    fn type_letter(&mut self, c: char) -> Check {
        if disguises(c) {
            return Ok(());
        }
        let was = self.tui.console.line.text.clone();
        let models = self.tui.connect.is_open();
        self.tui
            .key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        let now = &self.tui.console.line.text;
        if !models && (now.chars().count() <= was.chars().count() || !now.contains(c)) {
            return fault(
                "a letter did not reach the box",
                format!("{c:?} after {was:?}"),
            );
        }
        Ok(())
    }

    fn before(&self) -> Before {
        let tui = &self.tui;
        Before {
            frame: self.frame().clone(),
            words: self.words(),
            typing: tui.typing(),
            models: tui.connect.is_open(),
            asked: tui.before_yolo.asking.is_some(),
            line: tui.console.line.text.clone(),
            means: matches!(tui.chat.pick, Some(Choice::Verdict(_, false))),
            chooses: !tui.goal_choices().is_empty(),
            cursors: self.cursors(),
            reads: self.reads(),
            takes: {
                let on_screen = |line: &Line| {
                    let mut row = Buffer::empty(Rect::new(0, 0, 400, 1));
                    row.set_line(0, 0, line, 400);
                    shown(&row)
                };
                let page = tui.work_open().and_then(|t| tui.sessions.get(&t));
                let read = match page {
                    Some(page) => Some(&page.read),
                    None => (tui.view == View::Chat).then_some(&tui.chat.read),
                };
                let rows = read.map_or(&[][..], |r| &r.taken);
                rows.iter().map(on_screen).collect()
            },
        }
    }

    /// What stands on top of the talk for whoever scrolled up in it.
    fn reads(&self) -> Option<Spot> {
        let chat = &self.tui.chat;
        let up = self.tui.view == View::Chat && chat.top.is_some();
        let above = chat.spots.iter().rfind(|(_, row)| *row <= chat.at);
        above.filter(|_| up).map(|(spot, _)| *spot)
    }

    /// Everything the sovereign typed that did not go out yet, and where it is.
    fn words(&self) -> Vec<(&'static str, String)> {
        let tui = &self.tui;
        let mut out = vec![("the box", tui.console.line.text.clone())];
        out.extend(tui.drafts.values().map(|d| ("a draft", d.clone())));
        out.extend(tui.held.iter().map(|h| ("a card", h.words.clone())));
        let reworded = tui.first_goal.as_ref().and_then(|f| f.reworded.clone());
        out.extend(reworded.map(|w| ("a new wording", w)));
        let doubt = tui.first_goal.as_ref().and_then(|f| f.doubt.clone());
        out.extend(doubt.map(|w| ("words that may be an answer", w)));
        out.extend(tui.unseen().map(|(w, _)| ("a message with a picture", w)));
        out
    }

    /// What the cursor of each list is on, by what it is and not by its row.
    fn cursors(&self) -> Vec<(&'static str, String)> {
        let tui = &self.tui;
        let mut out = Vec::new();
        if tui.connect.is_open() {
            let listed = tui.listed();
            let at = tui.connect.pick.min(listed.len().saturating_sub(1));
            out.extend(listed.get(at).map(|l| ("models", l.name())));
            return out;
        }
        // before the first arrow the cursor is on the first row, whichever that is
        let rows = tui.deck_rows();
        if tui.view == View::Deck && tui.deck.is_some_and(|k| rows.contains(&k)) {
            out.extend(self.deck_at().map(|key| ("work", format!("{key:?}"))));
        }
        let rows = tui.world_rows();
        if let Some(row) = rows
            .get(tui.world_index(&rows))
            .filter(|_| tui.world.at.is_some())
        {
            out.push(("knowledge", format!("{:?}", crate::app::world_key(row))));
        }
        out
    }

    fn deck_at(&self) -> Option<DeckKey> {
        self.tui.deck_at(&self.tui.deck_rows())
    }

    // ── what must hold ──────────────────────────────────────────────────────────

    /// Only Enter on what is marked decides, and it decides what stands there.
    fn decided(&self, step: &Step, before: &Before, calls: &[Call]) -> Check {
        for call in calls {
            let Call::Decided(what, words) = call else {
                continue;
            };
            let enter = matches!(step, Step::Press(k) if k.code == KeyCode::Enter);
            if !enter {
                return fault("decided without Enter", format!("{what} at {step}"));
            }
            // that question has an Enter of its own, whatever is in the box
            if before.typing && !before.asked {
                if is_command(before.line.trim()) || before.models {
                    continue;
                }
                return fault(
                    "typed words decided",
                    format!("{what} by {:?}", before.line),
                );
            }
            if before.models {
                continue;
            }
            // a mark that no cell holds by itself is on the button and not in the frame
            let cells = |w: &str| {
                let mut w = letters(w);
                w.retain(|c| c.width() != Some(0));
                w
            };
            let marked = cells(&marked(&self.tui, &before.frame));
            let on_it = |w: &String| {
                let w = cells(w);
                !marked.is_empty() && w.starts_with(&marked)
                    || w.is_empty() && !self.marks(&before.frame).is_empty()
            };
            // nobody can mean words that never were on the screen
            if let Some(new) = (before.takes.iter()).find(|row| !self.seen.contains(&letters(row)))
            {
                return fault(
                    "decided on words that were not shown",
                    format!("{what}: {new:?}"),
                );
            }
            if !words.iter().any(on_it) {
                return fault(
                    "decided what was not marked",
                    format!("{what}: marked is {marked:?}, not one of {words:?}"),
                );
            }
        }
        Ok(())
    }

    fn marks(&self, frame: &Buffer) -> Vec<Position> {
        let ink = self.tui.ink();
        let area = frame.area;
        area.positions()
            .filter(|p| frame[*p].fg == ink.bg && frame[*p].bg == ink.ink)
            .collect()
    }

    /// What was typed is in the box, set aside, on a card, sent, or on the screen as said.
    fn kept(&self, step: &Step, before: &Before, calls: &[Call]) -> Check {
        let edits = matches!(step, Step::Press(k) if matches!(k.code, KeyCode::Backspace | KeyCode::Delete));
        // to enter yolo takes no words along
        let decided = !before.asked && calls.iter().any(|c| matches!(c, Call::Decided(..)));
        let mut now: Vec<String> = self.words().into_iter().map(|(_, w)| w).collect();
        let opener = self.tui.opener.iter();
        now.extend(opener.flat_map(|o| o.before.iter().chain([&o.words]).cloned()));
        now.extend(self.tui.console.wiped.clone());
        now.extend(
            self.tui
                .console
                .asides
                .iter()
                .map(|a| a.text.en().to_owned()),
        );
        now.extend(self.heard.iter().cloned());
        let now: Vec<String> = now.iter().map(|w| letters(&spaced(w))).collect();
        let typed = match step {
            Step::Type(_) | Step::Paste(_) => true,
            Step::Press(k) => matches!(k.code, KeyCode::Char(_)),
            _ => false,
        };
        for (place, words) in &before.words {
            // the message before `/models` waits, and that word is done
            let words = words.trim_end().strip_suffix("/models").unwrap_or(words);
            let what = letters(&spaced(words));
            // a word that names a choice is one, and a command is done
            let names = |l: &Lang| [l.first.skip, l.first.over, l.first.connect];
            let named = (Lang::ALL.iter().flat_map(names)).any(|name| letters(name) == what)
                || crate::questions::agrees(words);
            let command = is_command(words.trim());
            if before.chooses
                && *place == "the box"
                && matches!(step, Step::Press(k) if k.code == KeyCode::Esc || k.modifiers.contains(KeyModifiers::CONTROL))
            {
                continue; // cleared, and said so
            }
            if what.is_empty() || named || command || edits && *place == "the box" {
                continue;
            }
            // a question that was decided takes the draft of another answer along
            if decided && *place == "a draft" {
                continue;
            }
            if decided && *place == "a card" && before.means {
                continue;
            }
            // new letters may stand between the old ones
            let there = |n: &String| {
                let mut n = n.chars();
                n.as_str().contains(&what) || typed && what.chars().all(|c| n.any(|m| m == c))
            };
            if !now.iter().any(there) {
                return fault(
                    "typed words are gone",
                    format!("{words:?} from {place} at {step}"),
                );
            }
        }
        Ok(())
    }

    /// News never moves a cursor onto something else, nor the talk away from what is read there.
    fn steady(&self, step: &Step, before: &Before) -> Check {
        if !matches!(step, Step::Ship(_)) || before.models != self.tui.connect.is_open() {
            return Ok(());
        }
        let chat = &self.tui.chat;
        let there = |spot: &Spot| chat.spots.iter().any(|(s, _)| s == spot);
        let end = chat.at + chat.height >= chat.rows;
        if let (Some(was), Some(now)) = (before.reads.filter(there), self.reads())
            && was != now
            && !end
        {
            return fault("news moved the talk", format!("from {was:?} to {now:?}"));
        }
        let now = self.cursors();
        for (list, was) in &before.cursors {
            let there = match *list {
                "models" => self.tui.listed().iter().any(|l| l.name() == *was),
                "work" => {
                    let rows = self.tui.deck_rows();
                    rows.iter().any(|k| format!("{k:?}") == *was)
                }
                _ => {
                    let rows = self.tui.world_rows();
                    let mut keys = rows.iter().map(crate::app::world_key);
                    keys.any(|k| format!("{k:?}") == *was)
                }
            };
            let is = now.iter().find(|(l, _)| l == list).map(|(_, k)| k);
            if there && is.is_some_and(|k| k != was) {
                return fault(
                    "news moved the cursor",
                    format!("of {list} from {was} to {}", is.unwrap_or(was)),
                );
            }
        }
        Ok(())
    }

    /// What holds on every screen.
    pub fn check(&mut self) -> Check {
        self.cells()?;
        self.arrived()?;
        self.same_again()?;
        let boundary = |text: &str, cursor: usize| {
            let at = text
                .char_indices()
                .nth(cursor)
                .map_or(text.len(), |(i, _)| i);
            let mut edges = text.grapheme_indices(true).map(|(i, _)| i);
            at == text.len() || edges.any(|i| i == at)
        };
        let typed = match self.tui.connect.is_open() {
            true => &self.tui.connect.typed,
            false => &self.tui.console.line,
        };
        if !boundary(&typed.text, typed.cursor) {
            return fault(
                "the cursor is inside a character",
                format!("{:?} at {}", typed.text, typed.cursor),
            );
        }
        if self.small() {
            return Ok(());
        }
        self.box_and_cursor()?;
        self.speaks_one_language()?;
        self.hints_in_sight()?;
        self.body()?;
        self.told_once()?;
        self.pick_in_sight()?;
        self.drafts_lead_back()?;
        self.counts()
    }

    /// Nothing a terminal would obey, and no half of a wide character.
    fn cells(&self) -> Check {
        let buf = self.frame();
        for p in buf.area.positions() {
            let whole = buf[p].symbol();
            let symbol = bare(whole);
            let at = format!("{symbol:?} at {},{}", p.x, p.y);
            if symbol
                .chars()
                .any(|c| disguises(c) || c == '\n' || c == '\t')
            {
                return fault("a control character is drawn", at);
            }
            if whole != symbol {
                let to = whole.trim_start_matches("\x1b]8;;");
                let to = to.split_once("\x1b\\").map_or("", |(to, _)| to);
                if to.chars().any(|c| c.is_control() || c == ' ') {
                    return fault("a link could break out", format!("{to:?}"));
                }
            }
            if width(symbol) > 1 {
                let right = p.x + width(symbol) as u16 - 1;
                if right >= buf.area.right() {
                    return fault("half a character at the edge", at);
                }
                for x in p.x + 1..=right {
                    let under = bare(buf[(x, p.y)].symbol());
                    if !matches!(under, "" | " ") {
                        return fault(
                            "something lies under a wide character",
                            format!("{under:?} under {at}"),
                        );
                    }
                }
            }
        }
        Ok(())
    }

    /// The terminal shows the frame: nothing of the one before is left.
    fn arrived(&self) -> Check {
        let (there, buf) = (self.term.backend().buffer(), self.frame());
        let mut under = 0;
        for p in buf.area.positions() {
            if p.x == 0 {
                under = 0;
            }
            if under > 0 {
                under -= 1; // beneath a wide character, which wrote over it
                continue;
            }
            under = width(bare(buf[p].symbol())).saturating_sub(1);
            if there[p] != buf[p] {
                let what = format!("{:?} for {:?} at {p}", there[p], buf[p]);
                return fault("something of the last frame is left", what);
            }
        }
        Ok(())
    }

    /// The same state is the same picture, also on a terminal that shows nothing yet.
    fn same_again(&mut self) -> Check {
        if self.tui.motion || self.tui.pictures.pending() || !self.ship.rests() {
            return Ok(());
        }
        let was = self.frame().clone();
        let area = was.area;
        let marks = self.tui.fresh.clone();
        let mut fresh =
            Terminal::new(TestBackend::new(area.width, area.height)).expect("a test terminal");
        let drawn = fresh.draw(|f| self.tui.render(f));
        let now = drawn.expect("a test terminal draws").buffer;
        self.tui.fresh = marks;
        // a second may go by between the two: how long work has taken is another then
        let but_time = |buf: &Buffer| {
            let mut text = shown(buf);
            text.retain(|c| !c.is_ascii_digit() && c != ' ');
            text
        };
        if *now != was && (shown(now) == shown(&was) || but_time(now) != but_time(&was)) {
            let differ = area.positions().find(|p| now[*p] != was[*p]);
            let row = |buf: &Buffer| {
                let y = differ.map_or(0, |p| p.y);
                shown(buf).lines().nth(y.into()).unwrap_or("").to_owned()
            };
            return fault(
                "drawn again it looks different",
                format!("{differ:?}\n{}\n{}", row(&was), row(now)),
            );
        }
        Ok(())
    }

    /// The box is there, whole, with the cursor in it, behind the letter it stands behind.
    fn box_and_cursor(&mut self) -> Check {
        let buf = self.last.clone();
        let at = self
            .term
            .get_cursor_position()
            .expect("a test terminal has a cursor");
        let area = buf.area;
        let is = |x: u16, y: u16, s: &str| buf.cell((x, y)).is_some_and(|c| c.symbol() == s);
        let foot = (area.top()..area.bottom())
            .rev()
            .find(|y| (0..area.width.min(120)).any(|x| is(x, *y, "┗")));
        let Some(foot) = foot else {
            return fault("there is no box", "");
        };
        let left = (0..area.width).find(|x| is(*x, foot, "┗")).unwrap_or(0);
        let right = (0..area.width).rev().find(|x| is(*x, foot, "┛"));
        let Some(right) = right else {
            return fault("the box has no corner", "");
        };
        if foot + 1 >= area.bottom() {
            return fault("the box lies on the footer", "");
        }
        let head = (area.top()..foot).rev().find(|y| is(right, *y, "┓"));
        let Some(head) = head else {
            return fault("the box has no top", "");
        };
        for y in head + 1..foot {
            if !is(left, y, "┃") || !is(right, y, "┃") {
                return fault("the box is broken", format!("row {y}"));
            }
        }
        // a space that ends a full row hangs in the free column beside the frame
        let inside = at.y > head && at.y < foot && at.x >= left + 4 && at.x < right;
        if !inside {
            return fault(
                "the cursor is outside the box",
                format!("{at:?}, the box is {left},{head} to {right},{foot}"),
            );
        }
        if self.tui.connect.is_open() {
            return Ok(());
        }
        let line = &self.tui.console.line;
        let cut = line.text.char_indices().nth(line.cursor);
        let cut = cut.map_or(line.text.len(), |(i, _)| i);
        if !line.text.is_char_boundary(cut) {
            return Ok(());
        }
        let (before, after) = line.text.split_at(cut);
        let seen = |g: &&str| {
            width(g) > 0
                && !g
                    .chars()
                    .any(|c| c.is_whitespace() || disguises(c) || c == '\u{a0}')
        };
        if let Some(g) = before.graphemes(true).next_back().filter(seen)
            && at.x > left + 4
        {
            let x = at.x.saturating_sub(width(g) as u16);
            if buf[(x, at.y)].symbol() != g {
                return fault(
                    "the cursor is not behind its letter",
                    format!(
                        "{g:?} is not at {x},{}; {:?} is",
                        at.y,
                        buf[(x, at.y)].symbol()
                    ),
                );
            }
        }
        if let Some(g) = after.graphemes(true).next().filter(seen)
            && buf[(at.x, at.y)].symbol() != g
        {
            return fault(
                "the cursor is not on its letter",
                format!(
                    "{g:?} is not at {at:?}; {:?} is",
                    buf[(at.x, at.y)].symbol()
                ),
            );
        }
        Ok(())
    }

    /// Where everything written is Korean, so is what the bridge says, but for the names that are
    /// the same in every language: of its views and modes, of keys, commands, files and records.
    fn speaks_one_language(&self) -> Check {
        if !in_korean() || self.tui.lang != Lang::Ko {
            return Ok(());
        }
        let text = shown(self.frame());
        let commit = |word: &str| word.len() >= 7 && word.chars().all(|c| c.is_ascii_hexdigit());
        // what a script calls
        let call = |word: &str| {
            let parts = word.split_once('.');
            parts.is_some_and(|(of, name)| {
                let letters = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase());
                letters(of) && letters(name)
            })
        };
        let names_a_thing = |word: &str| {
            commit(word)
                || call(word)
                || word.contains(['/', '_', '<', '`', '@'])
                || word.contains(".md")
                || word.contains(".toml")
                || word.starts_with("--")
                || word.ends_with('…')
        };
        // a page's header is shown as it is written
        let header = |row: &&str| {
            let row = row.trim_start_matches(|c: char| !c.is_ascii_alphabetic());
            let key = row.split_once(':').map(|(key, _)| key);
            key.is_some_and(|k| k.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
        };
        let typing = self.tui.typing() || self.tui.connect.is_open();
        let in_box = |row: &&str| typing && row.trim_start().starts_with('┃');
        let waiting = self.words();
        let typed = |w: &str| {
            self.typed.contains(w)
                || self.heard.iter().any(|said| said.contains(w))
                || waiting.iter().any(|(_, said)| said.contains(w))
        };
        let commands = self.tui.all_commands(Lang::Ko);
        let named = |w: &str| {
            commands
                .iter()
                .any(|(line, _)| line.split(' ').any(|c| c == w))
                || theseus_ledger::Mode::ALL.iter().any(|m| m.as_str() == w)
                || crate::art::PALETTES.iter().any(|p| p.name == w)
        };
        // what goes after a command belongs to it
        let mut command = false;
        for row in text.lines().filter(|row| !header(row) && !in_box(row)) {
            let words = row
                .split_whitespace()
                .filter(|w| w.contains(char::is_alphanumeric));
            let words = words.filter(|w| {
                let of_it = std::mem::replace(&mut command, w.starts_with('/'));
                !of_it && !names_a_thing(w)
            });
            let words = words.flat_map(|w| w.split(|c: char| !c.is_ascii_alphabetic()));
            let ours = |w: &&str| w.len() > 1 && !SAME.contains(w) && !named(w) && !typed(w);
            if let Some(word) = { words }.find(ours) {
                return fault("English on a Korean bridge", format!("{word} in {row:?}"));
            }
        }
        Ok(())
    }

    /// Another language pushes no key out of the footer that English has room for.
    fn hints_in_sight(&mut self) -> Check {
        let w = self.frame().area.width;
        if w < 60 {
            return Ok(()); // narrower than any window people work in
        }
        let was = self.tui.lang;
        let mut keys = |lang| {
            self.tui.lang = lang;
            self.tui.hints_shown(w)
        };
        let english = keys(Lang::En);
        let lost = Lang::ALL.into_iter().find_map(|lang| {
            let there = keys(lang);
            let lost = english.iter().find(|key| !there.contains(key))?;
            Some(format!("{lost} in {lang:?} at {w}"))
        });
        self.tui.lang = was;
        lost.map_or(Ok(()), |lost| fault("a key is pushed out", lost))
    }

    /// No view shows an empty frame.
    fn body(&self) -> Check {
        let buf = self.frame();
        if self.tui.cast_off.is_some() {
            return Ok(());
        }
        let text = shown(buf);
        let rows: Vec<&str> = text.lines().collect();
        let top = rows.iter().position(|r| r.starts_with("────"));
        let foot = rows.iter().rposition(|r| r.trim_start().starts_with('┏'));
        let (Some(top), Some(foot)) = (top, foot) else {
            return Ok(());
        };
        if foot <= top + 1 {
            return Ok(());
        }
        let ink = rows[top + 1..foot].iter().any(|r| !letters(r).is_empty());
        if !ink {
            return fault("a view shows nothing", format!("{:?}", self.tui.view));
        }
        Ok(())
    }

    /// What is under way is told in one place: beside the talk, in the line above the box, or in
    /// the header. The line has a row of its own and lies over nothing.
    fn told_once(&self) -> Check {
        let (tui, buf) = (&self.tui, self.frame());
        let wide = tui.connect.is_open()
            || tui.at_home()
            || tui.cast_off.is_some()
            || tui.first_goal.as_ref().is_some_and(|f| f.globe.is_some());
        if wide {
            return Ok(());
        }
        let area = buf.area;
        let col = column(area);
        let row = |y: u16, from: u16, to: u16| -> String {
            let row = (from..to).map(|x| bare(buf[(x, y)].symbol()));
            row.collect::<String>().trim_end().to_owned()
        };
        let head = row(area.y, area.x, area.right());
        let t = &tui.lang.view;
        let state = [t.working(&tui.working()), t.wants_you(tui.needs_you())];
        let state = state.iter().any(|s| letters(&head).ends_with(&letters(s)));
        let mut beside = (area.y + 1..area.bottom()).map(|y| row(y, col.right(), area.right()));
        // a narrow window has no margin to spare
        let beside = area.width >= 60 && beside.any(|r| !r.is_empty());
        let at = format!("{:?}\n{head}", tui.place);
        let twice = match tui.place {
            Place::Panel => state || area.width < 156,
            Place::Line => state || beside,
            Place::Header => beside,
        };
        if twice {
            return fault("what is under way is told twice", at);
        }
        if tui.place != Place::Line {
            let told = tui.needs_you() == 0 || beside || state;
            return match told {
                true => Ok(()),
                false => fault("nothing tells what waits", at),
            };
        }
        let corner = |y: &u16| buf[(col.right() - 1, *y)].symbol() == "┓";
        let Some(top) = (area.y..area.bottom()).rev().find(corner) else {
            return Ok(());
        };
        if !tui.commands().is_empty() {
            return Ok(()); // the list of commands lies over both
        }
        // the question before yolo stands between the line and the box
        let boxed = area.bottom() - 1 - top;
        let top = top - tui.before_yolo_height(area, boxed);
        let signs = ["⚑", "✗", "█", "▒", "░"];
        let line = row(top - 1, col.x, col.right());
        if !signs.iter().any(|s| line.starts_with(s)) {
            return fault("the line is not there", format!("{line:?}"));
        }
        let above = row(top - 2, col.x, col.right());
        let whole =
            above == "│" || above.contains("↓ ") && letters(&above).ends_with(&letters(t.latest));
        if tui.view == View::Chat && tui.goal_choices().is_empty() && !whole {
            return fault(
                "the line lies over the talk",
                format!("{above:?}\n{line:?}"),
            );
        }
        Ok(())
    }

    /// What Enter acts on is marked on the screen.
    fn pick_in_sight(&self) -> Check {
        let tui = &self.tui;
        if tui.connect.is_open() {
            return Ok(());
        }
        let picked = if let Some(a) = &tui.before_yolo.asking {
            let whole = a.whole.get() == Some(true);
            a.pick.filter(|_| whole).map(|p| format!("yolo {p}"))
        } else if tui.typing() || tui.sheet().is_some() {
            None
        } else {
            match tui.view {
                View::Chat if !tui.goal_choices().is_empty() => {
                    let opener = tui.opener.as_ref().and_then(|o| o.pick);
                    let goal = tui.first_goal.as_ref().and_then(|f| f.pick);
                    opener.or(goal).map(|p| format!("choice {p}"))
                }
                // an example is marked with `›`
                View::Chat if tui.at_home() => None,
                View::Chat => {
                    let live = tui.choices();
                    let pick = tui.chat.pick.filter(|p| live.contains(p));
                    pick.map(|p| format!("{p:?}"))
                }
                View::Deck => {
                    let choices = match self.deck_at() {
                        Some(DeckKey::Petition(p)) => tui.deck_choices(p),
                        Some(DeckKey::Proposal(p)) => tui
                            .proposal(p)
                            .map_or_else(Vec::new, |p| tui.change_choices(p)),
                        Some(DeckKey::Work(task)) => tui.work_acts(task),
                        _ => Vec::new(),
                    };
                    let answer = tui.answer.filter(|a| choices.iter().any(|(c, _)| c == a));
                    answer.map(|a| format!("{a:?}"))
                }
                _ => None,
            }
        };
        if let Some(picked) = picked
            && self.marks(self.frame()).is_empty()
            // Enter brings it into sight first, and the footer says so
            && !(tui.chat.hidden
                && (tui.notice.is_some() || shown(self.frame()).contains(&format!("Enter {}", tui.lang.keys.show_it))))
        {
            return fault("what is picked is not in sight", picked);
        }
        Ok(())
    }

    /// Words set aside belong to something that is still there to come back to.
    fn drafts_lead_back(&self) -> Check {
        let tui = &self.tui;
        if tui.typing() || tui.console.wiped.is_some() {
            return Ok(()); // it comes back once the box is free
        }
        for prompt in tui.drafts.keys() {
            let there = match prompt {
                Prompt::Say => tui.console.prompt != Prompt::Say,
                // on its page
                Prompt::About(t) => tui.snap.task(*t).is_some(),
                Prompt::Discuss(p) | Prompt::Answer(p) => tui.snap.waits(*p),
                Prompt::Reject(p) | Prompt::DiscussChange(p) => tui.proposal(*p).is_some(),
                Prompt::Correct(e) => tui.snap.log.iter().any(|x| x.id == *e),
                Prompt::Change(_) => tui.first_goal_open().is_some(),
            };
            if !there {
                return fault("a draft has no way back", format!("{prompt:?}"));
            }
        }
        Ok(())
    }

    /// The numbers of the header are those of the lists.
    fn counts(&self) -> Check {
        let tui = &self.tui;
        let rows = tui.deck_rows();
        let waits = rows.iter().filter(|k| match k {
            DeckKey::Petition(_) => true,
            DeckKey::Proposal(p) => !tui.writing(*p),
            _ => false,
        });
        let waits = waits.count();
        if tui.needs_you() != waits {
            return fault(
                "the header counts wrong",
                format!("{} for {waits}", tui.needs_you()),
            );
        }
        if let Some(LogKey::Entry(id)) = &tui.log.entry
            && tui.view == View::Log
            && !tui.snap.log.iter().any(|e| e.id == *id)
        {
            return fault("the log's cursor is on nothing", format!("{id}"));
        }
        let watches = tui.watches();
        if tui.view == View::Log
            && tui.sheet().is_none()
            && !self.small()
            && let Some(day) = tui.watch_index(&watches)
            && let Some(Item::Entry(i)) = tui.item_at(&watches[day])
            && tui.log.cite > tui.last_cite(i)
        {
            return fault("a citation is chosen that does not show", format!("{i}"));
        }
        for g in watches.iter() {
            for item in &g.items {
                let there = match item {
                    Item::Entry(i) => *i < tui.snap.log.len(),
                    Item::Change(k) => *k < tui.git.changes.len(),
                    Item::Ended(k) => *k < tui.snap.ended.len(),
                };
                if !there {
                    return fault("a watch holds what is not there", "");
                }
            }
        }
        Ok(())
    }

    /// Esc, pressed often enough, always ends in the talk with nothing open.
    fn way_out(&mut self) -> Check {
        const PRESSES: usize = 40;
        for _ in 0..PRESSES {
            let tui = &self.tui;
            let out = tui.view == View::Chat
                && !tui.connect.is_open()
                && tui.before_yolo.asking.is_none()
                && !tui.typing()
                && tui.sheet().is_none()
                && tui.chat.pick.is_none()
                // offered below the talk, it gives way to a card and is not on screen then
                && tui.opener.as_ref().is_none_or(|o| o.offered && !tui.choices().is_empty());
            if out {
                return Ok(());
            }
            self.take(&press(KeyCode::Esc))?;
            // a real engine needs a moment to end an answer
            if self.tui.speaking.is_some() {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        let tui = &self.tui;
        fault(
            "Esc does not lead out",
            format!(
                "{:?}, typing {}, {:?}",
                tui.view,
                tui.typing(),
                tui.console.prompt
            ),
        )
    }

    /// The keys the footer names now, as steps, each with its words.
    fn named_keys(&self) -> Vec<(String, Vec<Step>)> {
        if self.small() || self.tui.notice.is_some() {
            return Vec::new();
        }
        let foot = shown(self.frame());
        let foot = foot.lines().last().unwrap_or("").to_owned();
        // on a list of one row there is nowhere to move
        let one = self.tui.view == View::Deck && self.tui.deck_rows().len() < 2;
        let keys = self.tui.keys().into_iter();
        let lang = self.tui.lang;
        let keys = keys.filter(|(_, what)| !(one && what == lang.keys.go));
        // what it says is there already
        let said = shown(self.frame()).contains(lang.conn.nothing_typed);
        let keys = keys.filter(|(_, what)| !(said && what == lang.conn.store));
        let keys = keys.filter(|(key, what)| foot.contains(&format!("{key} {what}")));
        keys.filter_map(|(key, what)| {
            let press = |codes: &[KeyCode]| codes.iter().map(|c| press(*c)).collect();
            let steps: Vec<Step> = match key.as_str() {
                "Enter" => press(&[KeyCode::Enter]),
                "Esc" => press(&[KeyCode::Esc]),
                "←→" => press(&[KeyCode::Left, KeyCode::Right]),
                "↑↓" => press(&[KeyCode::Up, KeyCode::Down]),
                "→" => press(&[KeyCode::Right]),
                "←" => press(&[KeyCode::Left]),
                "PgUp PgDn" => press(&[KeyCode::PageUp, KeyCode::PageDown]),
                "PgDn" => press(&[KeyCode::PageDown]),
                "End" => press(&[KeyCode::End]),
                "Backspace" => press(&[KeyCode::Backspace]),
                "Tab" => press(&[KeyCode::Tab]),
                "Shift+Tab" => press(&[KeyCode::BackTab]),
                "F3" => press(&[KeyCode::F(3)]),
                "Alt+Enter" => vec![Step::Press(KeyEvent::new(
                    KeyCode::Enter,
                    KeyModifiers::ALT,
                ))],
                "Ctrl+O" => vec![Step::Press(KeyEvent::new(
                    KeyCode::Char('o'),
                    KeyModifiers::CONTROL,
                ))],
                "Ctrl+E" => vec![Step::Press(KeyEvent::new(
                    KeyCode::Char('e'),
                    KeyModifiers::CONTROL,
                ))],
                _ => return None,
            };
            Some((format!("{key} {what}"), steps))
        })
        .collect()
    }
}

/// What stands on the marked cells of a frame.
fn marked(tui: &Tui, frame: &Buffer) -> String {
    let ink = tui.ink();
    let cells = frame.area.positions();
    let cells = cells.filter(|p| frame[*p].fg == ink.bg && frame[*p].bg == ink.ink);
    cells.map(|p| bare(frame[p].symbol())).collect()
}

// ── a whole walk ────────────────────────────────────────────────────────────────

thread_local! {
    /// What the last panic of this thread said, while a walk listens.
    static SAID: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Lets walks end in a panic without a word on the terminal; other threads and tests keep theirs.
fn listen() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let heard = SAID.with_borrow_mut(|said| match said {
                Some(said) => {
                    *said = info.to_string();
                    true
                }
                None => false,
            });
            if !heard {
                hook(info);
            }
        }));
    });
}

/// Runs `f`; a panic is a fault.
fn guarded<T>(
    f: impl FnOnce() -> Result<T, (&'static str, String)>,
) -> Result<T, (&'static str, String)> {
    listen();
    SAID.set(Some(String::new()));
    let done = catch_unwind(AssertUnwindSafe(f));
    let said = SAID.take().unwrap_or_default();
    done.unwrap_or_else(|_| Err(("it panicked", said)))
}

/// Walks `steps` on a new ship; `Ok` tells how many were taken before it was quit.
fn walk<S: Ship>(
    make: &dyn Fn() -> Walker<S>,
    steps: &[Step],
) -> Result<(Walker<S>, usize), Fault> {
    let mut walker = guarded(|| {
        let mut walker = make();
        walker.draw();
        walker.check()?;
        Ok(walker)
    })
    .map_err(|(kind, what)| Fault { at: 0, kind, what })?;
    for (i, step) in steps.iter().enumerate() {
        let on = guarded(|| walker.take(step));
        let on = on.map_err(|(kind, what)| Fault {
            at: i + 1,
            kind,
            what: format!("{what}\n{}", shown(walker.frame())),
        })?;
        if !on {
            return Ok((walker, i));
        }
    }
    Ok((walker, steps.len()))
}

/// Walks `steps`, then looks whether every key the footer names does something, and whether Esc
/// leads out. How many steps were taken in all.
pub fn run<S: Ship>(make: &dyn Fn() -> Walker<S>, steps: &[Step]) -> Result<usize, Fault> {
    let (mut walker, mut taken) = walk(make, steps)?;
    let steps = &steps[..taken];
    let at = steps.len();
    let screen = shown(walker.frame());
    let keys = guarded(|| Ok(walker.named_keys())).unwrap_or_default();
    // to try each on the same screen, the walk is walked again
    let still = !walker.tui.motion && !walker.tui.pictures.pending();
    for (key, presses) in keys.into_iter().filter(|_| still) {
        let mut does = false;
        for one in presses {
            let (mut again, _) = walk(make, steps)?;
            if shown(again.frame()) != screen {
                does = true; // time went on meanwhile: nothing can be told
                break;
            }
            let calls = again.ship.calls().len();
            let on = guarded(|| again.take(&one)).map_err(|(kind, what)| Fault {
                at,
                kind,
                what: format!("at the key {key}: {what}\n{screen}"),
            })?;
            taken += steps.len() + 1;
            let heard = again.heard.len() + calls;
            does |= !on
                || heard > walker.heard.len()
                || again.tui.notice.is_some()
                // an answer that is cut short out of view
                || again.tui.hushed != walker.tui.hushed
                || again.tui.speaking.is_some() != walker.tui.speaking.is_some()
                || again.tui.chat.pick != walker.tui.chat.pick
                || again.tui.console.line.text != walker.tui.console.line.text
                || again.tui.console.asides.len() > walker.tui.console.asides.len()
                || but_the_footer(again.frame()) != but_the_footer(walker.frame());
        }
        if !does {
            return Err(Fault {
                at,
                kind: "a key of the footer does nothing",
                what: format!("{key}\n{screen}"),
            });
        }
    }
    let out = guarded(|| walker.way_out());
    out.map_err(|(kind, what)| Fault {
        at,
        kind,
        what: format!("on the way out: {what}\n{}", shown(walker.frame())),
    })?;
    Ok(taken)
}

/// The screen without what stands under the box.
fn but_the_footer(buf: &Buffer) -> Vec<(String, bool, bool)> {
    let area = buf.area;
    let low = area.bottom().saturating_sub(1);
    let cells = area.positions().filter(|p| p.y < low);
    let look = |p: Position| {
        let c = &buf[p];
        (
            c.symbol().to_owned(),
            c.fg == buf[(0, 0)].bg,
            c.bg != buf[(0, 0)].bg,
        )
    };
    cells.map(look).collect()
}

/// A walk and the fault it ends in.
type Found = (Vec<Step>, Fault);

/// The shortest walk that ends in the same kind of fault, as far as leaving steps out finds it.
pub fn shortest<S: Ship>(make: &dyn Fn() -> Walker<S>, steps: &[Step], fault: Fault) -> Found {
    let mut best = (steps[..fault.at.min(steps.len())].to_vec(), fault);
    let mut tries = 0;
    let mut attempt = |steps: Vec<Step>, best: &mut Found| {
        tries += 1;
        if tries > 1500 {
            return false;
        }
        match run(make, &steps) {
            Err(f) if f.kind == best.1.kind => {
                *best = (steps[..f.at.min(steps.len())].to_vec(), f);
                true
            }
            _ => false,
        }
    };
    loop {
        let from = best.0.len();
        let mut size = (from / 2).max(1);
        loop {
            let mut at = 0;
            while at < best.0.len() {
                let mut fewer = best.0.clone();
                fewer.drain(at..(at + size).min(best.0.len()));
                if !attempt(fewer, &mut best) {
                    at += size;
                }
            }
            if size == 1 {
                break;
            }
            size = size.div_ceil(2).min(size - 1).max(1);
        }
        for i in 0..best.0.len() {
            shorten(i, &mut best, &mut attempt);
        }
        if best.0.len() == from {
            return best;
        }
    }
}

/// Cuts down the words of step `i`.
fn shorten(i: usize, best: &mut Found, attempt: &mut dyn FnMut(Vec<Step>, &mut Found) -> bool) {
    let mut size = usize::MAX;
    loop {
        let Some(step) = best.0.get(i).cloned() else {
            return;
        };
        let (Step::Type(text) | Step::Paste(text)) = &step else {
            return;
        };
        let chars: Vec<char> = text.chars().collect();
        size = size.min(chars.len()) / 2;
        if size == 0 {
            return;
        }
        let mut at = 0;
        let mut left = chars;
        while at < left.len() {
            let mut fewer = left.clone();
            fewer.drain(at..(at + size).min(left.len()));
            let text: String = fewer.iter().collect();
            let mut steps = best.0.clone();
            steps[i] = match step {
                Step::Type(_) => Step::Type(text),
                _ => Step::Paste(text),
            };
            if attempt(steps, best) {
                left = fewer;
                if best.0.len() <= i {
                    return;
                }
            } else {
                at += size;
            }
        }
    }
}

/// Walks one seed after another. A fault ends it with the seed, the shortest list of steps found
/// and the screen.
pub fn seeds<S: Ship>(
    from: impl Iterator<Item = u64>,
    length: usize,
    lines: &[&str],
    make: &dyn Fn(u64) -> Walker<S>,
) -> usize {
    let mut taken = 0;
    for seed in from {
        let steps = plan(&mut Dice::new(seed), length, lines);
        let make = || make(seed);
        match run(&make, &steps) {
            Ok(n) => taken += n,
            Err(found) => {
                let (steps, found) = shortest(&make, &steps, found);
                panic!("{}", told(seed, &steps, &found));
            }
        }
    }
    taken
}

/// A fault as it can be read and walked again.
pub fn told(seed: u64, steps: &[Step], found: &Fault) -> String {
    let steps: Vec<String> = steps.iter().map(Step::to_string).collect();
    format!(
        "seed {seed}: {}\n--- steps\n{}\n--- {}",
        found.kind,
        steps.join("\n"),
        found.what
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_written_down_is_that_step_again() {
        let mut dice = Dice::new(7);
        for step in plan(&mut dice, 400, &["/help", "왜?"]) {
            assert_eq!(step.to_string().parse(), Ok(step));
        }
    }
}
