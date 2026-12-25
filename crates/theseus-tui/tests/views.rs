//! Each view rendered with `TestBackend` against the fixture ledger and a copy of the real World.

mod common;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Color, Modifier};
use theseus_canon::Bundle;
use theseus_genesis::{Event, Genesis, Line, STARTER, Stage, Store};
use theseus_ledger::{
    ActOption, Attempt, Budgets, Cap, EntryId, EntryKind, Ledger, MessageId, NewExecution,
    NewLogEntry, NewRun, NewTask, OfferId, Orders, Origin, PetitionId, PlankSet, Ref, RunId,
    TaskId, TaskStatus,
};
use theseus_tui::{Bridge, ColorMode, Reply, Speaking, Tui, TuiOptions, View};
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, PartialEq)]
enum Sent {
    Submit(String),
    Answer(PetitionId, String),
    Correct(EntryId, String),
    Discuss(PetitionId, String),
    Decide(TaskId, bool),
    Choose(OfferId, Option<usize>),
    Hush,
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
    /// A command that makes no sense now, and why.
    moot: Rc<RefCell<Option<(String, String)>>>,
}

impl Bridge for Recorder {
    fn submit(&mut self, line: &str) -> Reply {
        self.sent.borrow_mut().push(Sent::Submit(line.to_owned()));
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
    fn choose(&mut self, offer: OfferId, option: Option<usize>) -> Reply {
        self.sent.borrow_mut().push(Sent::Choose(offer, option));
        if let Some(path) = self.ledger.borrow().as_ref() {
            let l = Ledger::open(path).map_err(|e| e.to_string())?;
            l.choose_act(offer, option).map_err(|e| e.to_string())?;
            if option.is_some() {
                l.act_came(offer, &Ok("it is done".into()))
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(String::new())
    }
    fn moot(&self, line: &str) -> Option<String> {
        let moot = self.moot.borrow();
        let (of, why) = moot.as_ref()?;
        (of == line).then(|| why.clone())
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
    fn trace(&mut self, target: &str) -> Option<Reply> {
        Some(match target.strip_prefix("procedure/")? {
            "guard@v1" => Ok("procedure/guard@v1 · rigging\n  ◀ imp/1 \"Guard\"\n".into()),
            _ => Err(format!("no plank {target}")),
        })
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
    assert!(right.contains("why · how it came to this"), "{s}");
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
    let s = h.screen();
    assert!(
        told(&s).contains("You were asked: “Retry?”") && s.contains("Why · petition/2"),
        "{s}"
    );
    // and Esc comes back to the question
    h.press(KeyCode::Esc);
    assert!(h.screen().contains(" why  approve  reject "));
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
    assert!(h.screen().contains("Ctrl+C again to quit"));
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
    // however slow the machine is, it is still running when the key comes
    opts.opening = Duration::from_secs(24 * 60 * 60);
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
    assert!(h.screen().contains("› What can you do?"));
    h.press(KeyCode::Enter);
    let example = "What can you do?";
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
    // the start of one is filled in too: a slip of a letter must not send crews out
    h.keys("/di");
    assert!(!h.screen().contains("/why"));
    h.press(KeyCode::Enter);
    assert!(h.sent.sent.borrow().is_empty());
    let s = h.screen();
    assert!(
        s.contains("› /dispatch") && s.contains("Enter again runs /dispatch"),
        "{s}"
    );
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
    // one that the arrows chose runs at once
    h.keys("/di");
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    let line = Sent::Submit("/dispatch".into());
    assert_eq!(h.sent.sent.borrow().as_slice(), [line.clone(), line]);
}

#[test]
fn a_long_reply_opens_at_its_beginning() {
    let mut h = opened(80, 20);
    h.say("hello");
    h.say("/help");
    let s = h.screen();
    assert!(
        s.contains("●  /help") && s.contains("Say it in your own words"),
        "{s}"
    );
    assert!(s.contains("more · End latest"), "{s}");
    h.press(KeyCode::End);
    assert!(h.screen().contains("Ctrl+C quits"));
    // a short one stays at the end
    h.say("/dispatch");
    let s = h.screen();
    assert!(
        s.contains("received: /dispatch") && !s.contains("End latest"),
        "{s}"
    );
}

#[test]
fn quitting_with_a_message_half_written_asks_once_more() {
    let mut h = opened(80, 24);
    h.keys("half a mess");
    assert!(h.ctrl('c'), "the first press must not lose it");
    let s = h.screen();
    assert!(
        s.contains("What you typed is not sent yet · Ctrl+C again to quit"),
        "{s}"
    );
    assert!(s.contains("› half a mess"), "{s}");
    // any other key goes on writing
    h.keys("age");
    assert!(h.ctrl('c'));
    assert!(!h.ctrl('c'));
    // both reasons fit on one line
    h.keys("x");
    h.sent.at_sea.set(2);
    assert!(h.ctrl('c'));
    assert!(
        h.screen()
            .contains("2 voyages at sea stop · Ctrl+C again to quit")
    );
    // with nothing to lose it quits at once
    h.sent.at_sea.set(0);
    h.press(KeyCode::Esc);
    assert!(!h.ctrl('c'));
}

#[test]
fn a_message_can_have_several_lines() {
    let mut h = opened(100, 30);
    h.keys("Fix this:");
    let alt = KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT);
    assert!(h.tui.key(alt));
    // terminals paste a line break as a carriage return
    h.tui.paste("if done:\r\treturn\r");
    assert!(h.sent.sent.borrow().is_empty(), "neither sends");
    let s = h.screen();
    let first = row_of(&s, "› Fix this:");
    assert_eq!(row_of(&s, "  if done:"), first + 1, "{s}");
    assert_eq!(row_of(&s, "      return"), first + 2, "{s}");
    assert!(s.contains("Alt+Enter new line"), "{s}");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Submit("Fix this:\nif done:\n\treturn".into())]
    );
    // a command is one line
    h.tui.paste("/dispatch\n  now");
    h.press(KeyCode::Enter);
    let last = h.sent.sent.borrow().last().cloned();
    assert_eq!(last, Some(Sent::Submit("/dispatch now".into())));
}

#[test]
fn pasted_lines_are_typed_not_sent() {
    let mut h = opened(120, 40);
    h.tui.paste("first line\nsecond line\n");
    let s = h.screen();
    assert_eq!(
        row_of(&s, "second line"),
        row_of(&s, "› first line") + 1,
        "{s}"
    );
    assert!(h.sent.sent.borrow().is_empty());
}

#[test]
fn a_stray_enter_on_a_petition_answers_nothing() {
    let mut h = opened(120, 40);
    h.go(View::Deck);
    h.press(KeyCode::Enter);
    h.press(KeyCode::Enter);
    assert!(h.sent.sent.borrow().is_empty());
    h.press(KeyCode::Esc);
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

    // An execution: the whole reason, over the Deck, where it is selected.
    let s = why(&mut h, &ids.failed.to_string());
    assert_eq!(h.tui.view(), View::Deck);
    assert!(s.contains("✗ This step failed: empty response"), "{s}");
    h.press(KeyCode::Esc);
    let s = h.screen();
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
    h.press(KeyCode::Enter);
    let buf = h.draw();
    let s = text(&buf);
    let right = s.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        told(&s).contains("The work is not finished: "),
        "the story says why it stopped:\n{s}"
    );
    assert!(right.contains(&format!("{e} · done")), "{right}");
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
    assert_eq!(
        buf[cell_of(&buf, "the run token budget ran out: 51.2k")].fg,
        RED
    );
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

fn script() -> NewExecution {
    NewExecution {
        run_id: None,
        code: "1".into(),
        origin: Origin::Waking,
        plank_set: PlankSet::default(),
        role: "theseus".into(),
        model: None,
    }
}

fn option(line: &str, button: &str, says: &str) -> ActOption {
    ActOption {
        name: line.into(),
        line: line.into(),
        button: button.into(),
        says: says.into(),
        note: "What was learned stays.".into(),
        look: line.starts_with("/open"),
    }
}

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

    fn card(&self, run: RunId, options: &[ActOption]) -> OfferId {
        let e = self
            .l
            .create_call_execution(run, "card", &script())
            .unwrap();
        self.l.offer_acts(e, 1, options).unwrap()
    }

    fn offer(&self, run: RunId, call: &str, title: &str) -> TaskId {
        let e = self.l.create_call_execution(run, call, &script()).unwrap();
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
    // the arrows begin at the card nearest the box, here a question; the offer is before it
    // not yet: written down, and it can still be started
    h.press(KeyCode::Right);
    h.press(KeyCode::Left);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("you said not yet"), "{s}");
    assert!(!s.contains("Not yet"), "said once is enough:\n{s}");
    h.press(KeyCode::Right);
    h.press(KeyCode::Left);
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
        s.contains("● You said: “What needs work?”"),
        "the story begins with the message:\n{s}"
    );
    h.go(View::Chat);
    let s = h.screen();
    assert!(s.contains("░  Every open issue has a label · done"), "{s}");
    assert!(s.contains("│  12 labelled"), "{s}");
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
    talk.end(
        run,
        serde_json::json!({ "reason": "aborted", "said": "Hello th" }),
    );
    *h.sent.speaking.borrow_mut() = None;
    h.tui.refresh_if_due();
    let buf = h.draw();
    let s = text(&buf);
    assert!(
        s.contains("│  Hello th") && s.contains("│  You stopped it here."),
        "{s}"
    );
    assert!(!s.contains("answering") && !s.contains("✗"), "{s}");
}

