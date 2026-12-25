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
use theseus_genesis::{Event, Genesis, Line, STARTER, Stage, Store};
use theseus_ledger::{
    Attempt, Budgets, Cap, EntryId, EntryKind, Ledger, MessageId, NewExecution, NewLogEntry,
    NewRun, NewTask, Origin, PetitionId, PlankSet, Ref, RunId, TaskId, TaskStatus,
};
use theseus_tui::{
    Alias, Bridge, ColorMode, Heard, Hidden, Job, Model, Provider, Question, Reply, Roster,
    Speaking, Tui, TuiOptions, View,
};
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, PartialEq)]
enum Sent {
    Submit(String),
    Answer(PetitionId, String),
    Correct(EntryId, String),
    Discuss(PetitionId, String),
    Decide(TaskId, bool),
    Stop(TaskId),
    Hush,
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
    /// When set, a plain line begins a first goal, kept in this ledger.
    first: Rc<RefCell<Option<PathBuf>>>,
    speaking: Rc<RefCell<Option<Speaking>>>,
    /// The models as they stand, until the TUI has taken them.
    roster: Rc<RefCell<Option<Roster>>>,
    heard: Rc<RefCell<Vec<(Job, Heard)>>>,
    /// Why every message is refused.
    refuses: Rc<RefCell<Option<String>>>,
}

impl Bridge for Recorder {
    fn submit(&mut self, line: &str) -> Reply {
        self.sent.borrow_mut().push(Sent::Submit(line.to_owned()));
        if let Some(why) = self.refuses.borrow().clone() {
            return Err(why);
        }
        if self.first.borrow().is_some() && !line.starts_with('/') {
            return self.first_goal(Event::Begun { goal: line.into() });
        }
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
    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[("/dispatch", "Send crews to the tasks that are ready")]
    }
    fn discuss(&mut self, petition: PetitionId, text: &str) -> Reply {
        let sent = Sent::Discuss(petition, text.to_owned());
        self.sent.borrow_mut().push(sent);
        Ok(String::new())
    }
    fn decide(&mut self, offer: TaskId, start: bool) -> Reply {
        self.sent.borrow_mut().push(Sent::Decide(offer, start));
        if let Some(path) = self.ledger.borrow().as_ref() {
            let l = Ledger::open(path).map_err(|e| e.to_string())?;
            l.decide_offer(offer, start).map_err(|e| e.to_string())?;
        }
        Ok(String::new())
    }
    fn stop(&mut self, task: TaskId) -> Reply {
        self.sent.borrow_mut().push(Sent::Stop(task));
        if let Some(path) = self.ledger.borrow().as_ref() {
            let l = Ledger::open(path).map_err(|e| e.to_string())?;
            l.stop_task(task).map_err(|e| e.to_string())?;
        }
        Ok(String::new())
    }
    fn speaking(&self) -> Option<Speaking> {
        self.speaking.borrow().clone()
    }
    fn hush(&mut self) -> bool {
        self.sent.borrow_mut().push(Sent::Hush);
        true
    }
    fn news(&mut self) -> Vec<Reply> {
        std::mem::take(&mut self.news.borrow_mut())
    }
    fn at_sea(&self) -> usize {
        self.at_sea.get()
    }
    fn genesis(&mut self) -> Option<Genesis> {
        let path = self.first.borrow().clone()?;
        Store::open(&path).unwrap().load().unwrap()
    }
    fn first_goal(&mut self, event: Event) -> Reply {
        let path = self.first.borrow().clone().ok_or("no first goal here")?;
        let store = Store::open(&path).unwrap();
        store.append(&event).map_err(|e| e.to_string())?;
        Ok(String::new())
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

/// The TUI as it opens: on the conversation, with nothing said yet.
fn opened(w: u16, h: u16) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let fx = common::build(dir.path());
    let sent = Recorder::default();
    let mut opts = TuiOptions::new(&fx.ledger, &fx.world, Box::new(sent.clone()));
    opts.motion = false;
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

/// The TUI on the Log.
fn harness(w: u16, h: u16) -> Harness {
    let mut h = opened(w, h);
    h.go(View::Log);
    h
}

impl Harness {
    fn go(&mut self, view: View) {
        let n = match view {
            View::Chat => 1,
            View::World => 2,
            View::Thread => 3,
            View::Deck => 4,
            View::Log => 5,
        };
        self.press(KeyCode::F(n));
        assert_eq!(self.tui.view(), view);
    }

    fn ctrl(&mut self, ch: char) -> bool {
        self.tui
            .key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL))
    }

    /// On the Deck's first petition: the answer `n` to the right of `why`, chosen.
    fn answer(&mut self, n: usize) {
        for _ in 0..n {
            self.press(KeyCode::Right);
        }
        self.press(KeyCode::Enter);
    }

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
fn the_log_opens_on_the_night_watch_with_the_dream_in_italics() {
    let mut h = harness(120, 40);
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
}

#[test]
fn day_watch_shows_the_captain_and_the_correction() {
    let mut h = harness(120, 40);
    h.press(KeyCode::PageDown);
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
    let mut h = harness(120, 40);
    h.press(KeyCode::PageDown); // day watch; its first entry is the failure, citing exec/1#1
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
    let mut h = harness(120, 40);
    h.press(KeyCode::Enter); // night watch, the rehearsal, citing the dream execution
    let s = h.screen();
    let dream = format!("{} · done · ☾ dream · shipwright", h.fx.ids.dream);
    assert!(s.contains(&dream), "{s}");
    assert!(!s.contains("origin="), "no raw field names:\n{s}");
    assert!(s.contains("ran outside a run: it serves no Task"), "{s}");
}

#[test]
fn a_new_entry_arrives_marked_until_seen() {
    let mut h = harness(120, 40);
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
    let mut h = harness(100, 24);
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
        below > 0 && s.contains(&format!("↓ {below} new · End latest")),
        "{s}"
    );
    h.press(KeyCode::End);
    let s = h.screen();
    assert!(s.contains("Rehearsal 14 finished"), "{s}");
    assert!(!s.contains("new · End latest"), "{s}");
}

