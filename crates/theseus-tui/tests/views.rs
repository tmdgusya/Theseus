//! Each view rendered with `TestBackend` against the fixture ledger and a copy of the real World.

mod common;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Color, Modifier};
use theseus_canon::Bundle;
use theseus_ledger::{Budgets, Cap, EntryId, Ledger, NewLogEntry, PetitionId, Ref};
use theseus_tui::{
    Alias, Bridge, ColorMode, Heard, Hidden, Job, Model, Provider, Question, Reply, Roster, Tui,
    TuiOptions, View,
};
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, PartialEq)]
enum Sent {
    Submit(String),
    Answer(PetitionId, String),
    Correct(EntryId, String),
    SignIn(Job, String),
    Answered(Job, String),
    Key(Job, String, String, Vec<(String, String)>),
    Cancel(Job),
    Alias(String, String),
}

/// What the bridge was sent, what it has to say on the next poll, how many voyages it has at
/// sea, and, when set, the ledger it answers petitions in (the way the engine does).
#[derive(Clone, Default)]
struct Recorder {
    sent: Rc<RefCell<Vec<Sent>>>,
    news: Rc<RefCell<Vec<Reply>>>,
    at_sea: Rc<Cell<usize>>,
    ledger: Rc<RefCell<Option<PathBuf>>>,
    /// The models as they stand, until the TUI has taken them.
    roster: Rc<RefCell<Option<Roster>>>,
    heard: Rc<RefCell<Vec<(Job, Heard)>>>,
}

impl Bridge for Recorder {
    fn submit(&mut self, line: &str) -> Reply {
        self.sent.borrow_mut().push(Sent::Submit(line.to_owned()));
        Ok(format!("received: {line}"))
    }
    fn answer_petition(&mut self, petition: PetitionId, answer: &str) -> Reply {
        self.sent
            .borrow_mut()
            .push(Sent::Answer(petition, answer.to_owned()));
        if let Some(path) = self.ledger.borrow().as_ref() {
            let l = Ledger::open(path).map_err(|e| e.to_string())?;
            l.answer(petition, answer, &serde_json::json!(answer))
                .map_err(|e| e.to_string())?;
        }
        Ok(String::new())
    }
    fn request_correction(&mut self, entry: EntryId, note: &str) -> Reply {
        self.sent
            .borrow_mut()
            .push(Sent::Correct(entry, note.to_owned()));
        Err("corrections attach to the next watch".into())
    }
    fn news(&mut self) -> Vec<Reply> {
        std::mem::take(&mut self.news.borrow_mut())
    }
    fn at_sea(&self) -> usize {
        self.at_sea.get()
    }
    fn roster(&mut self) -> Option<Arc<Roster>> {
        self.roster.borrow_mut().take().map(Arc::new)
    }
    fn heard(&mut self) -> Vec<(Job, Heard)> {
        std::mem::take(&mut self.heard.borrow_mut())
    }
    fn sign_in(&mut self, job: Job, provider: &str) {
        self.push(Sent::SignIn(job, provider.into()));
    }
    fn answer(&mut self, job: Job, answer: Hidden) {
        self.push(Sent::Answered(job, answer.expose().into()));
    }
    fn store_key(
        &mut self,
        job: Job,
        provider: &str,
        key: Hidden,
        settings: Vec<(String, String)>,
    ) {
        let key = key.expose().to_owned();
        self.push(Sent::Key(job, provider.into(), key, settings));
    }
    fn cancel(&mut self, job: Job) {
        self.push(Sent::Cancel(job));
    }
    fn set_alias(&mut self, alias: &str, model: &str) -> Reply {
        self.push(Sent::Alias(alias.into(), model.into()));
        if model.starts_with("gone/") {
            return Err("Gone has no key".into());
        }
        Ok(format!("{alias} is {model}"))
    }
}

