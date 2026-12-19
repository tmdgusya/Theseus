//! Each view rendered with `TestBackend` against the fixture ledger and a copy of the real World.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Color, Modifier};
use theseus_canon::Bundle;
use theseus_ledger::{EntryId, Ledger, NewLogEntry, PetitionId, Ref};
use theseus_tui::{Bridge, ColorMode, Reply, Tui, TuiOptions, View};
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, PartialEq)]
enum Sent {
    Submit(String),
    Answer(PetitionId, String),
    Correct(EntryId, String),
}

/// What the bridge was sent, and what it has to say on the next poll.
#[derive(Clone, Default)]
struct Recorder(Rc<RefCell<Vec<Sent>>>, Rc<RefCell<Vec<Reply>>>);

impl Bridge for Recorder {
    fn submit(&mut self, line: &str) -> Reply {
        self.0.borrow_mut().push(Sent::Submit(line.to_owned()));
        Ok(format!("received: {line}"))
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
        Err("corrections attach to the next watch".into())
    }
    fn news(&mut self) -> Vec<Reply> {
        std::mem::take(&mut self.1.borrow_mut())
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

/// A concept's title in the copied World, whatever language it is written in.
fn world_title(world: &Bundle, id: &str) -> String {
    world.read(id).and_then(|c| c.title.clone()).unwrap()
}

/// The text right of the views' `│` divider, rows joined and spaces collapsed, so a wrapped
/// line reads as one.
fn right_pane(screen: &str) -> String {
    screen
        .lines()
        .filter_map(|l| l.split_once('│').map(|(_, r)| r))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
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
    assert!(s.contains("night watch ☾"), "{s}");
    let row = row_of(&s, "Rehearsed triageIssues");
    assert!(
        s.lines().nth(row).unwrap().contains('☾'),
        "the dream entry carries ☾:\n{s}"
    );
    assert!(s.contains("— watch shipwright · opus-5.5"), "{s}");
    // both watches are listed, day and night
    assert!(s.contains("☀ ") && s.contains("day watch 3"), "{s}");
}

#[test]
fn day_watch_shows_the_captain_and_the_correction() {
    let mut h = harness(120, 40, false);
    h.press(KeyCode::Tab);
    let s = h.screen();
    assert!(
        s.contains("day watch") && !s.contains("night watch ☾ ━"),
        "{s}"
    );
    // the captain's line is signed Captain and set off by a bar
    let cap = row_of(&s, "Captain's decision on petition/1");
    assert!(s.lines().nth(cap).unwrap().contains("│ ▌"), "{s}");
    assert!(s.contains("— Captain"), "{s}");
    // the correction points back, and the wrong line is struck through and linked forward
    assert!(s.contains("correction ↑"), "{s}");
    let link = format!("→ correction {}", h.fx.ids.correction);
    assert!(s.contains(&link), "{s}");
    let buf = h.draw();
    let at = cell_of(&buf, "gh returned an empty");
    assert!(buf[at].modifier.contains(Modifier::CROSSED_OUT));
    let fixed = cell_of(&buf, "The cause was not");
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
        s.contains(&format!(
            "Task {} \"Triage issues\" · active",
            h.fx.ids.triage
        )),
        "{s}"
    );
    assert!(s.contains("Voyage Repo hygiene"), "{s}");
    assert!(s.contains("Epoch Halve the maintenance burden"), "{s}");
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
    assert!(!h.screen().contains("Awake. One hull"));
    let l = Ledger::open(&h.fx.ledger).unwrap();
    let d = h.fx.ids.dream;
    l.append_log(&NewLogEntry {
        execution: d,
        seq: 2,
        watch: "night".into(),
        kind: "event".into(),
        text: "Awake. One hull candidate awaits the Captain's approval.".into(),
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
            .contains("Awake. One hull candidate awaits the Captain's approval.")
    );
}

#[test]
fn deck_lists_executions_petitions_and_budget() {
    let mut h = harness(120, 40, false);
    h.keys("3");
    let s = h.screen();
    assert!(s.contains("⚑ open Petitions 1"), "{s}");
    assert!(s.contains("⚑ 1 petition"), "header flag:\n{s}");
    assert!(s.contains("The pricing experiment"), "{s}");
    assert!(
        s.contains("█ running 0 · ▒ parked 1 · ░ done 2 · ✗ failed 1"),
        "{s}"
    );
    assert!(s.contains("dream ☾"), "{s}");
    assert!(s.contains("unmetered"), "{s}");
    // the petition is selected first; its why chain is on the right
    assert!(
        s.contains(&format!("{} · theseus why", h.fx.ids.open)),
        "{s}"
    );
    assert!(right_pane(&s).contains("not answered yet ⚑"), "{s}");
}

#[test]
fn answering_a_petition_goes_through_the_bridge() {
    let mut h = harness(120, 40, false);
    h.keys("3");
    h.press(KeyCode::Char('a'));
    assert!(
        h.screen()
            .contains(&format!("⚑ {} answer ›", h.fx.ids.open))
    );
    h.keys("hold");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.0.borrow().as_slice(),
        [Sent::Answer(h.fx.ids.open, "hold".into())]
    );
}

#[test]
fn console_lines_go_to_the_bridge_and_the_reply_shows() {
    let mut h = harness(120, 40, false);
    h.keys(":First 10 paying customers");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.0.borrow().as_slice(),
        [Sent::Submit("First 10 paying customers".into())]
    );
    let s = h.screen();
    assert!(s.contains("you › First 10 paying customers"), "{s}");
    assert!(
        s.contains("theseus › received: First 10 paying customers"),
        "{s}"
    );
}

