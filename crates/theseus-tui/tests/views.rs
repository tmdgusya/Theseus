//! Each view rendered with `TestBackend` against the fixture ledger and a copy of the real World.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Color, Modifier};
use theseus_ledger::{EntryId, Ledger, NewLogEntry, PetitionId, Ref};
use theseus_tui::{Bridge, ColorMode, Reply, Tui, TuiOptions, View};
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, PartialEq)]
enum Sent {
    Submit(String),
    Answer(PetitionId, String),
    Correct(EntryId, String),
}

#[derive(Clone, Default)]
struct Recorder(Rc<RefCell<Vec<Sent>>>);

impl Bridge for Recorder {
    fn submit(&mut self, line: &str) -> Reply {
        self.0.borrow_mut().push(Sent::Submit(line.to_owned()));
        Ok(format!("받았습니다: {line}"))
    }
    fn answer_petition(&mut self, petition: PetitionId, answer: &str) -> Reply {
        self.0
            .borrow_mut()
            .push(Sent::Answer(petition, answer.to_owned()));
        Ok(String::new())
    }
    fn request_correction(&mut self, entry: EntryId, note: &str) -> Reply {
        self.0
            .borrow_mut()
            .push(Sent::Correct(entry, note.to_owned()));
        Err("정정은 다음 당직에 붙는다".into())
    }
}

struct Harness {
    _dir: tempfile::TempDir,
    fx: common::Fixture,
    tui: Tui,
    term: Terminal<TestBackend>,
    sent: Recorder,
}

fn harness(w: u16, h: u16, splash: bool) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let fx = common::build(dir.path());
    let sent = Recorder::default();
    let mut opts = TuiOptions::new(&fx.ledger, &fx.world, Box::new(sent.clone()));
    opts.motion = false;
    opts.splash = splash;
    opts.color = Some(ColorMode::TrueColor);
    let tui = Tui::new(opts).unwrap();
    Harness {
        _dir: dir,
        fx,
        tui,
        term: Terminal::new(TestBackend::new(w, h)).unwrap(),
        sent,
    }
}

impl Harness {
    fn draw(&mut self) -> Buffer {
        self.term.draw(|f| self.tui.render(f)).unwrap();
        self.term.backend().buffer().clone()
    }

    fn screen(&mut self) -> String {
        text(&self.draw())
    }

    fn press(&mut self, code: KeyCode) {
        assert!(self.tui.key(KeyEvent::new(code, KeyModifiers::NONE)));
    }

    fn keys(&mut self, s: &str) {
        for ch in s.chars() {
            self.press(KeyCode::Char(ch));
        }
    }
}

/// The buffer as text, one line per row, wide characters once.
fn text(buf: &Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut x = 0;
        while x < buf.area.width {
            let sym = buf[(x, y)].symbol();
            out.push_str(sym);
            x += (UnicodeWidthStr::width(sym) as u16).max(1);
        }
        out.push('\n');
    }
    out
}

/// The row of the first line containing `needle`.
fn row_of(screen: &str, needle: &str) -> usize {
    screen
        .lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} not on screen:\n{screen}"))
}

/// The cell where `needle` starts on its first row.
fn cell_of(buf: &Buffer, needle: &str) -> (u16, u16) {
    for y in 0..buf.area.height {
        let mut x = 0;
        let mut line = String::new();
        let mut xs = Vec::new();
        while x < buf.area.width {
            let sym = buf[(x, y)].symbol();
            for _ in sym.chars() {
                xs.push(x);
            }
            line.push_str(sym);
            x += (UnicodeWidthStr::width(sym) as u16).max(1);
        }
        if let Some(i) = line.find(needle) {
            return (xs[line[..i].chars().count()], y);
        }
    }
    panic!("{needle:?} not in buffer:\n{}", text(buf));
}

#[test]
fn opens_on_the_night_watch_with_the_dream_marked() {
    let mut h = harness(120, 40, false);
    assert_eq!(h.tui.view(), View::Log);
    let s = h.screen();
    assert!(s.contains("밤 당직 ☾"), "{s}");
    let row = row_of(&s, "공상 12개로 triageIssues");
    assert!(
        s.lines().nth(row).unwrap().contains('☾'),
        "the dream entry carries ☾:\n{s}"
    );
    assert!(s.contains("— 당직 shipwright · opus-5.5"), "{s}");
    // both watches are listed, day and night
    assert!(s.contains("☀ ") && s.contains("낮 당직 3"), "{s}");
}