impl Recorder {
    fn push(&self, sent: Sent) {
        self.sent.borrow_mut().push(sent);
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

    /// Writes a night-watch entry for the dream execution, as the engine would.
    fn log(&self, seq: u32, text: &str) {
        let l = Ledger::open(&self.fx.ledger).unwrap();
        let d = self.fx.ids.dream;
        l.append_log(&NewLogEntry {
            execution: d,
            seq,
            watch: "night".into(),
            kind: "event".into(),
            text: text.into(),
            template: None,
            cites: vec![Ref::Exec(d)],
            signer: "herald (opus-5.5)".into(),
            dream: true,
            corrects: None,
        })
        .unwrap();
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
fn opens_on_the_night_watch_with_the_dream_in_italics() {
    let mut h = harness(120, 40, false);
    assert_eq!(h.tui.view(), View::Log);
    let s = h.screen();
    assert!(s.contains("☾ night watch · "), "{s}");
    // in a night watch a dream is the rule: italics, and no ☾ on every line
    let row = row_of(&s, "Rehearsed triageIssues");
    let entry = s.lines().nth(row).unwrap().split_once('│').unwrap().1;
    assert!(!entry.contains('☾'), "{s}");
    let buf = h.draw();
    assert!(
        buf[cell_of(&buf, "Rehearsed")]
            .modifier
            .contains(Modifier::ITALIC)
    );
    assert!(s.contains("— watch shipwright · opus-5.5"), "{s}");
    // both watches are listed by date, with their counts
    let day = s.lines().nth(row_of(&s, "☀ ")).unwrap();
    assert!(
        day.contains(" day ") && day.split('│').next().unwrap().trim_end().ends_with('3'),
        "{s}"
    );
    assert!(!s.contains("━"), "no ruled headings:\n{s}");
}

#[test]
fn day_watch_shows_the_captain_and_the_correction() {
    let mut h = harness(120, 40, false);
    h.press(KeyCode::Tab);
    let s = h.screen();
    assert!(s.contains("☀ day watch · "), "{s}");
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
            "Task Triage issues · active · {}",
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
    let dream = format!("{} · done · ☾ dream · shipwright", h.fx.ids.dream);
    assert!(s.contains(&dream), "{s}");
    assert!(!s.contains("origin="), "no raw field names:\n{s}");
    assert!(s.contains("ran outside a run: it serves no Task"), "{s}");
}

#[test]
fn a_new_entry_arrives_marked_until_seen() {
    let mut h = harness(120, 40, false);
    let s = h.screen();
    assert!(!s.contains("Awake. One hull"));
    // the first look is not news
    assert!(!s.contains('•'), "{s}");
    h.log(
        2,
        "Awake. One hull candidate awaits the Captain's approval.",
    );
    h.tui.refresh();
    let s = h.screen();
    let row = row_of(
        &s,
        "Awake. One hull candidate awaits the Captain's approval.",
    );
    assert!(
        s.lines().nth(row).unwrap().contains("│ •"),
        "without motion the mark stays until seen:\n{s}"
    );
    // the cursor was on the last entry, so it follows the new one: its citation is reversed
    let buf = h.draw();
    let y = row as u16 + 1;
    let x = (0..120).find(|&x| buf[(x, y)].symbol() == "[").unwrap();
    assert_eq!(buf[(x, y)].bg, Color::Rgb(0xee, 0xf1, 0xf6), "{s}");
    // a key after it was on screen means it was seen
    h.press(KeyCode::Up);
    assert!(!h.screen().contains('•'));
}

#[test]
fn entries_landing_below_the_fold_say_so() {
    let mut h = harness(100, 24, false);
    h.log(2, "Awake.");
    h.tui.refresh();
    h.press(KeyCode::Up); // off the tail: new entries do not pull the cursor down
    for seq in 3..15 {
        h.log(
            seq,
            &format!("Rehearsal {seq} finished; nothing for the Captain."),
        );
    }
    h.tui.refresh();
    let s = h.screen();
    // what shows is seen; what landed below the fold is counted
    let below = (3..15)
        .filter(|n| !s.contains(&format!("Rehearsal {n} finished")))
        .count();
    assert!(
        below > 0 && s.contains(&format!("↓ {below} new · G latest")),
        "{s}"
    );
    h.press(KeyCode::Char('G'));
    let s = h.screen();
    assert!(s.contains("Rehearsal 14 finished"), "{s}");
    assert!(!s.contains("new · G latest"), "{s}");
}

#[test]
fn nothing_is_drawn_at_rest() {
    let mut h = harness(120, 40, false);
    let first = h.draw();
    assert!(!h.tui.needs_draw(), "a frame with nothing new is not drawn");
    h.tui.refresh();
    assert!(
        !h.tui.needs_draw(),
        "a poll that finds nothing new draws nothing"
    );
    assert_eq!(first, h.draw(), "and a redraw would be the same picture");
    h.log(2, "Awake.");
    h.tui.refresh();
    assert!(h.tui.needs_draw(), "an arrival is drawn");
}

#[test]
fn deck_puts_what_needs_you_first_as_a_card() {
    let mut h = harness(80, 24, false);
    h.keys("3");
    let s = h.screen();
    assert!(s.contains("⚑ 1 needs you"), "header flag:\n{s}");
    assert!(s.contains("Needs you 1"), "{s}");
    // the whole question, wrapped, never cut
    let question = "The pricing experiment conflicts with the 'simplicity' principle. Proceed?";
    let left: Vec<&str> = s
        .lines()
        .filter_map(|l| l.split('│').next())
        .flat_map(str::split_whitespace)
        .collect();
    assert!(left.join(" ").contains(question), "{s}");
    assert!(s.contains("y approve  n reject  e amend  d discuss"), "{s}");
    assert!(
        s.contains("Executions 4   1 needs you · 1 failed · 2 done"),
        "{s}"
    );
    // each execution leads with its work; a failure says why, on a line of its own when narrow
    let failed = row_of(&s, "✗ Triage issues");
    let cause = s.lines().nth(failed + 1).unwrap();
    assert!(cause.starts_with("   empty response"), "{s}");
    assert!(s.contains("☾ outside a run"), "{s}");
    // provenance is folded; Enter opens it
    let right = right_pane(&s);
    assert!(right.contains("petition/2 · asked by navigator"), "{s}");
    assert!(right.contains("▸ why it was asked"), "{s}");
    for slop in [
        "theseus why",
        "budget",
        "unmetered",
        "origin=",
        "Some(",
        "Captain's decision",
    ] {
        assert!(!s.contains(slop), "{slop}:\n{s}");
    }
    h.press(KeyCode::Enter);
    let right = right_pane(&h.screen());
    assert!(
        right.contains("▾ why it was asked") && right.contains("Triage issues"),
        "{right}"
    );
}

#[test]
fn the_cursor_keeps_a_red_glyph_red() {
    let mut h = harness(120, 40, false);
    h.keys("3");
    let buf = h.draw();
    let red = Color::Rgb(0xe8, 0x35, 0x2f);
    let flag = cell_of(&buf, "⚑ The pricing");
    assert_eq!(buf[flag].fg, red, "the ⚑ under the cursor");
    let ink = Color::Rgb(0xee, 0xf1, 0xf6);
    assert_eq!(buf[flag].bg, ink, "is on the cursor's reversed row");
    // while the Console has the keys the row is only chosen
    h.press(KeyCode::Char('y'));
    let buf = h.draw();
    let flag = cell_of(&buf, "⚑ The pricing");
    assert_eq!(buf[flag].fg, red);
    assert_ne!(buf[flag].bg, ink);
}

#[test]
fn answering_a_petition_leaves_a_receipt_and_wakes_its_execution() {
    let mut h = harness(120, 40, false);
    *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.clone());
    h.keys("3");
    h.press(KeyCode::Char('y'));
    let s = h.screen();
    assert!(
        s.contains("⚑ answer › approve"),
        "y prefills the answer:\n{s}"
    );
    assert!(s.contains("Enter send · an answer is final"), "{s}");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Answer(h.fx.ids.open, "approve".into())]
    );
    let s = h.screen();
    assert!(
        s.contains("✓ answered “approve” · The pricing experiment"),
        "{s}"
    );
    assert!(!s.contains("needs you"), "nothing waits now:\n{s}");
    // the cursor is on the execution it woke, marked as news
    let woke = s.lines().nth(row_of(&s, "█ Triage issues")).unwrap();
    assert!(woke.starts_with('•'), "{s}");
    assert!(woke.contains(&h.fx.ids.asking.to_string()), "{s}");
    assert!(
        right_pane(&s).contains(&format!("{} · running", h.fx.ids.asking)),
        "{s}"
    );
}