#[test]
fn a_correction_request_goes_through_the_bridge_and_a_refusal_shows() {
    let mut h = harness(120, 40, false);
    h.press(KeyCode::Tab);
    h.press(KeyCode::Char('c'));
    h.keys("token expired");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.0.borrow().as_slice(),
        [Sent::Correct(h.fx.ids.wrong, "token expired".into())]
    );
    assert!(
        h.screen()
            .contains("✗ corrections attach to the next watch")
    );
}

#[test]
fn thread_hangs_tasks_under_goals_and_marks_the_broken_thread() {
    let mut h = harness(120, 40, false);
    h.keys("2");
    let s = h.screen();
    let vision = row_of(&s, "◆ Vision Theseus");
    let epoch = row_of(&s, "◇ Epoch Halve the maintenance burden");
    let voyage = row_of(&s, "○ Voyage Repo hygiene");
    let task = row_of(&s, "█ Triage issues");
    let broken = row_of(&s, "✗ broken thread");
    let polish = row_of(&s, "▒ Polish the Log view");
    assert!(
        vision < epoch && epoch < voyage && voyage < task && task < broken && broken < polish,
        "{s}"
    );
    // the polish Task hangs under the goal above the concept it serves, named after that concept
    let world = Bundle::load(&h.fx.world).unwrap();
    let logbook = world_title(&world, "architecture/logbook.md");
    let via = format!("· via {}", logbook.split_whitespace().next().unwrap());
    assert!(s.lines().nth(polish).unwrap().contains(&via), "{via}:\n{s}");
    // move to the broken task: its chain says where the thread stops
    for _ in 0..polish - vision {
        h.press(KeyCode::Down);
    }
    let s = h.screen();
    assert!(s.contains("the thread breaks"), "{s}");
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
    let world = Bundle::load(&h.fx.world).unwrap();
    let ship = world_title(&world, "philosophy/ship-of-theseus.md");
    assert!(
        s.contains(ship.split(" — ").next().unwrap()),
        "{ship}:\n{s}"
    );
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
    assert!(s.contains("The ship that builds worlds"), "{s}");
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
    assert!(s.contains("ledger missing"), "{s}");
    assert!(s.contains("The log is empty"), "{s}");
    assert!(
        !dir.path().join("none.db").exists(),
        "the TUI never creates the ledger"
    );
}

#[test]
fn news_from_the_engine_shows_in_the_console_at_the_next_poll() {
    let mut h = harness(120, 40, false);
    h.sent.1.borrow_mut().extend([
        Ok("task/3 \"Sort the notes\": t1-1 reported done — sorted".to_owned()),
        Err("\"Chart the reef\" did not set sail: role reefer: no such role".to_owned()),
    ]);
    assert!(!h.screen().contains("reported done"));
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("theseus › task/3 \"Sort the notes\": t1-1 reported done — sorted"),
        "{s}"
    );
    assert!(s.contains("✗ \"Chart the reef\" did not set sail"), "{s}");
    h.tui.refresh();
    assert_eq!(h.screen().matches("reported done").count(), 1, "heard once");
}

#[test]
fn why_goes_to_the_record_and_never_reaches_the_bridge() {
    let mut h = harness(120, 40, false);
    let ids = h.fx.ids;
    let why = |h: &mut Harness, target: &str| {
        h.keys(&format!(":/why {target}"));
        h.press(KeyCode::Enter);
        h.screen()
    };

    // A log entry: the Log at its watch, its first citation unfolded.
    let s = why(&mut h, &ids.wrong.to_string());
    assert_eq!(h.tui.view(), View::Log);
    assert!(
        s.contains(&format!("{}#1 · sh · safe · done", ids.failed)),
        "{s}"
    );
    assert!(s.contains("Vision Theseus"), "{s}");

    // An execution: the Deck, selected, its chain on the right.
    let s = why(&mut h, &ids.failed.to_string());
    assert_eq!(h.tui.view(), View::Deck);
    assert!(s.contains(&format!("{} · theseus why", ids.failed)), "{s}");

    // An answered petition: the Captain's decision in the Log, the petition unfolded.
    let s = why(&mut h, &ids.answered.to_string());
    assert_eq!(h.tui.view(), View::Log);
    assert!(
        s.contains(&format!("Captain's decision on {}", ids.answered)),
        "{s}"
    );
    assert!(right_pane(&s).contains("answered"), "{s}");

    let _ = why(&mut h, &ids.triage.to_string());
    assert_eq!(h.tui.view(), View::Thread);
    let s = why(&mut h, "architecture/tui.md");
    assert_eq!(h.tui.view(), View::World);
    assert!(
        s.contains(&world_title(
            &Bundle::load(&h.fx.world).unwrap(),
            "architecture/tui.md"
        )),
        "{s}"
    );

    // A refusal leaves the Console open to try again.
    let s = why(&mut h, "exec/999");
    assert!(s.contains("✗ exec/999 is not on the Deck"), "{s}");
    h.keys("/why no/such/thing.md");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("✗ no/such/thing.md: no such record or concept"),
        "{s}"
    );
    assert!(h.sent.0.borrow().is_empty(), "{:?}", h.sent.0.borrow());

    // Every other slash command is the bridge's.
    h.keys("/dispatch");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.0.borrow().as_slice(),
        [Sent::Submit("/dispatch".into())]
    );
}