#[test]
fn a_message_whose_answer_never_finished_can_be_sent_again() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let first = talk.begin(talk.say("one"));
    talk.end(first, serde_json::json!({ "reason": "aborted" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("You stopped it before it answered."), "{s}");
    assert!(
        s.contains(" Send it again ") && s.contains(" Change it "),
        "{s}"
    );
    assert!(!s.contains("nothing to say"), "{s}");
    let text = "two\n\twith a tab";
    let run = talk.begin(talk.say(text));
    let error = serde_json::json!({ "kind": "network", "message": "connection reset" });
    talk.end(
        run,
        serde_json::json!({ "reason": "error", "error": error, "said": "Two is" }),
    );
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("│  Two is") && s.contains("✗  The answer broke off here: "),
        "{s}"
    );
    assert_eq!(
        s.matches(" Send it again ").count(),
        1,
        "only the newest:\n{s}"
    );
    // back in the box as it was; the question that waits is nearer the box
    h.press(KeyCode::Right);
    h.press(KeyCode::Left);
    h.press(KeyCode::Enter);
    assert!(h.sent.sent.borrow().is_empty());
    let s = h.screen();
    assert!(s.contains("› two") && s.contains("      with a tab"), "{s}");
    h.press(KeyCode::Esc);
    // or sent as it was
    h.press(KeyCode::Right);
    h.press(KeyCode::Left);
    h.press(KeyCode::Left);
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.sent.borrow().as_slice(), [Sent::Submit(text.into())]);
    // an answer in full leaves nothing to send again
    let run = talk.answer(talk.say("three"), "Three.");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    assert!(!h.screen().contains("Send it again"));
}