#[test]
fn nothing_is_drawn_at_rest() {
    let mut h = harness(120, 40);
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
    let mut h = harness(80, 24);
    h.go(View::Deck);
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
    assert!(s.contains(" why  approve  reject  amend  discuss "), "{s}");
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
    let mut h = harness(120, 40);
    h.go(View::Deck);
    let buf = h.draw();
    let red = Color::Rgb(0xe8, 0x35, 0x2f);
    let flag = cell_of(&buf, "⚑ The pricing");
    assert_eq!(buf[flag].fg, red, "the ⚑ under the cursor");
    let ink = Color::Rgb(0xee, 0xf1, 0xf6);
    assert_eq!(buf[flag].bg, ink, "is on the cursor's reversed row");
    // while something is typed the row is only chosen
    h.keys("y");
    let buf = h.draw();
    let flag = cell_of(&buf, "⚑ The pricing");
    assert_eq!(buf[flag].fg, red);
    assert_ne!(buf[flag].bg, ink);
}

#[test]
fn answering_a_petition_leaves_a_receipt_and_wakes_its_execution() {
    let mut h = harness(120, 40);
    *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.clone());
    h.go(View::Deck);
    h.answer(1);
    let s = h.screen();
    assert!(
        s.contains(&format!("⚑ Your answer to {}", h.fx.ids.open)) && s.contains("› approve"),
        "approve is filled in, not sent:\n{s}"
    );
    assert!(h.sent.sent.borrow().is_empty());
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
    let mut h = harness(120, 40);
    h.go(View::Deck);
    h.answer(3);
    h.keys("only for new customers");
    // no ledger: the recorder answers Ok but nothing changes, so refuse through a closed ledger
    *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.parent().unwrap().join("gone/none.db"));
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("› amend: only for new customers"), "{s}");
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(s.contains("1 draft set aside"), "{s}");
    // back on the petition, the draft is where it was left, whichever answer reopens it
    h.press(KeyCode::Left);
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("› amend: only for new customers"));
}

#[test]
fn quitting_with_voyages_at_sea_asks_once_more() {
    let mut h = harness(120, 40);
    h.sent.at_sea.set(1);
    assert!(h.ctrl('c'));
    let s = h.screen();
    let said = "1 voyage at sea waits until you open Theseus here again";
    assert!(
        s.contains(said) && s.contains("Ctrl+C again to quit"),
        "{s}"
    );
    assert!(!h.ctrl('c'));
    assert!(!harness(120, 40).ctrl('c'));
}

#[test]
fn a_message_goes_to_the_bridge_from_any_view_and_the_reply_shows_in_the_chat() {
    let mut h = harness(120, 40);
    // no key opens the box: letters go to it, also ones that once moved the view or quit
    h.keys("quit 3 jobs");
    assert_eq!(h.tui.view(), View::Log, "typing does not leave the view");
    assert!(h.screen().contains("› quit 3 jobs"));
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Submit("quit 3 jobs".into())]
    );
    assert_eq!(h.tui.view(), View::Chat);
    let s = h.screen();
    assert!(s.contains("●  quit 3 jobs"), "{s}");
    assert!(s.contains("│  received: quit 3 jobs"), "{s}");
}

#[test]
fn a_correction_request_goes_through_the_bridge_and_a_refusal_keeps_it() {
    let mut h = harness(120, 40);
    h.press(KeyCode::PageDown);
    h.ctrl('e');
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
    let mut h = harness(120, 40);
    h.go(View::Thread);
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
    let mut h = harness(120, 40);
    h.go(View::World);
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
    h.press(KeyCode::Backspace);
    assert!(h.screen().contains("Vision · stable"));
    // a key that does nothing says why
    h.press(KeyCode::Backspace);
    assert!(h.screen().contains("nothing to go back to"));
}

#[test]
fn a_settled_concept_carries_no_mark_and_a_draft_does() {
    let mut h = harness(120, 40);
    h.go(View::World);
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

const INK: Color = Color::Rgb(0xee, 0xf1, 0xf6);

#[test]
fn it_opens_on_a_box_to_talk_in_at_the_end_of_the_thread() {
    let mut h = opened(120, 40);
    assert_eq!(h.tui.view(), View::Chat);
    let buf = h.draw();
    let s = text(&buf);
    assert!(s.contains("I'm Theseus. What shall we work on?"), "{s}");
    assert!(s.contains("Type here"), "{s}");
    let title = cell_of(&buf, "Talk to Theseus");
    assert_eq!(buf[title].fg, INK, "the box is bright");
    // the ship is there and dimmer than the box
    let moon: Vec<Color> = buf
        .content()
        .iter()
        .filter(|c| ('\u{2801}'..='\u{28ff}').contains(&c.symbol().chars().next().unwrap()))
        .map(|c| c.fg)
        .collect();
    assert!(moon.len() > 300, "{}:\n{s}", moon.len());
    assert!(
        !moon.contains(&INK),
        "nothing in the scene outshines the box"
    );
    // the red thread runs unbroken from under the hull into the corner of the box
    let corner = cell_of(&buf, "┢");
    let (mut x, mut y) = (corner.0, corner.1 - 1);
    while buf[(x, y)].symbol() == "│" {
        assert_eq!(buf[(x, y)].fg, RED);
        y -= 1;
    }
    assert_eq!(buf[(x, y)].symbol(), "╭", "{s}");
    x += 1;
    while buf[(x, y)].symbol() == "─" {
        assert_eq!(buf[(x, y)].fg, RED);
        x += 1;
    }
    assert_eq!((buf[(x, y)].symbol(), x), ("╯", 60), "{s}");
    assert_eq!(buf[(x, y - 1)].symbol(), "│", "{s}");
    // the cursor waits in the box
    let at = h.term.get_cursor_position().unwrap();
    assert_eq!((at.x, at.y), (corner.0 + 4, corner.1 + 1));
}

#[test]
fn the_first_key_is_typed_even_while_the_thread_still_runs() {
    let mut h = opened(120, 40);
    let mut opts = TuiOptions::new(&h.fx.ledger, &h.fx.world, Box::new(h.sent.clone()));
    opts.color = Some(ColorMode::TrueColor);
    h.tui = Tui::new(opts).unwrap();
    let s = h.screen();
    assert!(!s.contains('╭'), "the thread has only begun:\n{s}");
    assert!(h.tui.needs_draw(), "and moves");
    h.keys("h");
    let s = h.screen();
    assert!(s.contains("› h"), "{s}");
    assert!(s.contains('╭'), "the thread is there at once:\n{s}");
}

#[test]
fn an_example_can_be_sent_and_the_opening_screen_gives_way() {
    let mut h = opened(120, 40);
    h.press(KeyCode::Enter);
    assert!(
        h.sent.sent.borrow().is_empty(),
        "an empty box sends nothing"
    );
    h.press(KeyCode::Down);
    assert!(h.screen().contains("› Read this project"));
    h.press(KeyCode::Enter);
    let example = "Read this project and tell me what needs work";
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Submit(example.into())]
    );
    let s = h.screen();
    assert!(!s.contains("What shall we work on"), "{s}");
    assert!(s.contains(&format!("●  {example}")), "{s}");
    assert!(s.contains("Talk to Theseus"), "the box stays:\n{s}");
}