#[test]
fn day_watch_shows_the_captain_and_the_correction() {
    let mut h = harness(120, 40, false);
    h.press(KeyCode::Tab);
    let s = h.screen();
    assert!(s.contains("낮 당직") && !s.contains("밤 당직 ☾ ━"), "{s}");
    // the captain's line is signed 함장 and set off by a bar
    let cap = row_of(&s, "Captain's decision on petition/1");
    assert!(s.lines().nth(cap).unwrap().contains("│ ▌"), "{s}");
    assert!(s.contains("— 함장"), "{s}");
    // the correction points back, and the wrong line is struck through and linked forward
    assert!(s.contains("정정 ↑"), "{s}");
    let link = format!("→ 정정 {}", h.fx.ids.correction);
    assert!(s.contains(&link), "{s}");
    let buf = h.draw();
    let at = cell_of(&buf, "gh가 빈 응답");
    assert!(buf[at].modifier.contains(Modifier::CROSSED_OUT));
    let fixed = cell_of(&buf, "원인은 빈 응답이");
    assert!(!buf[fixed].modifier.contains(Modifier::CROSSED_OUT));
}

#[test]
fn enter_on_a_citation_unfolds_the_why_chain_to_the_vision() {
    let mut h = harness(120, 40, false);
    h.press(KeyCode::Tab); // day watch; its first entry is the failure, citing exec/1#1
    h.press(KeyCode::Enter);
    let s = h.screen();
    let failed = h.fx.ids.failed;
    assert!(s.contains(&format!("{failed}#1 · sh · safe · done")), "{s}");
    assert!(
        s.contains(&format!("Task {} \"이슈 분류\" · active", h.fx.ids.triage)),
        "{s}"
    );
    assert!(s.contains("Voyage 레포 위생"), "{s}");
    assert!(s.contains("Epoch 유지보수 부담 절반"), "{s}");
    let vision = row_of(&s, "Vision Theseus");
    assert!(s.lines().nth(vision).unwrap().contains('✓'), "{s}");
    assert!(
        s.contains("procedures.triageIssues@v1"),
        "the planks are on the chain:\n{s}"
    );
    // Enter again folds it
    h.press(KeyCode::Enter);
    assert!(!h.screen().contains("Vision Theseus"));
}

#[test]
fn a_dream_citation_unfolds_without_a_task() {
    let mut h = harness(120, 40, false);
    h.press(KeyCode::Enter); // night watch, the rehearsal, citing the dream execution
    let s = h.screen();
    assert!(s.contains("origin=dream ☾"), "{s}");
    assert!(s.contains("ran outside a run: it serves no Task"), "{s}");
}

#[test]
fn the_log_refreshes_from_the_ledger_file() {
    let mut h = harness(120, 40, false);
    assert!(!h.screen().contains("깨어남"));
    let l = Ledger::open(&h.fx.ledger).unwrap();
    let d = h.fx.ids.dream;
    l.append_log(&NewLogEntry {
        execution: d,
        seq: 2,
        watch: "night".into(),
        kind: "event".into(),
        text: "깨어남. 선체 후보 1건은 함장 승인 대기.".into(),
        template: None,
        cites: vec![Ref::Exec(d)],
        signer: "herald (opus-5.5)".into(),
        dream: true,
        corrects: None,
    })
    .unwrap();
    h.tui.refresh();
    assert!(
        h.screen()
            .contains("깨어남. 선체 후보 1건은 함장 승인 대기.")
    );
}

#[test]
fn deck_lists_executions_petitions_and_budget() {
    let mut h = harness(120, 40, false);
    h.keys("3");
    let s = h.screen();
    assert!(s.contains("⚑ 열린 Petition 1"), "{s}");
    assert!(s.contains("⚑ 1 petition"), "header flag:\n{s}");
    assert!(s.contains("가격 실험안이"), "{s}");
    assert!(
        s.contains("█ running 0 · ▒ parked 1 · ░ done 2 · ✗ failed 1"),
        "{s}"
    );
    assert!(s.contains("dream ☾"), "{s}");
    assert!(s.contains("미계량"), "{s}");
    // the petition is selected first; its why chain is on the right
    assert!(
        s.contains(&format!("{} · theseus why", h.fx.ids.open)),
        "{s}"
    );
    assert!(s.contains("not answered yet ⚑"), "{s}");
}

#[test]
fn answering_a_petition_goes_through_the_bridge() {
    let mut h = harness(120, 40, false);
    h.keys("3");
    h.press(KeyCode::Char('a'));
    assert!(h.screen().contains(&format!("⚑ {} 답 ›", h.fx.ids.open)));
    h.keys("보류");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.0.borrow().as_slice(),
        [Sent::Answer(h.fx.ids.open, "보류".into())]
    );
}

#[test]
fn console_lines_go_to_the_bridge_and_the_reply_shows() {
    let mut h = harness(120, 40, false);
    h.keys(":첫 유료 고객 10곳");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.0.borrow().as_slice(),
        [Sent::Submit("첫 유료 고객 10곳".into())]
    );
    let s = h.screen();
    assert!(s.contains("you › 첫 유료 고객 10곳"), "{s}");
    assert!(s.contains("theseus › 받았습니다: 첫 유료 고객 10곳"), "{s}");
}