#[test]
fn an_answer_given_in_another_window_says_so_and_offers_no_stop() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let first = talk.say("hello");
    talk.say("and another thing");
    h.tui.refresh();
    let elsewhere = "another Theseus window is answering this";
    assert!(!h.screen().contains(elsewhere));
    let mut lock = h.fx.ledger.clone().into_os_string();
    lock.push(".talk");
    let lock = std::fs::File::create(lock).unwrap();
    lock.lock().unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert_eq!(s.matches(elsewhere).count(), 1, "{s}");
    assert!(s.contains("waits its turn"), "{s}");
    talk.turn(talk.begin(first), "Let me look.");
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains(elsewhere) && !s.contains("not finished"), "{s}");
    assert!(!s.contains("Esc stop"), "{s}");
    // that window died
    drop(lock);
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("not finished") && !s.contains(elsewhere), "{s}");
}

#[test]
fn work_ordered_outright_stays_in_the_conversation() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let task = talk
        .l
        .order_task(talk.id, "Sort the notes", "goals/voyage-hygiene.md", "crew")
        .unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("●  Sort the notes") && s.contains("at work"),
        "{s}"
    );
    assert!(!s.contains("Start it"), "{s}");
    // it hangs under its goal, not under the conversation
    h.go(View::Thread);
    let s = h.screen();
    let tree: String = s.lines().skip(4).map(|l| format!("{l}\n")).collect();
    let (goal, work) = (
        row_of(&tree, "Repo hygiene"),
        row_of(&tree, "Sort the notes"),
    );
    assert!(goal < work, "{tree}");
    let talks = tree.lines().position(|l| l.contains(" Talk "));
    assert!(talks.is_none_or(|at| at < goal || at > work), "{tree}");
    let crew = talk.l.create_run(&talk.run(task)).unwrap();
    talk.end(
        crew,
        serde_json::json!({ "reason": "concluded", "call": "c", "value": { "report": { "status": "done", "summary": "4 sorted" } } }),
    );
    talk.l.set_task_status(task, TaskStatus::Done).unwrap();
    // and whoever opens Theseus later finds it there
    h.tui = again(&h);
    let s = h.screen();
    assert!(s.contains("●  Sort the notes"), "{s}");
    assert!(
        s.contains("░  Sort the notes · done") && s.contains("│  4 sorted"),
        "{s}"
    );
}

#[test]
fn work_whose_crew_only_planned_is_not_shown_at_work() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let serves = "goals/voyage-hygiene.md";
    let task = talk
        .l
        .order_task(talk.id, "Plan the count", serves, "crew")
        .unwrap();
    let crew = talk.l.create_run(&talk.run(task)).unwrap();
    for title in ["Count the pears", "Weigh the pears"] {
        let new = NewTask {
            title: title.into(),
            serves: serves.into(),
            status: TaskStatus::Proposed,
            parent: Some(task),
            created_by: None,
        };
        talk.l.create_task(&new).unwrap();
    }
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("at work") && !s.contains("it planned"), "{s}");
    talk.end(
        crew,
        serde_json::json!({ "reason": "concluded", "call": "c", "value": { "report": { "status": "done", "summary": "two steps" } } }),
    );
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("│  two steps")
            && s.contains("it planned 2 more tasks; /dispatch sends crews there"),
        "{s}"
    );
    assert!(!s.contains("at work"), "{s}");
}