#[test]
fn the_opening_screen_says_when_something_needs_you() {
    let s = opened(120, 40).screen();
    assert!(s.contains("⚑ 1 needs you · F4 opens the Deck"), "{s}");
}

#[test]
fn the_box_is_on_every_view_at_every_size() {
    for (w, ht) in [(40, 12), (60, 16), (80, 24), (120, 40), (200, 60)] {
        let mut h = opened(w, ht);
        for _ in 0..5 {
            let s = h.screen();
            assert!(s.contains("Talk to Theseus"), "{w}×{ht}:\n{s}");
            h.press(KeyCode::Tab);
        }
        assert_eq!(h.tui.view(), View::Chat, "Tab comes back around");
        h.keys(&"long words ".repeat(60));
        h.press(KeyCode::Home);
        for _ in 0..5 {
            h.screen();
            h.press(KeyCode::Tab);
        }
    }
}

#[test]
fn the_conversation_scrolls_back_and_follows_again_at_the_end() {
    let mut h = opened(100, 24);
    for n in 1..=20 {
        h.keys(&format!("message {n}."));
        h.press(KeyCode::Enter);
    }
    let s = h.screen();
    assert!(s.contains("●  message 20."), "{s}");
    assert!(!s.contains("●  message 1."), "{s}");
    h.press(KeyCode::Home);
    let s = h.screen();
    assert!(s.contains("●  message 1."), "{s}");
    assert!(s.contains("more · End latest"), "{s}");
    // news does not pull the reader down
    h.sent.news.borrow_mut().push(Ok("a crew came home".into()));
    h.tui.refresh();
    assert!(h.screen().contains("●  message 1."));
    // half a message does not stop the reading
    h.keys("wait");
    h.press(KeyCode::PageDown);
    assert!(!h.screen().contains("●  message 1."));
    for _ in 0..20 {
        h.press(KeyCode::PageDown);
    }
    assert!(h.screen().contains("a crew came home"));
    h.sent.news.borrow_mut().push(Ok("and another".into()));
    h.tui.refresh();
    assert!(h.screen().contains("and another"), "at the end it follows");
}

#[test]
fn a_slash_lists_the_commands_and_enter_runs_the_one_chosen() {
    let mut h = opened(120, 40);
    h.keys("/");
    let s = h.screen();
    for name in ["/why", "/dispatch", "/help"] {
        assert!(row_of(&s, name) < row_of(&s, "Talk to Theseus"), "{s}");
    }
    // a command that wants more is filled in, not sent
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("› /why "));
    h.press(KeyCode::Esc);
    h.keys("/di");
    assert!(!h.screen().contains("/why"));
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Submit("/dispatch".into())]
    );
    // help names the same commands, and never reaches the bridge
    h.keys("/help");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("/dispatch   Send crews"), "{s}");
    assert_eq!(h.sent.sent.borrow().len(), 1);
}

#[test]
fn pasted_lines_are_typed_not_sent() {
    let mut h = opened(120, 40);
    h.tui.paste("first line\nsecond line\n");
    assert!(h.screen().contains("› first line second line"));
    assert!(h.sent.sent.borrow().is_empty());
}

#[test]
fn a_stray_enter_on_a_petition_answers_nothing() {
    let mut h = opened(120, 40);
    h.go(View::Deck);
    h.press(KeyCode::Enter);
    h.press(KeyCode::Enter);
    assert!(h.sent.sent.borrow().is_empty());
    // leaving the Deck half way through an answer keeps it, and the box talks again
    h.answer(1);
    h.press(KeyCode::Tab);
    let s = h.screen();
    assert!(s.contains("Talk to Theseus"), "{s}");
    assert!(s.contains("1 draft set aside"), "{s}");
}