#[test]
fn a_refused_answer_keeps_the_draft_and_esc_sets_it_aside() {
    let mut h = harness(120, 40, false);
    h.keys("3");
    h.press(KeyCode::Char('e'));
    h.keys("only for new customers");
    // no ledger: the recorder answers Ok but nothing changes, so refuse through a closed ledger
    *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.parent().unwrap().join("gone/none.db"));
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("⚑ answer › amend: only for new customers"),
        "{s}"
    );
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(s.contains("1 draft set aside"), "{s}");
    // back on the petition, the draft is where it was left, whichever answer key reopens it
    h.press(KeyCode::Char('y'));
    assert!(
        h.screen()
            .contains("⚑ answer › amend: only for new customers")
    );
}

#[test]
fn quitting_with_voyages_at_sea_asks_once_more() {
    let mut h = harness(120, 40, false);
    h.sent.at_sea.set(1);
    assert!(
        h.tui
            .key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE))
    );
    assert!(h.screen().contains("q again to quit"));
    assert!(
        !h.tui
            .key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE))
    );
    let mut calm = harness(120, 40, false);
    assert!(
        !calm
            .tui
            .key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE))
    );
}

#[test]
fn console_lines_go_to_the_bridge_and_the_reply_shows() {
    let mut h = harness(120, 40, false);
    h.keys(":First 10 paying customers");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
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
fn a_correction_request_goes_through_the_bridge_and_a_refusal_keeps_it() {
    let mut h = harness(120, 40, false);
    h.press(KeyCode::Tab);
    h.press(KeyCode::Char('c'));
    h.keys("token expired");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Correct(h.fx.ids.wrong, "token expired".into())]
    );
    let s = h.screen();
    assert!(s.contains("✗ corrections attach to the next watch"), "{s}");
    assert!(
        s.contains("› token expired"),
        "the draft stays to try again:\n{s}"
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
    let broken = row_of(&s, "✗ thread breaks before the Vision");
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
    // a key that does nothing says why
    h.press(KeyCode::Char('b'));
    assert!(h.screen().contains("nothing to go back to"));
}