#[test]
fn the_first_goal_and_its_work_are_there_when_theseus_is_opened_again() {
    let mut h = Harness::at_card(110, 60);
    h.screen(); // only the card on screen can be agreed to
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    assert_eq!(h.first().stage, Stage::Agreed);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    let id = l.open_conversation("Talk", "world.md").unwrap();
    let task = l
        .order_task(id, "Build a booking app", "goals/first-goal.md", "crew")
        .unwrap();
    let store = Store::open(&h.fx.ledger).unwrap();
    store.append(&Event::Launched { task: task.0 }).unwrap();
    h.tui.refresh();
    let live = h.screen();
    h.tui = again(&h);
    let later = h.screen();
    for s in [live, later] {
        let agreed = row_of(&s, "What we agreed on");
        assert!(row_of(&s, "small salons") < agreed, "{s}");
        assert!(agreed < row_of(&s, "◆  Build a booking app"), "{s}");
        assert!(s.contains("at work"), "{s}");
    }
    // a new conversation does not open on the last one's goal
    l.open_conversation("Talk", "world.md").unwrap();
    h.tui.refresh();
    assert!(!h.screen().contains("What we agreed on"));
}

#[test]
fn a_world_file_that_cannot_be_read_is_named_and_nothing_else_changes() {
    let mut h = opened(120, 40);
    let title = world_title(&Bundle::load(&h.fx.world).unwrap(), "world.md");
    h.go(View::Log);
    assert!(h.screen().contains(&title));
    std::fs::write(h.fx.world.join("world.md"), b"---\ntype: World\n\xff\xfe").unwrap();
    std::fs::write(h.fx.world.join("extra.md"), "---\ntype: [\n---\n").unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains(&title), "the same World as before:\n{s}");
    let wrong = "world.md is left out: it is not UTF-8 text (and 1 more)";
    assert!(s.contains(wrong), "{s}");
    // and it opens so, without taking the World for a blank one
    h.tui = again(&h);
    let s = h.screen();
    assert!(
        s.contains(wrong) && !s.contains("Tell me your first goal"),
        "{s}"
    );
    std::fs::remove_file(h.fx.world.join("extra.md")).unwrap();
    std::fs::write(
        h.fx.world.join("world.md"),
        "---\ntype: World\ntitle: Mended\n---\n",
    )
    .unwrap();
    h.tui.refresh();
    assert!(!h.screen().contains("left out"));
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
fn a_command_typed_while_a_question_is_talked_over_is_a_command() {
    let mut h = opened(120, 50);
    let open = h.fx.ids.open;
    let over = format!(" Talk {open} over ");
    h.go(View::Deck);
    h.answer(4);
    h.keys("/dis");
    assert!(h.screen().contains("/dispatch"), "the commands are listed");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("Enter again runs /dispatch"), "{s}");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Submit("/dispatch".into())],
        "not sent as talk"
    );
    // the question is still the one talked over
    let s = h.screen();
    assert!(s.contains(&over) && !s.contains("› /dispatch"), "{s}");
    h.keys("/help");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("●  /help") && s.contains(&over), "{s}");
    // a path is talk about it
    h.keys("/etc/hosts is why");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().last(),
        Some(&Sent::Discuss(open, "/etc/hosts is why".into()))
    );
    // a command that leaves the talk leaves the question too
    h.go(View::Deck);
    h.answer(4);
    assert!(h.screen().contains(&over));
    h.keys("/open work");
    h.press(KeyCode::Enter);
    assert_eq!(h.tui.view(), View::Deck);
    assert!(!h.screen().contains(&over));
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

// ── reading the World and its history ───────────────────────────────────────────

/// Puts the harness's World in a git repository, with `changes` committed after the seed: each a
/// date, a subject, a file and its new text.
fn keep_in_git(h: &Harness, changes: &[(&str, &str, &str, &str)]) {
    let git = |date: &str, args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=Ariadne", "-c", "user.email=a@localhost"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date)
            .current_dir(&h.fx.world)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
    };
    git("", &["init", "--quiet"]);
    let seed = "2026-01-02T10:00:00Z";
    git(seed, &["add", "."]);
    git(seed, &["commit", "--quiet", "-m", "Lay down the World"]);
    for (date, subject, file, text) in changes {
        std::fs::write(h.fx.world.join(file), text).unwrap();
        git(date, &["add", "."]);
        git(date, &["commit", "--quiet", "-m", subject]);
    }
}

const GOAL: &str = "goals/epoch-maintenance.md";

/// The epoch of the fixture with measures, one of them no measure at all, and a long text.
fn measured(done: u32) -> String {
    let steps: String = (1..=60).map(|n| format!("- step {n}\n")).collect();
    format!(
        "---\ntype: Goal\ntitle: Halve the maintenance burden\nstatus: stable\ntheseus:\n  horizon: epoch\n  due: 2027-03-31\n  measures:\n    - {{name: hours_saved, current: {done}, target: 10, unit: h/week}}\n    - {{name: calm, current: some}}\n  relations:\n    - {{rel: serves, to: ../world.md}}\n---\n\n# Halve the maintenance burden\n\nThe **plan** in `{done}` steps:\n\n{steps}"
    )
}