#[test]
fn the_header_carries_state_not_brand() {
    let mut h = harness(120, 40);
    let buf = h.draw();
    let s = text(&buf);
    let header: String = s.lines().take(3).collect::<Vec<_>>().join("\n");
    for slop in ["T H E S E U S", "aegean", "budget", "executions ·", "live"] {
        assert!(!header.contains(slop), "{slop}:\n{header}");
    }
    // the work in hand, from goal to Task
    assert!(
        header.contains("Halve the maintenance burden › Repo hygiene › Triage issues"),
        "{header}"
    );
    // red is for what needs you
    let red = Color::Rgb(0xe8, 0x35, 0x2f);
    let reds: String = (0..3)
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
    let mut tui = Tui::new(opts).unwrap();
    let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
    term.draw(|f| tui.render(f)).unwrap();
    let s = text(term.backend().buffer());
    assert!(!s.contains("ledger"), "a first run opens clean:\n{s}");
    tui.key(KeyEvent::new(KeyCode::F(5), KeyModifiers::NONE));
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
fn news_from_the_engine_shows_in_the_chat_and_marks_its_tab() {
    let mut h = harness(120, 40);
    h.sent.news.borrow_mut().extend([
        Ok("task/3 \"Sort the notes\": t1-1 reported done — sorted".to_owned()),
        Err("\"Chart the reef\" did not set sail: role reefer: no such role".to_owned()),
    ]);
    assert!(!h.screen().contains("reported done"));
    h.tui.refresh();
    assert!(h.screen().contains(" Chat • "));
    h.go(View::Chat);
    let s = h.screen();
    assert!(!s.contains("Chat •"), "{s}");
    assert!(
        s.contains("│  task/3 \"Sort the notes\": t1-1 reported done — sorted"),
        "{s}"
    );
    assert!(s.contains("✗  \"Chart the reef\" did not set sail"), "{s}");
    h.tui.refresh();
    assert_eq!(h.screen().matches("reported done").count(), 1, "heard once");
}

#[test]
fn why_goes_to_the_record_and_never_reaches_the_bridge() {
    let mut h = harness(120, 40);
    let ids = h.fx.ids;
    let why = |h: &mut Harness, target: &str| {
        h.keys(&format!("/why {target}"));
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

    // A refusal keeps the line in the box to try again.
    let s = why(&mut h, "exec/999");
    assert!(s.contains("✗  exec/999 is not on the Deck"), "{s}");
    assert!(s.contains("› /why exec/999"), "the line stays to fix:\n{s}");
    for _ in "exec/999".chars() {
        h.press(KeyCode::Backspace);
    }
    h.keys("no/such/thing.md");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("✗  no/such/thing.md: no such record or concept"),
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
    let mut h = harness(120, 40);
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
    let mut h = harness(120, 40);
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
    let mut h = harness(120, 40);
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
    let mut h = harness(120, 40);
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
    let mut h = harness(70, 24);
    common::spend(&h.fx, &daily(Some(800_000)), 700_000, 120_000);
    h.tui.refresh();
    let (line, _) = budget_row(&h.draw());
    assert!(line.ends_with(" 820k / 800k (102%)  ran out"), "{line}");
}

#[test]
fn a_run_stopped_by_its_budget_says_which_and_what_it_spent() {
    let mut h = harness(120, 40);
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
    h.go(View::Deck);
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

/// The TUI as a first run finds it: a World nobody has written yet and an empty ledger, with a
/// bridge that keeps the first goal.
fn blank(w: u16, h: u16) -> Harness {
    let mut x = opened(w, h);
    x.fx.world = x._dir.path().join("blank");
    x.fx.ledger = x._dir.path().join("blank.sqlite");
    std::fs::create_dir(&x.fx.world).unwrap();
    std::fs::write(x.fx.world.join("world.md"), STARTER).unwrap();
    Ledger::open(&x.fx.ledger).unwrap();
    *x.sent.first.borrow_mut() = Some(x.fx.ledger.clone());
    x.tui = again(&x);
    x
}

/// Another TUI on the same ship.
fn again(x: &Harness) -> Tui {
    let mut opts = TuiOptions::new(&x.fx.ledger, &x.fx.world, Box::new(x.sent.clone()));
    opts.motion = false;
    opts.color = Some(ColorMode::TrueColor);
    Tui::new(opts).unwrap()
}

impl Harness {
    fn say(&mut self, line: &str) {
        self.keys(line);
        self.press(KeyCode::Enter);
    }
    fn first(&self) -> Genesis {
        Store::open(&self.fx.ledger)
            .unwrap()
            .load()
            .unwrap()
            .unwrap()
    }
    /// The bridge's screen, with the first goal at its card.
    fn at_card(w: u16, h: u16) -> Harness {
        let mut x = blank(w, h);
        x.say("Build a booking app");
        x.say("small salons");
        x.press(KeyCode::Down);
        x.press(KeyCode::Enter);
        x.press(KeyCode::Up); // the last choice: Skip
        x.press(KeyCode::Enter);
        x
    }
}

#[test]
fn a_first_goal_is_asked_about_and_laid_on_one_card() {
    let mut h = blank(110, 40);
    let s = h.screen();
    assert!(s.contains("Tell me your first goal"), "{s}");
    h.say("Build a booking app");
    let s = h.screen();
    assert!(
        s.contains("Who will use it first?") && s.contains("My team"),
        "{s}"
    );
    assert_eq!(s.matches("Build a booking app").count(), 1, "{s}");
    assert!(
        s.chars()
            .filter(|c| ('\u{2801}'..='\u{28ff}').contains(c))
            .count()
            > 200,
        "{s}"
    );
    // a question back is talk, and the question stays open under it
    h.say("why?");
    let s = h.screen();
    assert!(
        row_of(&s, "good enough") < row_of(&s, "Who will use it first?"),
        "{s}"
    );
    assert_eq!(h.first().who, theseus_genesis::Answer::None);
    // Enter with nothing picked decides nothing
    h.press(KeyCode::Enter);
    assert_eq!(h.first().asking(), Some(Line::Who));

    let mut h = Harness::at_card(110, 40);
    let s = h.screen();
    assert!(
        s.contains("This is what I understood") && s.contains("Looks right, start"),
        "{s}"
    );
    assert!(s.contains("What wins       not decided yet"), "{s}");
    for word in ["Genesis", "Voyage", "Vision", "Principle"] {
        assert!(!s.contains(word), "{word} on screen:\n{s}");
    }
}

#[test]
fn talk_at_the_card_decides_nothing_and_only_the_card_on_screen_is_agreed_to() {
    let mut h = Harness::at_card(110, 40);
    h.screen();
    for line in ["yes", "ok start", "Looks right, start", "is this saved?"] {
        h.say(line);
        assert_eq!(h.first().stage, Stage::Card, "{line}");
    }
    let s = h.screen();
    assert!(
        row_of(&s, "is this saved?") < row_of(&s, "This is what I understood"),
        "{s}"
    );
    // a line is changed on the card, and the card asks again
    h.press(KeyCode::Down);
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Type the new wording"));
    h.say("Quick to use, always");
    let s = h.screen();
    assert!(s.contains("What wins       Quick to use, always"), "{s}");
    assert_eq!(h.first().stage, Stage::Card);
    // another screen changes it while this one shows the version before
    let store = Store::open(&h.fx.ledger).unwrap();
    let elsewhere = Event::Edited {
        line: Line::Goal,
        text: "Build a till".into(),
    };
    store.append(&elsewhere).unwrap();
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert_eq!(h.first().stage, Stage::Card, "{s}");
    assert!(
        s.contains("the card changed since you saw it") && s.contains("Build a till"),
        "{s}"
    );
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    assert_eq!(h.first().agreed.unwrap().0, 3);
    assert!(h.screen().contains("Agreed. I hold the work to this"));
}

#[test]
fn a_first_goal_fits_small_terminals_and_goes_on_after_a_restart() {
    for (w, hh) in [(80, 24), (60, 20), (40, 14), (200, 60)] {
        let mut h = Harness::at_card(w, hh);
        let s = h.screen();
        assert!(
            s.contains("Looks right, start") && s.contains("Change it…"),
            "{w}x{hh}\n{s}"
        );
    }
    let h = Harness::at_card(110, 40);
    let mut tui = again(&h);
    let mut term = Terminal::new(TestBackend::new(110, 40)).unwrap();
    term.draw(|f| tui.render(f)).unwrap();
    let s = text(term.backend().buffer());
    assert!(
        s.contains("small salons") && s.contains("Looks right, start"),
        "{s}"
    );
}

// ── the conversation ────────────────────────────────────────────────────────────

/// A conversation written through the ledger's own API, as the engine writes it.
struct Talk {
    l: Ledger,
    id: TaskId,
}

impl Talk {
    fn new(h: &Harness) -> Talk {
        *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.clone());
        let l = Ledger::open(&h.fx.ledger).unwrap();
        let id = l.open_conversation("Talk", "world.md").unwrap();
        Talk { l, id }
    }

    fn say(&self, text: &str) -> MessageId {
        self.l.say(self.id, text, None).unwrap()
    }

    fn run(&self, task: TaskId) -> NewRun {
        NewRun {
            task,
            origin: Origin::Waking,
            role: "theseus".into(),
            model: "deep".into(),
            plank_set: PlankSet::default(),
            world: None,
        }
    }

    fn begin(&self, message: MessageId) -> RunId {
        let run = self.run(self.id);
        self.l
            .create_reply(message, &run, &Attempt::default())
            .unwrap()
    }

    fn turn(&self, run: RunId, text: &str) {
        let body = serde_json::json!({
            "role": "assistant", "content": [{ "type": "text", "text": text }]
        });
        self.l
            .append_session(run, &[(EntryKind::Message, body)])
            .unwrap();
    }

    fn end(&self, run: RunId, stop: serde_json::Value) {
        self.l
            .append_session(run, &[(EntryKind::End, stop)])
            .unwrap();
    }

    fn answer(&self, message: MessageId, text: &str) -> RunId {
        let run = self.begin(message);
        self.turn(run, text);
        run
    }

    fn offer(&self, run: RunId, call: &str, title: &str) -> TaskId {
        let code = NewExecution {
            run_id: None,
            code: "1".into(),
            origin: Origin::Waking,
            plank_set: PlankSet::default(),
            role: "theseus".into(),
            model: None,
        };
        let e = self.l.create_call_execution(run, call, &code).unwrap();
        self.l
            .create_task(&NewTask {
                title: title.into(),
                serves: "goals/voyage-hygiene.md".into(),
                status: TaskStatus::Proposed,
                parent: Some(self.id),
                created_by: Some((e, 1)),
            })
            .unwrap()
    }
}

#[test]
fn an_answer_shows_under_its_message_and_an_offer_waits_for_a_choice() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("What needs work?"), "The issues pile up.");
    let task = talk.offer(run, "c1", "Every open issue has a label");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("●  What needs work?"), "{s}");
    assert!(s.contains("│  The issues pile up."), "{s}");
    assert!(s.contains("◇  Every open issue has a label"), "{s}");
    assert!(s.contains(&format!("{task} · serves Repo hygiene")), "{s}");
    // a stray Enter starts nothing
    h.press(KeyCode::Enter);
    assert!(h.sent.sent.borrow().is_empty());
    // not yet: written down, and it can still be started
    h.press(KeyCode::Right);
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("you said not yet"), "{s}");
    assert!(!s.contains("Not yet"), "said once is enough:\n{s}");
    h.press(KeyCode::Right);
    assert!(h.screen().contains("Enter do it"));
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Decide(task, false), Sent::Decide(task, true)]
    );
    let s = h.screen();
    assert!(s.contains("at work · 0 steps"), "{s}");
    assert!(!s.contains("Start it"), "{s}");

    let crew = talk.l.create_run(&talk.run(task)).unwrap();
    talk.end(
        crew,
        serde_json::json!({ "reason": "concluded", "call": "c", "value": { "report": { "status": "done", "summary": "12 labelled" } } }),
    );
    talk.l.set_task_status(task, TaskStatus::Done).unwrap();
    h.go(View::Log);
    h.tui.refresh();
    assert!(h.screen().contains(" Chat • "), "the result is news");
    h.keys("/why exec/");
    let offered = talk.l.task(task).unwrap().created_by.unwrap().0;
    h.keys(&offered.0.to_string());
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("What needs work?"),
        "the chain names the message:\n{s}"
    );
    h.go(View::Chat);
    let s = h.screen();
    assert!(s.contains("░  Every open issue has a label · done"), "{s}");
    assert!(s.contains("│  12 labelled"), "{s}");
}