#[test]
fn a_correction_request_goes_through_the_bridge_and_a_refusal_shows() {
    let mut h = harness(120, 40, false);
    h.press(KeyCode::Tab);
    h.press(KeyCode::Char('c'));
    h.keys("토큰 만료");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.0.borrow().as_slice(),
        [Sent::Correct(h.fx.ids.wrong, "토큰 만료".into())]
    );
    assert!(h.screen().contains("✗ 정정은 다음 당직에 붙는다"));
}

#[test]
fn thread_hangs_tasks_under_goals_and_marks_the_broken_thread() {
    let mut h = harness(120, 40, false);
    h.keys("2");
    let s = h.screen();
    let vision = row_of(&s, "◆ Vision Theseus");
    let epoch = row_of(&s, "◇ Epoch 유지보수 부담 절반");
    let voyage = row_of(&s, "○ Voyage 레포 위생");
    let task = row_of(&s, "█ 이슈 분류");
    let broken = row_of(&s, "✗ 끊어진 실");
    let polish = row_of(&s, "▒ 일지 뷰 다듬기");
    assert!(
        vision < epoch && epoch < voyage && voyage < task && task < broken && broken < polish,
        "{s}"
    );
    assert!(s.contains("via 항해일지"), "{s}");
    // move to the broken task: its chain says where the thread stops
    for _ in 0..polish - vision {
        h.press(KeyCode::Down);
    }
    let s = h.screen();
    assert!(s.contains("실이 끊겼다"), "{s}");
}

#[test]
fn world_lists_the_canon_by_type_and_walks_relations() {
    let mut h = harness(120, 40, false);
    h.keys("1");
    let s = h.screen();
    let world = row_of(&s, "▾ World 1");
    let charter = row_of(&s, "▾ Charter 1");
    let principle = row_of(&s, "▾ Principle 3");
    let design = row_of(&s, "▾ Design");
    assert!(
        world < charter && charter < principle && principle < design,
        "{s}"
    );
    // into the World concept and its first relation
    h.press(KeyCode::Down);
    let s = h.screen();
    assert!(s.contains("Vision · stable · verified human:owner"), "{s}");
    assert!(s.contains("→ grounded_in"), "{s}");
    h.press(KeyCode::Enter);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("테세우스의 배"), "{s}");
    assert!(s.contains("Principle · stable"), "{s}");
    h.press(KeyCode::Char('b'));
    assert!(h.screen().contains("Vision · stable"));
}

#[test]
fn splash_draws_the_scene_the_wordmark_and_the_thread() {
    let mut h = harness(120, 40, true);
    let buf = h.draw();
    let s = text(&buf);
    let braille = s
        .chars()
        .filter(|c| ('\u{2801}'..='\u{28ff}').contains(c))
        .count();
    assert!(
        braille > 500,
        "the moon is drawn in braille ({braille} cells):\n{s}"
    );
    assert!(s.contains("세  계  를     짓  는     배"), "{s}");
    assert!(s.contains("██████"), "the wordmark:\n{s}");
    // the labyrinth on the sail and the thread under the wordmark are red
    let red = Color::Rgb(0xe8, 0x35, 0x2f);
    let reds = buf
        .content()
        .iter()
        .filter(|c| c.fg == red && c.symbol() != " ")
        .count();
    assert!(reds > 40, "{reds}");
    // any key sets sail
    h.press(KeyCode::Char('x'));
    assert!(h.screen().contains("T H E S E U S"));
}

#[test]
fn splash_is_skipped_below_80_by_24() {
    let mut h = harness(79, 30, true);
    let s = h.screen();
    assert!(s.contains("T H E S E U S"), "{s}");
}

#[test]
fn a_256_colour_terminal_gets_indexed_colours() {
    let dir = tempfile::tempdir().unwrap();
    let fx = common::build(dir.path());
    let mut opts = TuiOptions::new(&fx.ledger, &fx.world, Box::new(Recorder::default()));
    opts.color = Some(ColorMode::Ansi256);
    opts.motion = false;
    let mut tui = Tui::new(opts).unwrap();
    let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
    term.draw(|f| tui.render(f)).unwrap();
    let buf = term.backend().buffer();
    assert!(
        buf.content()
            .iter()
            .all(|c| !matches!(c.fg, Color::Rgb(..)) && !matches!(c.bg, Color::Rgb(..)))
    );
    assert!(
        buf.content()
            .iter()
            .any(|c| c.bg == Color::Indexed(16) || matches!(c.bg, Color::Indexed(232..=234)))
    );
}

#[test]
fn a_missing_ledger_is_shown_not_fatal() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = TuiOptions::new(
        dir.path().join("none.db"),
        common::real_world(),
        Box::new(Recorder::default()),
    );
    opts.motion = false;
    opts.splash = false;
    let mut tui = Tui::new(opts).unwrap();
    let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
    term.draw(|f| tui.render(f)).unwrap();
    let s = text(term.backend().buffer());
    assert!(s.contains("ledger 없음"), "{s}");
    assert!(s.contains("일지가 비어 있다"), "{s}");
    assert!(
        !dir.path().join("none.db").exists(),
        "the TUI never creates the ledger"
    );
}