impl Harness {
    /// Polls until the threads that read git have been heard, and gives the screen.
    fn settled(&mut self, until: &str) -> String {
        for _ in 0..500 {
            self.tui.refresh();
            let s = self.screen();
            if s.contains(until) {
                return s;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{until:?} never came:\n{}", self.screen());
    }

    fn submit(&mut self, line: &str) {
        self.keys(line);
        self.press(KeyCode::Enter);
    }
}

#[test]
fn a_concept_is_read_whole_and_its_relations_stay_a_key_away() {
    let mut h = harness(100, 30);
    h.submit("/read tui");
    assert_eq!(h.tui.view(), View::World);
    let s = h.screen();
    assert!(s.contains("architecture/tui.md"), "{s}");
    assert!(s.contains("Status (build) ───"), "{s}");
    assert!(s.contains("↓ ") && s.contains("PgUp PgDn scroll"), "{s}");
    let head = s.lines().nth(4).unwrap().to_owned();
    h.press(KeyCode::PageDown);
    let next = h.screen();
    assert_ne!(next, s);
    assert_eq!(next.lines().nth(4).unwrap(), head, "the head stays");
    h.press(KeyCode::End);
    let end = h.screen();
    assert!(
        end.contains("greeting and the box stay down to 40×12."),
        "{end}"
    );
    assert!(!end.replace("↑↓", "").contains("↓ "), "{end}");
    h.press(KeyCode::Home);
    assert_eq!(h.screen(), s);
    // letters still go to the box, and Enter leads to the relations
    h.keys("x");
    assert!(h.screen().contains("› x"));
    h.press(KeyCode::Backspace);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("Relations "), "{s}");
    assert!(s.contains("Enter go there"), "{s}");
    // and PgDn reads again from there; Esc goes back
    h.press(KeyCode::PageDown);
    assert!(h.screen().contains("PgUp PgDn scroll"));
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("Enter go there"));
}

#[test]
fn a_concept_is_named_by_path_file_or_title() {
    let mut h = harness(100, 30);
    for name in [
        "philosophy/charter.md",
        "philosophy/charter",
        "world/philosophy/charter",
        "Charter",
    ] {
        h.submit(&format!("/read {name}"));
        assert!(h.screen().contains("philosophy/charter.md"), "{name}");
        h.press(KeyCode::F(5));
    }
    h.submit("/read zebra");
    assert!(h.screen().contains("nothing called zebra is in this World"));
    h.press(KeyCode::Esc);
    h.submit("/read e");
    assert!(
        h.screen().contains("could be several things"),
        "{}",
        h.screen()
    );
}

#[test]
fn a_goal_shows_how_far_it_is_and_a_malformed_measure_is_text() {
    let mut h = harness(120, 40);
    std::fs::write(h.fx.world.join(GOAL), measured(3)).unwrap();
    h.tui.refresh();
    h.go(View::Thread);
    h.press(KeyCode::Down);
    let s = h.screen();
    assert!(s.contains("due       2027-03-31"), "{s}");
    assert!(
        s.contains("measures  hours_saved  3 / 10 h/week  ▓▓▓░░░░░░░"),
        "{s}"
    );
    assert!(s.contains("name: calm, current: some"), "{s}");
    assert!(s.contains("PgDn read"), "{s}");
    h.press(KeyCode::PageDown);
    let s = h.screen();
    assert!(s.contains("· step 1") && s.contains("▓▓▓░░░░░░░"), "{s}");
    h.press(KeyCode::Esc);
    h.submit(&format!("/why {GOAL}"));
    let s = h.screen();
    assert!(s.contains("▓▓▓░░░░░░░") && s.contains("Relations "), "{s}");
}

#[test]
fn history_lists_the_commits_of_a_concept_and_enter_shows_the_change() {
    let mut h = harness(110, 34);
    // no repository: said at once, and nothing opens
    h.submit("/history charter");
    let s = h.screen();
    assert!(s.contains("this World is not in a git repository"), "{s}");
    h.press(KeyCode::Esc);
    keep_in_git(
        &h,
        &[
            (
                "2026-01-03T10:00:00Z",
                "canon: measure it",
                GOAL,
                &measured(3),
            ),
            (
                "2026-01-04T11:30:00+09:00",
                "canon: one more hour",
                GOAL,
                &measured(4),
            ),
            (
                "2026-01-05T10:00:00Z",
                "elsewhere",
                "goals/note.md",
                "---\ntype: Note\n---\n",
            ),
        ],
    );
    // with no name, the concept chosen in the World
    h.submit(&format!("/why {GOAL}"));
    h.submit("/history");
    let s = h.settled("Lay down the World");
    assert!(s.contains("History of Halve the maintenance burden"), "{s}");
    assert!(
        s.contains("2026-01-04 02:30  Ariadne  canon: one more hour"),
        "{s}"
    );
    assert!(!s.contains("elsewhere"), "{s}");
    assert!(
        row_of(&s, "one more hour") < row_of(&s, "measure it"),
        "newest first"
    );
    h.press(KeyCode::Enter);
    let s = h.settled("what it changed in goals/epoch-maintenance.md");
    let s = if s.contains("+ ") { s } else { h.settled("+ ") };
    assert!(s.contains("- The **plan** in `3` steps:"), "{s}");
    assert!(s.contains("+ The **plan** in `4` steps:"), "{s}");
    let buf = h.draw();
    let gone = cell_of(&buf, "The **plan** in `3`");
    assert!(buf[gone].modifier.contains(Modifier::CROSSED_OUT));
    let added = cell_of(&buf, "The **plan** in `4`");
    assert!(!buf[added].modifier.contains(Modifier::CROSSED_OUT));
    // back the way one came
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("Lay down the World"));
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("Relations "));

    // a concept git does not have, and one that never was
    std::fs::write(h.fx.world.join("goals/new.md"), "---\ntype: Goal\n---\n").unwrap();
    h.submit("/history goals/new");
    h.settled("No commit has changed goals/new.md yet");
    h.submit("/history goals/never");
    h.settled("goals/never.md is not in this World, and no commit ever changed it.");
}