#[test]
fn work_under_way_can_be_stopped_where_it_was_offered() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("What needs work?"), "Two things.");
    let first = talk.offer(run, "c1", "Label the issues");
    let second = talk.offer(run, "c2", "Close the stale ones");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    talk.l.decide_offer(first, true).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("Stop it") && s.contains("Start it"), "{s}");
    // the first choice is never the one that ends work, though it stands higher up
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    assert_eq!(h.sent(), [Sent::Decide(second, true)]);
    let crew = talk.l.create_run(&talk.run(first)).unwrap();
    talk.l.create_run(&talk.run(second)).unwrap();
    h.tui.refresh();
    assert_eq!(h.screen().matches("Stop it").count(), 2);

    // past the petition that waits, back up to the first
    for key in [KeyCode::Right, KeyCode::Left, KeyCode::Left, KeyCode::Enter] {
        h.press(key);
    }
    assert_eq!(h.sent(), [Sent::Stop(first)]);
    let s = h.screen();
    assert!(s.contains("stopping"), "{s}");
    assert_eq!(s.matches("Stop it").count(), 1, "the other goes on:\n{s}");

    talk.end(crew, serde_json::json!({ "reason": "aborted" }));
    talk.l.set_task_status(first, TaskStatus::Failed).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("■  Label the issues · stopped"), "{s}");
    assert!(s.contains("You stopped it. What it had done stays."), "{s}");
    assert!(!s.contains("failed"), "a stop is no failure:\n{s}");
    h.go(View::Thread);
    assert!(!h.screen().contains("stopping"));
}