#[test]
fn a_settled_concept_carries_no_mark_and_a_draft_does() {
    let mut h = harness(120, 40, false);
    h.keys("1");
    let s = h.screen();
    let world = Bundle::load(&h.fx.world).unwrap();
    assert!(
        s.contains("\n  ▒ Repo hygiene "),
        "the Voyage is a draft:\n{s}"
    );
    let epoch = world_title(&world, "goals/epoch-maintenance.md");
    assert!(
        s.contains(&format!("\n    {epoch} ")),
        "the Epoch is stable:\n{s}"
    );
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
    assert!(h.screen().contains(" 1 World "));
}

#[test]
fn splash_is_skipped_below_80_by_24() {
    let mut h = harness(79, 30, true);
    let s = h.screen();
    assert!(s.contains(" 1 World "), "{s}");
}

#[test]
fn the_header_carries_state_not_brand() {
    let mut h = harness(120, 40, false);
    let buf = h.draw();
    let s = text(&buf);
    let header: String = s.lines().take(6).collect::<Vec<_>>().join("\n");
    for slop in ["T H E S E U S", "aegean", "budget", "executions ·", "live"] {
        assert!(!header.contains(slop), "{slop}:\n{header}");
    }
    // the work in hand, from goal to Task
    assert!(
        header.contains("Halve the maintenance burden › Repo hygiene › Triage issues"),
        "{header}"
    );
    // the emblem is drawn without red: red is for what needs you
    let red = Color::Rgb(0xe8, 0x35, 0x2f);
    let reds: String = (0..6)
        .flat_map(|y| (0..120).map(move |x| (x, y)))
        .filter(|&(x, y)| buf[(x, y)].fg == red && buf[(x, y)].symbol() != " ")
        .map(|(x, y)| buf[(x, y)].symbol().to_owned())
        .collect();
    assert_eq!(reds, "⚑1needsyou", "{header}");
}

#[test]
fn a_256_colour_terminal_gets_indexed_colours() {
    let dir = tempfile::tempdir().unwrap();
    let fx = common::build(dir.path());
    let mut opts = TuiOptions::new(&fx.ledger, &fx.world, Box::new(Recorder::default()));
    opts.color = Some(ColorMode::Ansi256);
    opts.motion = false;
    opts.splash = false;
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
    // the thread keeps its red in 256 colours
    let flag = cell_of(buf, "⚑");
    assert_eq!(buf[flag].fg, Color::Indexed(196));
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
    assert!(
        s.contains("no ledger yet · it appears after the first run"),
        "{s}"
    );
    assert!(s.contains("The log is empty"), "{s}");
    assert!(
        !dir.path().join("none.db").exists(),
        "the TUI never creates the ledger"
    );
}

#[test]
fn news_from_the_engine_shows_in_the_console_at_the_next_poll() {
    let mut h = harness(120, 40, false);
    h.sent.news.borrow_mut().extend([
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
    assert!(
        right_pane(&s).contains(&format!("{} · failed", ids.failed)),
        "{s}"
    );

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
    assert!(
        s.contains("you › /why exec/999"),
        "the line stays to fix:\n{s}"
    );
    for _ in "exec/999".chars() {
        h.press(KeyCode::Backspace);
    }
    h.keys("no/such/thing.md");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("✗ no/such/thing.md: no such record or concept"),
        "{s}"
    );
    assert!(
        h.sent.sent.borrow().is_empty(),
        "{:?}",
        h.sent.sent.borrow()
    );

    // Every other slash command is the bridge's.
    for _ in "/why no/such/thing.md".chars() {
        h.press(KeyCode::Backspace);
    }
    h.keys("/dispatch");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Submit("/dispatch".into())]
    );
}

// ── budget ──────────────────────────────────────────────────────────────────────

const RED: Color = Color::Rgb(0xe8, 0x35, 0x2f);
const BAR: [&str; 8] = ["█", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];

fn daily(tokens: Option<u64>) -> Budgets {
    Budgets {
        daily: Cap { tokens, cost: None },
        ..Budgets::default()
    }
}

/// The header's budget line from `today` on: its text, and each cell's symbol and colour.
fn budget_row(buf: &Buffer) -> (String, Vec<(String, Color)>) {
    let (x, y) = cell_of(buf, "today  ");
    let cells: Vec<(String, Color)> = (x..buf.area.width)
        .map(|x| (buf[(x, y)].symbol().to_owned(), buf[(x, y)].fg))
        .collect();
    let line = cells.iter().map(|(s, _)| s.as_str()).collect::<String>();
    (line.trim_end().to_owned(), cells)
}