#[test]
fn the_log_shows_the_worlds_changes_in_their_watch() {
    let mut h = harness(120, 40);
    // Theseus sleeps through one of them
    let l = rusqlite::Connection::open(&h.fx.ledger).unwrap();
    l.execute_batch(
        "CREATE TABLE dream_state (current TEXT); CREATE TABLE dream_records (woke_at TEXT, record TEXT);
         INSERT INTO dream_records VALUES ('2026-01-04T04:00:00.000Z', '{\"fell_asleep_at\": \"2026-01-04T01:00:00.000Z\"}');",
    )
    .unwrap();
    drop(l);
    keep_in_git(
        &h,
        &[
            (
                "2026-01-04T02:30:00Z",
                "canon: measure it",
                GOAL,
                &measured(3),
            ),
            ("2026-01-04T12:00:00Z", "one more hour", GOAL, &measured(4)),
        ],
    );
    let s = h.settled("☾ Jan 4");
    for watch in ["☀ Jan 2 day", "☾ Jan 4 night", "☀ Jan 4 day"] {
        assert!(s.contains(watch), "{watch}: {s}");
    }
    // the logbook's own newest night is still what it opens on
    assert!(s.contains("Rehearsed triageIssues"), "{s}");
    while !h.screen().contains("one more hour") {
        h.press(KeyCode::PageUp);
    }
    let s = h.screen();
    assert!(s.contains("☀ day watch · Jan 4"), "{s}");
    assert!(s.contains("±12:00  World one more hour"), "{s}");
    assert!(s.contains("] goals/epoch-maintenance.md  — Ariadne"), "{s}");
    assert!(s.contains("Enter what changed"), "{s}");
    assert!(!s.contains("measure it"), "that one was at night: {s}");
    h.ctrl('e');
    assert!(h.screen().contains("not an entry of the logbook"));
    h.press(KeyCode::Enter);
    let s = h.settled("+ The **plan** in `4` steps:");
    assert!(s.contains("what it changed in the World"), "{s}");
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("±12:00"));
}

#[test]
fn a_planks_lineage_opens_from_why() {
    let mut h = opened(100, 30);
    h.submit("/why procedure/guard@v1");
    let s = h.screen();
    assert_eq!(h.tui.view(), View::Log);
    assert!(s.contains("Why procedure/guard@v1"), "{s}");
    assert!(s.contains("◀ imp/1 \"Guard\""), "{s}");
    h.submit("/why procedure/guard@v2");
    let s = h.screen();
    assert!(s.contains("no plank procedure/guard@v2"), "{s}");
    assert_eq!(h.tui.view(), View::Chat);
}