#[test]
fn enter_on_work_on_deck_writes_its_stop_out_and_stops_nothing_yet() {
    let mut h = harness(120, 40);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    let task = l
        .create_task(&NewTask {
            title: "Sweep the deck".into(),
            serves: "goals/voyage-hygiene.md".into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    let run = NewRun {
        task,
        origin: Origin::Waking,
        role: "crew".into(),
        model: "deep".into(),
        plank_set: PlankSet::default(),
        world: None,
    };
    let run = l.create_run(&run).unwrap();
    let code = NewExecution {
        run_id: None,
        code: "1".into(),
        origin: Origin::Waking,
        plank_set: PlankSet::default(),
        role: "crew".into(),
        model: None,
    };
    l.create_call_execution(run, "c1", &code).unwrap();
    h.tui.refresh();
    h.go(View::Deck);
    for _ in 0..12 {
        if h.screen().contains("stop its task") {
            break;
        }
        h.press(KeyCode::Down);
    }
    assert!(h.screen().contains("stop its task"), "{}", h.screen());
    h.press(KeyCode::Enter);
    assert!(h.sent().is_empty(), "written out, not sent");
    let line = format!("/stop {task}");
    assert!(h.screen().contains(&line), "{}", h.screen());
    h.press(KeyCode::Enter);
    assert_eq!(h.sent(), [Sent::Submit(line)]);
}

#[test]
fn a_question_whose_work_was_stopped_asks_nobody_any_more() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let task = talk
        .l
        .create_task(&NewTask {
            title: "Pick a colour".into(),
            serves: "goals/voyage-hygiene.md".into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    let run = talk.l.create_run(&talk.run(task)).unwrap();
    let code = NewExecution {
        run_id: None,
        code: "1".into(),
        origin: Origin::Waking,
        plank_set: PlankSet::default(),
        role: "crew".into(),
        model: None,
    };
    let exec = talk.l.create_call_execution(run, "c1", &code).unwrap();
    let asked = talk.l.park(exec, 1, "Which colour?", None).unwrap();
    h.tui.refresh();
    assert!(h.screen().contains("⚑ 2 needs you") || h.screen().contains("⚑ 2 need you"));
    talk.l.stop_task(task).unwrap();
    talk.l
        .fail_unfinished(run, &serde_json::json!({ "status": "failed" }))
        .unwrap();
    h.tui.refresh();
    assert!(h.screen().contains("⚑ 1 needs you"), "{}", h.screen());
    h.keys(&format!("/why {asked}"));
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Pick a colour"), "{}", h.screen());
}

#[test]
fn an_answer_is_seen_as_it_is_given_and_esc_stops_it() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let first = talk.say("hello");
    talk.say("and another thing");
    let speak = |h: &mut Harness, text: &str, looking| {
        let text = text.to_owned();
        *h.sent.speaking.borrow_mut() = Some(Speaking { text, looking });
        h.tui.refresh_if_due();
    };
    speak(&mut h, "", false);
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("thinking") && s.contains("waits its turn"),
        "{s}"
    );
    let run = talk.begin(first);
    speak(&mut h, "Hello th", false);
    let s = h.screen();
    assert!(s.contains("│  Hello th") && s.contains("answering"), "{s}");
    speak(&mut h, "Hello th", true);
    assert!(h.screen().contains("looking it up"));
    h.press(KeyCode::Esc);
    assert_eq!(h.sent.sent.borrow().as_slice(), [Sent::Hush]);
    // what is over is read from the ledger at once, and says that it was stopped
    talk.end(run, serde_json::json!({ "reason": "aborted" }));
    *h.sent.speaking.borrow_mut() = None;
    h.tui.refresh_if_due();
    let s = h.screen();
    assert!(s.contains("✗  No answer: stopped"), "{s}");
    assert!(!s.contains("answering"), "{s}");
}

#[test]
fn talking_a_petition_over_does_not_answer_it() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("hello"), "Hello.");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    assert!(h.screen().contains(" Talk it over "));
    h.press(KeyCode::Right);
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let open = h.fx.ids.open;
    assert!(h.screen().contains(&format!(" Talk {open} over ")));
    h.keys("Why now?");
    h.press(KeyCode::Enter);
    let said = Sent::Discuss(open, "Why now?".into());
    assert_eq!(h.sent.sent.borrow().as_slice(), std::slice::from_ref(&said));
    assert!(
        h.screen().contains("Talk to Theseus"),
        "the box talks again"
    );
    // and from the Deck, where it is one of the answers
    h.go(View::Deck);
    h.answer(4);
    h.keys("Why now?");
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.sent.borrow().as_slice(), [said.clone(), said]);
    assert_eq!(h.tui.view(), View::Chat);
    assert_eq!(talk.l.open_petitions().unwrap().len(), 1);
}

#[test]
fn a_new_conversation_opens_on_the_first_screen() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    talk.say("hello");
    h.tui.refresh();
    assert!(!h.screen().contains("What shall we work on"));
    Talk::new(&h);
    h.tui.refresh();
    assert!(h.screen().contains("What shall we work on"));
}

// ── /models ─────────────────────────────────────────────────────────────────────

const NO_MODEL: &str = "no model is connected. `deep` names no model yet; /models connects one";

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

/// A TUI on its opening screen that knows `roster`.
fn knows(w: u16, h: u16, roster: Roster) -> Harness {
    let mut h = opened(w, h);
    *h.sent.roster.borrow_mut() = Some(roster);
    h.tui.refresh();
    h
}