#[test]
fn with_no_cap_the_header_says_so_in_words_and_draws_no_bar() {
    let mut h = harness(120, 40, false);
    let (line, _) = budget_row(&h.draw());
    assert_eq!(line, "today  nothing spent   no daily cap");
    common::spend(&h.fx, &daily(None), 700_000, 120_000);
    h.tui.refresh();
    let s = h.screen();
    let (line, _) = budget_row(&h.draw());
    assert_eq!(line, "today  820k tokens · $2.46  ☾ 120k   no daily cap");
    assert!(!BAR.iter().any(|b| line.contains(b)), "no bar: {line}");
    assert_eq!(s.matches("no daily cap").count(), 1, "said once:\n{s}");
}

#[test]
fn under_the_cap_a_bar_against_it_with_only_the_percentage_bright() {
    let mut h = harness(120, 40, false);
    common::spend(&h.fx, &daily(Some(1_000_000)), 820_000, 0);
    h.tui.refresh();
    let buf = h.draw();
    let (line, cells) = budget_row(&buf);
    assert!(line.ends_with(" 820k / 1M (82%)"), "{line}");
    // eighth blocks on a `·` track: 82% of 24 cells is 19 cells and 5 eighths
    let bar: String = cells[7..31].iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(bar, format!("{}▋{}", "█".repeat(19), "·".repeat(4)));
    let fg = |needle: &str| buf[cell_of(&buf, needle)].fg;
    let (ink, dim) = (fg("82%"), fg("820k /"));
    assert_ne!(ink, dim, "the percentage is the bright part");
    assert_eq!(fg("1M ("), dim);
    assert_eq!(cells[7].1, ink, "the bar is ink");
    assert_eq!(cells[30].1, dim, "on a dim track");
    assert!(cells.iter().all(|(_, c)| *c != RED), "no red under the cap");
    // the value keeps its slot as the spend grows, so the bar never moves
    common::spend(&h.fx, &daily(Some(1_000_000)), 100_000, 0);
    h.tui.refresh();
    let (more, _) = budget_row(&h.draw());
    assert!(more.ends_with(" 920k / 1M (92%)"), "{more}");
    assert_eq!(more.chars().count(), line.chars().count());
}

#[test]
fn the_dreams_share_of_the_bar_is_dim_and_marked() {
    let mut h = harness(120, 40, false);
    common::spend(&h.fx, &daily(Some(1_000_000)), 700_000, 120_000);
    h.tui.refresh();
    let buf = h.draw();
    let (line, cells) = budget_row(&buf);
    assert!(line.ends_with(" 820k / 1M (82%)  ☾ 120k"), "{line}");
    let ink = buf[cell_of(&buf, "82%")].fg;
    let dim = buf[cell_of(&buf, "820k /")].fg;
    // waking 70% is 16 cells of ink, then the dreams' 12% in dim blocks
    let colours: Vec<Color> = cells[7..31].iter().map(|(_, c)| *c).collect();
    assert!(colours[..16].iter().all(|c| *c == ink), "{line}");
    assert!(colours[16..20].iter().all(|c| *c == dim), "{line}");
    assert_eq!(cells[7 + 19].0, "▋");
}

#[test]
fn a_cap_reached_turns_the_bar_red_and_says_runs_stop() {
    let mut h = harness(120, 40, false);
    common::spend(&h.fx, &daily(Some(800_000)), 700_000, 120_000);
    h.tui.refresh();
    let buf = h.draw();
    let (line, cells) = budget_row(&buf);
    assert!(
        line.ends_with(" 820k / 800k (102%)  ran out · runs stop  ☾ 120k"),
        "{line}"
    );
    assert!(
        cells[7..31].iter().all(|(s, c)| s == "█" && *c == RED),
        "{line}"
    );
    assert_eq!(buf[cell_of(&buf, "102%")].fg, RED);
    assert_eq!(buf[cell_of(&buf, "ran out")].fg, RED);
    assert_ne!(
        buf[cell_of(&buf, "820k /")].fg,
        RED,
        "only what says act now"
    );
    // narrow, the dreams' part gives way before the words that say act now
    let mut h = harness(80, 24, false);
    common::spend(&h.fx, &daily(Some(800_000)), 700_000, 120_000);
    h.tui.refresh();
    let (line, _) = budget_row(&h.draw());
    assert!(line.ends_with(" 820k / 800k (102%)  ran out"), "{line}");
}