/// The rows of a page that tell the story, up to the records, spaces collapsed.
fn told(screen: &str) -> String {
    let words = |l: &str| l.split_whitespace().collect::<Vec<_>>().join(" ");
    let rows = screen.lines().skip(4).map(words);
    rows.take_while(|l| !l.contains("The records behind it"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn why_tells_the_work_from_your_words_to_the_vision() {
    let mut h = opened(120, 60);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("What needs work?"), "The issues pile up.");
    let task = talk.offer(run, "c1", "Every open issue has a label");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.submit(&format!("/why {task}"));
    assert_eq!(h.tui.view(), View::Thread);
    assert!(told(&h.screen()).contains("◇ It waits for you to start it"));

    // on the Thread it hangs under the goal it serves, not under the talk
    let hangs = |s: &str| {
        let goal = row_of(s, "○ Voyage Repo hygiene");
        s.lines().nth(goal + 1).unwrap().to_owned() + s.lines().nth(goal + 2).unwrap()
    };
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(hangs(&s).contains("Every open issue"), "{s}");
    h.press(KeyCode::PageDown);

    talk.l.decide_offer(task, false).unwrap();
    talk.l.decide_offer(task, true).unwrap();
    let crew = talk.l.create_run(&talk.run(task)).unwrap();
    let code = NewExecution {
        run_id: None,
        code: "2".into(),
        origin: Origin::Waking,
        plank_set: PlankSet::default(),
        role: "navigator".into(),
        model: None,
    };
    let step = talk.l.create_call_execution(crew, "c1", &code).unwrap();
    let asked = talk
        .l
        .park(step, 1, "May I relabel old ones?", None)
        .unwrap();
    h.tui.refresh();
    assert!(told(&h.screen()).contains("█ It waits for your answer ◀ It serves"));
    talk.l
        .answer(
            asked,
            "only this year",
            &serde_json::json!("only this year"),
        )
        .unwrap();
    let report = serde_json::json!({ "status": "done", "summary": "12 labelled" });
    talk.l
        .finish(
            step,
            theseus_ledger::Status::Done,
            &serde_json::json!({ "completion": { "report": report } }),
        )
        .unwrap();
    talk.end(
        crew,
        serde_json::json!({ "reason": "concluded", "call": "c", "value": { "report": report } }),
    );
    talk.l.set_task_status(task, TaskStatus::Done).unwrap();
    h.tui.refresh();
    let s = h.screen();
    let story = told(&s);
    let parts = [
        "● You said: “What needs work?”",
        "◇ Theseus offered: “Every open issue has a label”",
        "● You said not yet · ",
        "● You started it · ",
        "│ You were asked: “May I relabel old ones?”",
        "● You answered: “only this year”",
        "░ The work is done: 12 labelled",
        "◀ It serves “Repo hygiene”, for “Halve the maintenance burden”, for “Theseus”, the Vision",
    ];
    let at: Vec<usize> = parts
        .iter()
        .map(|p| story.find(p).unwrap_or_else(|| panic!("{p}:\n{s}")))
        .collect();
    assert!(at.is_sorted(), "in the order it happened:\n{s}");
    // ids are for the records, after the story: who asked, offered and started
    assert!(!story.contains("exec/") && !story.contains("talk/"), "{s}");
    assert!(s.contains("asked    talk/1 “What needs work?”"), "{s}");
    assert!(s.contains("started  talk/3 · "), "{s}");
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("PgDn read why"));

    // one step of it tells the same story, and what the step did; planks and calls come last
    h.submit(&format!("/why {step}"));
    let s = h.screen();
    assert!(
        told(&s).contains("░ This step is done ░ The work is done: 12 labelled"),
        "{s}"
    );
    assert!(row_of(&s, "outcome") < row_of(&s, "planks"), "{s}");
    // and the page scrolls to its end on a small screen, where the pane beside the Deck is cut
    h.term = Terminal::new(TestBackend::new(80, 24)).unwrap();
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(s.contains("PgDn reads all"), "{s}");
    h.press(KeyCode::PageDown);
    assert!(!h.screen().contains("Vision Theseus"));
    h.press(KeyCode::End);
    assert!(h.screen().contains("Vision Theseus"), "{}", h.screen());
}

#[test]
fn work_that_no_talk_began_says_so() {
    let mut h = opened(100, 40);
    h.submit(&format!("/why {}", h.fx.ids.triage));
    let s = h.screen();
    let story = told(&s);
    assert!(
        story.contains("“Triage issues” was begun directly, not from the talk"),
        "{s}"
    );
    assert!(!story.contains("You said"), "{s}");

    // work in the talk that no script offered was asked for by name
    let talk = Talk::new(&h);
    let task = talk
        .l
        .create_task(&NewTask {
            title: "Sort the notes".into(),
            serves: "goals/voyage-hygiene.md".into(),
            status: TaskStatus::Proposed,
            parent: Some(talk.id),
            created_by: None,
        })
        .unwrap();
    talk.l.decide_offer(task, true).unwrap();
    h.submit(&format!("/why {task}"));
    let story = told(&h.screen());
    assert!(
        story.contains("● You asked for it yourself: “Sort the notes”"),
        "{story}"
    );
    assert!(!story.contains("Theseus offered"), "{story}");
}

// ── what the bridge can do, offered on a card ───────────────────────────────────

#[test]
fn a_card_waits_for_a_pick_and_shrinks_to_what_came_of_it() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let stop = option("/dream off", "Stop dreaming", "Stop looking back over work");
    let run = talk.answer(talk.say("stop that"), "I can stop it.");
    let card = talk.card(run, std::slice::from_ref(&stop));
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("◇  Stop looking back over work"), "{s}");
    assert!(s.contains("What was learned stays. · /dream off"), "{s}");
    assert!(
        s.contains(" Stop dreaming ") && s.contains(" Not now "),
        "{s}"
    );
    // neither a stray Enter nor words do it
    h.press(KeyCode::Enter);
    h.keys("yes, do it");
    h.press(KeyCode::Enter);
    let typed = Sent::Submit("yes, do it".into());
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        std::slice::from_ref(&typed)
    );
    // not now closes it
    h.press(KeyCode::Right);
    h.press(KeyCode::Left);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("you said not now"), "{s}");
    assert!(!s.contains(" Stop dreaming "), "{s}");

    // several on one card, one of them so already
    *h.sent.moot.borrow_mut() = Some(("/b".into(), "it is so already".into()));
    let run = talk.answer(talk.say("which are there?"), "Three.");
    let three = [
        option("/a", "Ask me", "Ask before each task"),
        option("/b", "Go ahead", "Start tasks by itself"),
        option("/c", "Never ask", "Do everything"),
    ];
    let second = talk.card(run, &three);
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("Go ahead · it is so already"), "{s}");
    // the fixture's question is nearest the box: back over Not now and Never ask
    for _ in 0..3 {
        h.press(KeyCode::Left);
    }
    h.press(KeyCode::Enter);
    let sent = [
        typed,
        Sent::Choose(card, None),
        Sent::Choose(second, Some(2)),
    ];
    assert_eq!(h.sent.sent.borrow().as_slice(), sent);
    let s = h.screen();
    assert!(
        s.contains("◆  Do everything") && s.contains("│  it is done"),
        "{s}"
    );
    assert!(!s.contains(" Ask me "), "{s}");
}