/// The same, with `/models` open.
fn models(w: u16, h: u16, roster: Roster) -> Harness {
    let mut h = knows(w, h, roster);
    h.keys("/models");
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
fn the_box_says_which_models_deep_and_fast_are_and_whether_they_can_be_called() {
    let mut h = opened(80, 24);
    assert!(!h.screen().contains("deep"), "nothing is known yet");
    *h.sent.roster.borrow_mut() = Some(roster());
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("✗ deep no model · ✗ fast no model"), "{s}");
    let buf = h.draw();
    let red = buf[cell_of(&buf, "✗ deep")].fg;
    assert_eq!(red, RED);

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
    let quiet = buf[cell_of(&buf, "claude-opus-5-5")].fg;
    assert!(![red, INK].contains(&quiet), "what is well is quiet");
    assert_eq!(buf[cell_of(&buf, "✗ fast")].fg, red);
    // It stays under the box whatever the view.
    for _ in 0..5 {
        h.press(KeyCode::Tab);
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
    assert!(s.contains("┃ › clo"), "{s}");
    assert!(!s.contains("한글 모델 상점"), "{s}");
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("┏━ CLOUD_ACCOUNT ━"));
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Cloud needs CLOUD_ACCOUNT"));
    h.keys("acc");
    h.press(KeyCode::Enter);
    h.keys("sk-1");
    let s = h.screen();
    assert!(s.contains("┏━ API key ━") && s.contains("┃ › ••••"), "{s}");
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
    assert!(s.contains("deep is cloud/opus-5"), "{s}");
    // The flow is over, nothing was said, and the box waits for a message.
    assert!(s.contains("What shall we work on?"), "{s}");
    h.keys("Sort");
    assert!(h.screen().contains("┃ › Sort"));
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
    assert!(before.contains("┏━ API key ━"), "{before}");
    h.hear(1, Heard::KeyStored(Ok(())));
    assert_eq!(h.screen(), before);

    // A failure is said where the key can be typed again.
    h.keys("sk-3");
    h.press(KeyCode::Enter);
    h.hear(2, Heard::KeyStored(Err("auth.json: disk full".into())));
    let s = h.screen();
    assert!(
        s.contains("✗ auth.json: disk full") && s.contains("┏━ API key ━"),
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
    assert!(
        s.contains("┏━ Your answer ━") && s.contains("Esc cancel"),
        "{s}"
    );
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
    assert!(s.contains("┃ › ••••") && !s.contains("hush"), "{s}");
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
    h.press(KeyCode::F(3));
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
    assert!(h.screen().contains("┏━ API key ━"));
    h.press(KeyCode::Esc);
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Which model is `deep`?"));
    // The provider went away since: the engine refuses, and the way back in is on screen.
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("✗ Gone has no key") && s.contains("┏━ Find a provider ━"),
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

#[test]
fn the_opening_screen_without_a_model_says_so_and_names_the_way_out() {
    for (w, ht) in [(80, 24), (200, 60)] {
        let mut h = knows(w, ht, roster());
        let buf = h.draw();
        let s = text(&buf);
        assert!(s.contains("What shall we work on?"), "{w}x{ht}:\n{s}");
        assert!(s.contains(&format!("✗ {NO_MODEL}")), "{w}x{ht}:\n{s}");
        assert_eq!(buf[cell_of(&buf, "✗ no model is")].fg, RED);
        // what waits for the sovereign is not pushed off, nor the ship, nor the examples
        assert!(s.contains("⚑ 1 needs you · F4 opens the Deck"), "{s}");
        assert!(s.contains("Read this project"), "{s}");
        // the thread still ends in the corner of the box, however many lines stand between
        let (x, y) = cell_of(&buf, "┢");
        assert_eq!(buf[(x, y - 1)].symbol(), "│", "{s}");
        // connected elsewhere, it goes quiet by itself
        let mut ready = roster();
        ready.blocked = None;
        *h.sent.roster.borrow_mut() = Some(ready);
        h.tui.refresh();
        assert!(!h.screen().contains("no model is connected"));
    }
    // the smallest screen still names the command
    let s = knows(40, 12, roster()).screen();
    assert!(s.contains("/models"), "{s}");
    // and so does the box once something was said, on every view
    let mut h = knows(80, 24, roster());
    *h.sent.refuses.borrow_mut() = Some(NO_MODEL.into());
    h.go(View::Log);
    assert!(h.screen().contains("/models connects one"));
}

#[test]
fn models_is_a_command_like_the_others() {
    let mut h = knows(120, 40, roster());
    h.keys("/");
    let s = h.screen();
    assert!(row_of(&s, "/models") < row_of(&s, "Talk to Theseus"), "{s}");
    h.press(KeyCode::Esc);
    h.keys("/mo");
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Which one gets a model?"));
    h.press(KeyCode::Esc);
    h.keys("/help");
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("/models     Connect a model"));
    assert!(h.sent().is_empty(), "the bridge never sees it");
}

#[test]
fn a_message_no_model_can_answer_waits_in_the_box_while_one_is_connected() {
    let mut h = knows(80, 24, roster());
    *h.sent.refuses.borrow_mut() = Some(NO_MODEL.into());
    h.keys("Sort the notes");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("/models connects one"), "{s}");
    assert!(s.contains("┃ › Sort the notes"), "{s}");
    // the way out is typed right behind it, as the refusal says
    h.keys("/models");
    assert!(h.screen().contains("Connect a model, or choose another"));
    h.press(KeyCode::Tab);
    assert!(h.screen().contains("› Sort the notes/models"));
    h.press(KeyCode::Enter);
    h.sent();
    let s = h.screen();
    assert!(s.contains("Which one gets a model?"), "{s}");
    assert!(!s.contains("┃ › Sort the notes"), "{s}");
    // stepping out brings it back, and so does an F-key
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("┃ › Sort the notes"));
    h.keys(" /models");
    h.press(KeyCode::Enter);
    h.press(KeyCode::F(5));
    assert_eq!(h.tui.view(), View::Log);
    assert!(h.screen().contains("┃ › Sort the notes"));
    // half typed, on any view
    h.keys(" by si /models");
    h.press(KeyCode::Enter);
    h.press(KeyCode::Enter);
    h.keys("hangul");
    h.press(KeyCode::Enter);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("┃ › Sort the notes by si"), "{s}");
    assert!(matches!(h.sent().as_slice(), [Sent::Alias(..)]));
}