#[test]
fn a_run_stopped_by_its_budget_says_which_and_what_it_spent() {
    let mut h = harness(120, 40, false);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    l.set_budgets(
        &Budgets {
            run: Cap {
                tokens: Some(50_000),
                cost: None,
            },
            ..Budgets::default()
        },
        "the test",
    )
    .unwrap();
    let e = common::stopped_by_budget(&h.fx);
    h.tui.refresh();
    h.keys("3");
    h.press(KeyCode::Down);
    let buf = h.draw();
    let s = text(&buf);
    let right = right_pane(&s);
    assert!(right.starts_with(&format!("{e} · done")), "{right}");
    assert!(
        right.contains("spend 51.2k / 50k tokens (102%) · $0.15 · 3 requests"),
        "the run's spend against its cap:\n{right}"
    );
    assert!(
        right.contains("stopped the run token budget ran out: 51.2k of 50k tokens, after 3 turns"),
        "{right}"
    );
    assert!(
        right.contains(
            "◀ Task Triage issues · active · task/1 spend 51.2k tokens · $0.15 · 3 requests"
        ),
        "the Task's spend:\n{right}"
    );
    assert_eq!(buf[cell_of(&buf, "the run token budget")].fg, RED);
    assert_ne!(buf[cell_of(&buf, "51.2k / 50k")].fg, RED, "one red line");
}

// ── /models ─────────────────────────────────────────────────────────────────────

const NO_MODEL: &str = "`deep` names no model yet; /models connects one";

/// Two providers that are ready, one of them without saying so in ASCII, and three that are not:
/// one wants a setting and a key, one a sign-in, one either.
fn roster() -> Roster {
    let provider = |id: &str, name: &str, ready: bool, key: bool, sign_in: bool| Provider {
        id: id.into(),
        name: name.into(),
        ready,
        standing: if ready { "ready · env" } else { "no key" }.into(),
        key,
        sign_in,
        settings: Vec::new(),
    };
    let mut cloud = provider("cloud", "Cloud", false, true, false);
    cloud.settings = vec!["CLOUD_ACCOUNT".into()];
    let model = |provider: &str, id: &str, name: &str| Model {
        provider: provider.into(),
        id: id.into(),
        name: name.into(),
        context_window: 200_000,
        price: Some((4.0, 20.0)),
    };
    let alias = |name: &str| Alias {
        name: name.into(),
        model: None,
        trouble: Some("no model".into()),
    };
    Roster {
        aliases: vec![alias("deep"), alias("fast")],
        providers: vec![
            provider("gone", "Gone", true, true, false),
            provider("hangul", "한글 모델 상점", true, true, false),
            provider("both", "Both", false, true, true),
            cloud,
            provider("plan", "Plan", false, false, true),
        ],
        models: vec![
            model("cloud", "opus-5", "Opus 5"),
            model("cloud", "haiku-4", "Haiku 4"),
            model("gone", "g", "G"),
            model(
                "hangul",
                "깊은-생각-모델-아주-긴-이름을-가진-것-2026-12-25-미리보기-판",
                "깊은 생각",
            ),
        ],
        blocked: Some(NO_MODEL.into()),
    }
}

/// A TUI that knows `roster`, with `/models` open.
fn models(w: u16, h: u16, roster: Roster) -> Harness {
    let mut h = harness(w, h, false);
    *h.sent.roster.borrow_mut() = Some(roster);
    h.tui.refresh();
    h.keys(":/models");
    h.press(KeyCode::Enter);
    h.sent.sent.borrow_mut().clear();
    h
}

impl Harness {
    fn hear(&mut self, job: Job, heard: Heard) {
        self.sent.heard.borrow_mut().push((job, heard));
        self.tui.refresh();
    }

    fn sent(&self) -> Vec<Sent> {
        std::mem::take(&mut self.sent.sent.borrow_mut())
    }
}

#[test]
fn the_header_says_which_models_deep_and_fast_are_and_whether_they_can_be_called() {
    let mut h = harness(80, 24, false);
    assert!(!h.screen().contains("deep"), "nothing is known yet");
    *h.sent.roster.borrow_mut() = Some(roster());
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("✗ deep no model · ✗ fast no model"), "{s}");
    assert!(s.contains(&format!("✗ {NO_MODEL}")), "{s}");
    let buf = h.draw();
    let red = buf[cell_of(&buf, "✗ deep")].fg;
    assert_eq!(red, buf[cell_of(&buf, "✗ `deep`")].fg);

    let mut ready = roster();
    ready.blocked = None;
    ready.aliases[0].model = Some("anthropic/claude-opus-5-5".into());
    ready.aliases[0].trouble = None;
    ready.aliases[1].model = Some("anthropic/claude-haiku-4-5".into());
    ready.aliases[1].trouble = Some("no key".into());
    *h.sent.roster.borrow_mut() = Some(ready);
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("deep claude-opus-5-5 · ✗ fast claude-haiku-4-5 no key"),
        "{s}"
    );
    let buf = h.draw();
    assert_ne!(buf[cell_of(&buf, "claude-opus-5-5")].fg, red);
    assert_eq!(buf[cell_of(&buf, "✗ fast")].fg, red);
    // It stays in the header whatever the view.
    for key in ['1', '2', '3', '4'] {
        h.press(KeyCode::Char(key));
        assert!(h.screen().contains("deep claude-opus-5-5"));
    }
}