#[test]
fn a_card_makes_way_for_a_later_one() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    for n in ["one", "two"] {
        let run = talk.answer(talk.say(n), "Here.");
        talk.card(run, &[option(&format!("/{n}"), n, &format!("Do {n}"))]);
        talk.end(run, serde_json::json!({ "reason": "stop" }));
    }
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("offered something else since"), "{s}");
    assert!(
        s.contains(" two    Not now ") && s.matches(" Not now ").count() == 1,
        "{s}"
    );
}

#[test]
fn what_was_asked_for_opens_by_itself_unless_the_box_is_in_use() {
    let look = [option("/open log", "Open it", "What happened, and when")];
    for busy in [false, true] {
        let mut h = opened(120, 50);
        let talk = Talk::new(&h);
        let run = talk.answer(talk.say("show me what happened"), "Here it is.");
        h.tui.refresh();
        talk.card(run, &look);
        if busy {
            h.keys("and");
        }
        talk.end(run, serde_json::json!({ "reason": "stop" }));
        h.tui.refresh();
        if busy {
            assert_eq!(h.tui.view(), View::Chat, "a hand on the keys is not moved");
            assert!(h.screen().contains(" Open it "));
        } else {
            assert_eq!(h.tui.view(), View::Log);
            assert!(h.screen().contains("Esc goes back to the talk"));
            h.press(KeyCode::Esc);
            assert_eq!(h.tui.view(), View::Chat);
            // once: it does not open again at the next look
            talk.say("thanks");
            h.tui.refresh();
            assert_eq!(h.tui.view(), View::Chat);
        }
        assert!(h.sent.sent.borrow().is_empty(), "looking decides nothing");
    }
    // one left from before the bridge opened waits for a pick
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("show me"), "Here.");
    talk.card(run, &look);
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    assert_eq!(h.tui.view(), View::Chat);
    h.press(KeyCode::Left);
    h.press(KeyCode::Left);
    h.press(KeyCode::Enter);
    assert_eq!(h.tui.view(), View::Log);
}

#[test]
fn work_offered_stays_beside_the_box_while_the_talk_goes_on() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("What needs work?"), "The issues.");
    let task = talk.offer(run, "c1", "Every open issue has a label");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    let run = talk.answer(
        talk.say("yes, please fix it"),
        "Pick Start it and I will begin.",
    );
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("Every open issue has a label · its card is below"),
        "{s}"
    );
    assert_eq!(s.matches(" Start it    Not yet").count(), 1, "{s}");
    assert!(
        row_of(&s, "Pick Start it") < row_of(&s, "serves Repo hygiene"),
        "{s}"
    );
    h.press(KeyCode::Left);
    h.press(KeyCode::Left);
    h.press(KeyCode::Left);
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.sent.borrow().as_slice(), [Sent::Decide(task, true)]);
}

#[test]
fn of_a_plan_only_the_step_that_can_start_has_a_button() {
    let mut h = opened(120, 60);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("tidy it all"), "In six steps.");
    let mut after = Vec::new();
    for n in 1..=6 {
        let e = talk
            .l
            .create_call_execution(run, &format!("c{n}"), &script())
            .unwrap();
        let step = NewTask {
            title: format!("Step {n}"),
            serves: "goals/voyage-hygiene.md".into(),
            status: TaskStatus::Proposed,
            parent: Some(talk.id),
            created_by: Some((e, 1)),
        };
        let orders = Orders {
            after: after.clone(),
            ..Orders::default()
        };
        after = vec![talk.l.create_task_with(&step, &orders).unwrap()];
    }
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert_eq!(s.matches(" Start it    Not yet").count(), 1, "{s}");
    assert!(row_of(&s, " Start it ") < row_of(&s, "comes after “Step 1”"));
    assert!(s.contains("comes after “Step 5”"), "{s}");
}