#[test]
fn a_path_that_ends_like_the_command_is_a_message_once_theseus_can_answer() {
    let mut ready = roster();
    ready.blocked = None;
    let mut h = knows(80, 24, ready);
    h.keys("What is in src/models");
    h.press(KeyCode::Enter);
    assert_eq!(h.sent(), [Sent::Submit("What is in src/models".into())]);
}

#[test]
fn a_pasted_key_goes_into_its_own_line_or_nowhere() {
    let mut h = models(80, 24, roster());
    // no step but one that asks takes it
    h.tui.paste("sk-9\n");
    h.press(KeyCode::Enter);
    h.keys("gone");
    h.press(KeyCode::Tab);
    assert!(h.screen().contains("┏━ API key ━"));
    h.tui.paste("sk-1\n");
    let s = h.screen();
    assert!(s.contains("┃ › ••••  "), "a line break is no Enter:\n{s}");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent(),
        [Sent::Key(1, "gone".into(), "sk-1".into(), Vec::new())]
    );
    h.tui.paste("sk-1");
    h.press(KeyCode::Esc);
    h.press(KeyCode::F(1));
    let s = h.screen();
    assert!(s.contains("Type here"), "the box is empty:\n{s}");
    assert!(!s.contains("sk-"), "{s}");
    assert_eq!(h.sent(), [Sent::Cancel(1)]);
}

#[test]
fn control_keys_work_as_ever_while_models_is_open() {
    let mut h = models(120, 40, roster());
    h.ctrl('t');
    assert!(h.screen().contains("theme "));
    h.sent.at_sea.set(1);
    assert!(h.ctrl('c'));
    let s = h.screen();
    assert!(s.contains("Ctrl+C again to quit"), "{s}");
    assert!(s.contains("Which one gets a model?"), "{s}");
    assert!(!h.ctrl('c'));
}

#[test]
fn models_opens_over_a_first_goal_and_gives_it_back() {
    let mut h = Harness::at_card(110, 40);
    *h.sent.roster.borrow_mut() = Some(roster());
    h.tui.refresh();
    h.sent();
    let before = h.screen();
    assert!(before.contains("This is what I understood"), "{before}");
    h.keys("/models");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("Which one gets a model?"), "{s}");
    assert!(!s.contains("This is what I understood"), "{s}");
    // its keys are its own: nothing is picked on the card behind it
    h.press(KeyCode::Down);
    h.press(KeyCode::Esc);
    assert_eq!(h.screen(), before);
    assert!(h.sent().is_empty());
    assert_eq!(h.first().stage, Stage::Card);
}

/// The buffer as text, without the addresses its cells lead to.
fn text_without_links(buf: &Buffer) -> String {
    let mut bare = buf.clone();
    for c in &mut bare.content {
        if let Some((_, rest)) = c.symbol().split_once("\x1b\\") {
            let symbol = rest.split('\x1b').next().unwrap_or_default().to_owned();
            c.set_symbol(&symbol);
        }
    }
    text(&bare)
}

#[test]
fn an_answer_is_drawn_as_markdown_in_the_three_colours() {
    let mut h = opened(100, 50);
    let talk = Talk::new(&h);
    let text = "## Models\n\n`deep` is **an alias**, see [here](https://a.b).\n\n\
                | a | b |\n|---|---|\n| 1 | 2 |\n\n```rust\nlet x = 1; // y\n```";
    let run = talk.answer(talk.say("what is `deep`"), text);
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let buf = h.draw();
    let s = text_without_links(&buf);
    // what was typed stays as it was typed
    assert!(s.contains("●  what is `deep`"), "{s}");
    assert!(
        s.contains("│  deep is an alias, see here (https://a.b)."),
        "{s}"
    );
    assert!(s.contains("a │ b") && s.contains("──┼──"), "{s}");
    for mark in ["**", "##", "```", "|--"] {
        assert!(!s.contains(mark), "{mark} is left:\n{s}");
    }
    // red stays with what asks for an act
    let red = Color::Rgb(0xe8, 0x35, 0x2f);
    for y in cell_of(&buf, "Models").1..=cell_of(&buf, "let x").1 {
        assert!((0..100).all(|x| buf[(x, y)].fg != red), "red on row {y}");
    }
    let linked = |t: &str| buf.content.iter().any(|c| c.symbol().contains(t));
    assert!(linked("\x1b]8;;https://a.b\x1b\\h\x1b]8;;"));
}

#[test]
fn a_picture_is_drawn_in_ink_and_keeps_its_place_while_it_is_read() {
    let mut h = opened(100, 50);
    let talk = Talk::new(&h);
    // a white square: a bitmap of 40×40 pixels, 24 bits, not compressed
    let mut bmp = b"BM".to_vec();
    for n in [
        54 + 4800u32,
        0,
        54,
        40,
        40,
        40,
        1 | 24 << 16,
        0,
        4800,
        0,
        0,
        0,
        0,
    ] {
        bmp.extend(n.to_le_bytes());
    }
    bmp.extend([255; 4800]);
    let path = h.fx.world.join("white moon.bmp");
    std::fs::write(&path, bmp).unwrap();
    let text = format!(
        "Look:\n\n- ![A moon]({})\n\n![Gone](gone.png)\n\n![Far](https://a.b/c.png)\n\nEnd",
        path.display().to_string().replace(' ', "%20")
    );
    let run = talk.answer(talk.say("show me"), &text);
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let before = text_without_links(&h.draw());
    assert!(before.contains("– drawing…"), "{before}");
    let since = Instant::now();
    let after = loop {
        h.tui.refresh_if_due();
        let s = text_without_links(&h.draw());
        if s.contains('⣿') {
            break s;
        }
        assert!(since.elapsed() < Duration::from_secs(20), "{s}");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(after.contains("│  – ⣿⣿⣿⣿ "), "{after}");
    assert_eq!(after.matches("⣿⣿⣿⣿").count(), 2, "{after}");
    for s in [&before, &after] {
        assert_eq!(row_of(s, "A moon"), row_of(s, "Look:") + 4, "{s}");
        assert!(s.contains("Gone · gone.png · no such file"), "{s}");
        assert!(s.contains("Far · https://a.b/c.png · on the web"), "{s}");
    }
    assert_eq!(row_of(&before, "End"), row_of(&after, "End"));
}