#[test]
fn a_key_with_its_setting_is_stored_hidden_and_leads_to_the_models() {
    let mut h = models(80, 24, roster());
    let s = h.screen();
    assert!(s.contains("Which one gets a model?"), "{s}");
    h.press(KeyCode::Enter);
    let s = h.screen();
    // Ready ones first, as the engine ordered them.
    assert!(row_of(&s, "한글 모델 상점") < row_of(&s, "Cloud"), "{s}");
    h.keys("clo");
    let s = h.screen();
    assert!(s.contains("find › clo"), "{s}");
    assert!(!s.contains("한글 모델 상점"), "{s}");
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("CLOUD_ACCOUNT › "));
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Cloud needs CLOUD_ACCOUNT"));
    h.keys("acc");
    h.press(KeyCode::Enter);
    h.keys("sk-1");
    let s = h.screen();
    assert!(s.contains("key › ••••"), "{s}");
    assert!(!s.contains("sk-1"), "{s}");
    h.press(KeyCode::Enter);
    let setting = ("CLOUD_ACCOUNT".to_owned(), "acc".to_owned());
    assert_eq!(
        h.sent(),
        [Sent::Key(1, "cloud".into(), "sk-1".into(), vec![setting])]
    );
    let s = h.screen();
    assert!(s.contains("Storing the key…"), "{s}");
    assert!(!s.contains("sk-1") && !s.contains("••••"), "{s}");

    h.hear(1, Heard::KeyStored(Ok(())));
    let s = h.screen();
    assert!(s.contains("Models › deep › Cloud"), "{s}");
    assert!(s.contains("haiku-4") && s.contains("200k  $4 / $20"), "{s}");
    h.keys("OPUS 5");
    let s = h.screen();
    assert!(!s.contains("haiku-4"), "{s}");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent(),
        [Sent::Alias("deep".into(), "cloud/opus-5".into())]
    );
    let s = h.screen();
    assert!(s.contains("theseus › deep is cloud/opus-5"), "{s}");
    // The flow is over, and the Console waits for a goal.
    h.keys("Sort");
    assert!(h.screen().contains("you › Sort"));
}

#[test]
fn leaving_drops_the_key_and_a_late_outcome_changes_nothing() {
    let mut h = models(80, 24, roster());
    h.press(KeyCode::Enter);
    h.keys("cloud");
    h.press(KeyCode::Enter);
    h.keys("a");
    h.press(KeyCode::Enter);
    h.keys("sk-1");
    h.press(KeyCode::Esc);
    h.press(KeyCode::Enter); // on the setting again, which wants to be typed again
    assert!(h.screen().contains("Cloud needs CLOUD_ACCOUNT"));
    h.keys("a");
    h.press(KeyCode::Enter);
    assert!(!h.screen().contains('•'));
    h.keys("sk-2");
    h.press(KeyCode::Enter);
    h.press(KeyCode::Esc);
    let cancelled = h.sent().pop();
    assert_eq!(cancelled, Some(Sent::Cancel(1)));
    let before = h.screen();
    assert!(before.contains("key › "), "{before}");
    h.hear(1, Heard::KeyStored(Ok(())));
    assert_eq!(h.screen(), before);

    // A failure is said where the key can be typed again.
    h.keys("sk-3");
    h.press(KeyCode::Enter);
    h.hear(2, Heard::KeyStored(Err("auth.json: disk full".into())));
    let s = h.screen();
    assert!(
        s.contains("auth.json: disk full") && s.contains("key › "),
        "{s}"
    );
}

#[test]
fn a_sign_in_shows_its_page_whole_takes_a_pasted_address_and_can_be_cancelled() {
    let mut h = models(80, 24, roster());
    h.press(KeyCode::Enter);
    h.keys("both");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("Sign in to Both") && s.contains("Use an API key"),
        "{s}"
    );
    h.press(KeyCode::Enter);
    assert_eq!(h.sent(), [Sent::SignIn(1, "both".into())]);
    let ask = |message: &str, options: &[(&str, &str)], secret| {
        Heard::Asked(Question {
            message: message.into(),
            options: options
                .iter()
                .map(|(a, l)| ((*a).into(), (*l).into()))
                .collect(),
            secret,
        })
    };
    h.hear(
        1,
        ask(
            "How?",
            &[("browser", "This machine"), ("device", "Another")],
            false,
        ),
    );
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    assert_eq!(h.sent(), [Sent::Answered(1, "device".into())]);

    let url = format!(
        "https://sign.in/authorize?state={}",
        "0123456789".repeat(40)
    );
    h.hear(1, Heard::Open { url: url.clone() });
    h.hear(1, ask("Paste the address it ends on here:", &[], false));
    let s = h.screen();
    // The address starts each of its rows at the edge, so the rows joined are the address.
    let rows: String = s.lines().skip(row_of(&s, "https://")).take(6).collect();
    assert!(rows.starts_with(&url), "{s}");
    assert!(s.contains("answer › ") && s.contains("Esc cancel"), "{s}");
    h.keys("http://localhost/?code=c&state=s");
    h.press(KeyCode::Enter);
    let pasted = "http://localhost/?code=c&state=s".to_owned();
    assert_eq!(h.sent(), [Sent::Answered(1, pasted)]);

    h.hear(
        1,
        Heard::Code {
            url: "https://sign.in/device".into(),
            code: "ABCD-1234".into(),
        },
    );
    assert!(h.screen().contains("code  ABCD-1234"));
    // A secret answer is hidden like a key.
    h.hear(1, ask("Client secret:", &[], true));
    h.keys("hush");
    let s = h.screen();
    assert!(s.contains("answer › ••••") && !s.contains("hush"), "{s}");
    h.press(KeyCode::Esc);
    assert_eq!(h.sent(), [Sent::Cancel(1)]);
    let s = h.screen();
    assert!(
        s.contains("Sign in to Both") && !s.contains("ABCD-1234"),
        "{s}"
    );

    // F-keys leave at once, and end the sign-in too.
    h.press(KeyCode::Enter);
    h.sent();
    h.press(KeyCode::F(2));
    assert_eq!(h.sent(), [Sent::Cancel(2)]);
    assert_eq!(h.tui.view(), View::Thread);
    let s = h.screen();
    assert!(!s.contains("Models ›"), "{s}");
    h.hear(2, Heard::SignInEnded(Ok(())));
    assert!(!h.screen().contains("Models ›"));
}

#[test]
fn a_ready_provider_leads_to_its_models_and_tab_keys_it_anew() {
    let mut h = models(80, 24, roster());
    h.press(KeyCode::Enter);
    h.press(KeyCode::Tab);
    assert!(h.screen().contains("key › "));
    h.press(KeyCode::Esc);
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Which model is `deep`?"));
    // The provider went away since: the engine refuses, and the way back in is on screen.
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("Gone has no key") && s.contains("find › "),
        "{s}"
    );
    for _ in 0..2 {
        h.press(KeyCode::Esc);
    }
    assert!(!h.screen().contains("Models"));
}

#[test]
fn wide_characters_and_small_screens_keep_every_step_whole() {
    let steps: [&[KeyCode]; 5] = [
        &[],
        &[KeyCode::Enter],
        &[KeyCode::Enter, KeyCode::Down, KeyCode::Enter],
        &[
            KeyCode::Enter,
            KeyCode::Down,
            KeyCode::Tab,
            KeyCode::Char('키'),
        ],
        &[
            KeyCode::Enter,
            KeyCode::Char('p'),
            KeyCode::Char('l'),
            KeyCode::Enter,
        ],
    ];
    for (w, hh) in [(40, 12), (80, 24), (120, 40), (200, 50)] {
        for keys in steps {
            let mut h = models(w, hh, roster());
            keys.iter().for_each(|key| h.press(*key));
            let url = "https://sign.in/".to_owned() + &"x".repeat(900);
            h.hear(1, Heard::Open { url });
            h.hear(
                1,
                Heard::Asked(Question {
                    message: "Paste:".into(),
                    options: Vec::new(),
                    secret: false,
                }),
            );
            let s = h.screen();
            for line in s.lines() {
                assert_eq!(UnicodeWidthStr::width(line), usize::from(w), "{s}");
            }
        }
    }
    let mut h = models(80, 24, roster());
    for key in steps[2] {
        h.press(*key);
    }
    let s = h.screen();
    let row = s.lines().nth(row_of(&s, "깊은-생각-모델")).unwrap();
    assert!(row.contains('…') && row.contains("200k  $4 / $20"), "{s}");
}

#[test]
fn a_list_of_every_model_filters_as_fast_as_one_types() {
    let mut all = roster();
    all.models = (0..1752)
        .map(|n| Model {
            provider: "hangul".into(),
            id: format!("vendor-{}/model-{n}", n % 40),
            name: format!("Model {n}"),
            context_window: 1_000_000,
            price: None,
        })
        .collect();
    let mut h = models(120, 40, all);
    h.press(KeyCode::Enter);
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    let mut took = Vec::new();
    for ch in "model-1751".chars() {
        let at = Instant::now();
        h.press(KeyCode::Char(ch));
        h.draw();
        took.push(at.elapsed());
    }
    let s = h.screen();
    assert!(s.contains("vendor-31/model-1751"), "{s}");
    assert!(!s.contains("model-1750"), "{s}");
    // Unoptimized and beside other tests, so one press may be starved; a slow filter slows them
    // all. A key press is felt from about 100 ms.
    took.sort();
    assert!(
        took[took.len() / 2] < Duration::from_millis(100),
        "{took:?}"
    );
}

#[test]
fn a_key_never_shows_in_debug_output() {
    let key = Hidden::new("sk-1");
    assert!(!format!("{key:?}").contains("sk-1"));
    assert_eq!(key.expose(), "sk-1");
}
