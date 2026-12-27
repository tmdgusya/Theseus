//! Each view rendered with `TestBackend` against the fixture ledger and a copy of the real World.

mod common;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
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
use theseus_genesis::{Event, Genesis, Line, Plank, STARTER, Stage, Store};
use theseus_lang::{Lang, Phrase};
use theseus_ledger::{
    ActOption, Attempt, Brief, Budgets, CallKey, Cap, Decider, EntryId, EntryKind, ExecutionId,
    Grade, Hold, Inscription, Ledger, LeftOut, Look, MessageId, Mode, ModeChangeId, NewAttachment,
    NewChange, NewExecution, NewLogEntry, NewModeChange, NewProposal, NewRun, NewTask, OfferId,
    Orders, Origin, Original, PetitionId, PlankSet, ProposalAuthor, ProposalId, Quoted, Ref, RunId,
    TaskId, TaskStatus, Tells, Verdict,
};
use theseus_tui::art::{PALETTES, contrast, seen};
use theseus_tui::when::{clock, day, moment};
use theseus_tui::{
    Alias, Bridge, ColorMode, Command, Heard, Hidden, Job, Model, Provider, Question, Reply,
    Roster, Speaking, Tui, TuiOptions, View, WithPictures,
};
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, PartialEq)]
enum Sent {
    Submit(String),
    Talk(String),
    Answer(PetitionId, String),
    Correct(EntryId, String),
    Discuss(PetitionId, String),
    Decide(TaskId, bool),
    /// Tried again from a card that said that it starts what it plans.
    AgainPlans(TaskId),
    /// Started from a card that said that it starts what it plans.
    StartPlans(TaskId),
    Review(ProposalId, String),
    TalkOver(ProposalId, String),
    About(TaskId, String),
    AnswerLeft,
    Choose(OfferId, Option<usize>),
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
    mode: Rc<Cell<Option<Mode>>>,
    shield: Rc<Cell<bool>>,
    /// The words of the card that offers yolo, as the engine has them.
    yolo: Rc<RefCell<Option<ActOption>>>,
    /// A command that makes no sense now, and why.
    moot: Rc<RefCell<Option<(String, String)>>>,
    /// The models as they stand, until the TUI has taken them.
    roster: Rc<RefCell<Option<Roster>>>,
    heard: Rc<RefCell<Vec<(Job, Heard)>>>,
    /// Why every message is refused.
    refuses: Rc<RefCell<Option<String>>>,
    no_crew: Rc<RefCell<BTreeMap<TaskId, Phrase>>>,
    dreaming: Rc<Cell<Option<bool>>>,
}

impl Bridge for Recorder {
    fn submit(&mut self, line: &str) -> Reply {
        self.sent.borrow_mut().push(Sent::Submit(line.to_owned()));
        if let Some(why) = self.refuses.borrow().clone() {
            return Err(why.into());
        }
        // where something was said before, a plain line is talk
        if let Some(path) = self
            .first
            .borrow()
            .as_ref()
            .filter(|_| !line.starts_with('/'))
        {
            let l = Ledger::open(path).unwrap();
            if let Some(talk) = l.conversation().unwrap() {
                l.say(talk, line, None).unwrap();
                return Ok("".into());
            }
        }
        let line = line.strip_prefix("/genesis ").unwrap_or(line);
        if self.first.borrow().is_some()
            && !line.starts_with('/')
            && theseus_genesis::asks(line) != theseus_genesis::Asks::Yes
        {
            return self.first_goal(Event::Begun {
                goal: line.into(),
                offer: None,
                project: Some("bakery".into()),
            });
        }
        Ok(format!("received: {line}").into())
    }
    /// As the engine does it where there is no World yet: talk is kept, whatever stands open.
    fn say_with(&mut self, said: WithPictures) -> Reply {
        let Some(path) = self.first.borrow().clone() else {
            return self.submit(&said.words);
        };
        self.push(Sent::Talk(said.words.clone()));
        let l = Ledger::open(&path).map_err(|e| e.to_string())?;
        let talk = l.conversation().unwrap();
        let talk = talk.unwrap_or_else(|| l.open_conversation("Talk", "world.md").unwrap());
        l.say(talk, &said.words, None).map_err(|e| e.to_string())?;
        Ok("".into())
    }
    fn refused(&self) -> BTreeMap<TaskId, Phrase> {
        self.no_crew.borrow().clone()
    }
    fn dreaming(&self) -> Option<bool> {
        self.dreaming.get()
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
        Ok("".into())
    }
    fn request_correction(&mut self, entry: EntryId, note: &str) -> Reply {
        self.sent
            .borrow_mut()
            .push(Sent::Correct(entry, note.to_owned()));
        Err("corrections attach to the next watch".into())
    }
    fn commands(&self) -> &'static [Command] {
        &[
            ("/dispatch", |_| "Send crews to the tasks that are ready"),
            ("/dream", |_| "Show the dream"),
            ("/dream now", |_| "Dream now"),
            ("/dream off", |_| "Stop dreaming"),
        ]
    }
    fn answer_left(&mut self) {
        self.push(Sent::AnswerLeft);
    }
    fn discuss_work(&mut self, work: TaskId, text: &str) -> Reply {
        self.push(Sent::About(work, text.to_owned()));
        Ok("".into())
    }
    fn discuss(&mut self, petition: PetitionId, text: &str) -> Reply {
        let sent = Sent::Discuss(petition, text.to_owned());
        self.sent.borrow_mut().push(sent);
        Ok("".into())
    }
    fn plans(&self, offer: TaskId) -> bool {
        let ledger = self.ledger.borrow();
        let l = ledger.as_ref().map(|path| Ledger::open(path).unwrap());
        l.is_some_and(|l| l.task(offer).unwrap().role.as_deref() == Some("navigator"))
    }
    fn again(&mut self, work: TaskId, plans: bool) -> Reply {
        assert!(plans, "a line does for the rest");
        self.push(Sent::AgainPlans(work));
        Ok("".into())
    }
    fn decide(&mut self, offer: TaskId, start: bool, plans: bool) -> Reply {
        let sent = match plans {
            true => Sent::StartPlans(offer),
            false => Sent::Decide(offer, start),
        };
        self.sent.borrow_mut().push(sent);
        if let Some(path) = self.ledger.borrow().as_ref() {
            let l = Ledger::open(path).map_err(|e| e.to_string())?;
            match plans {
                true => l.start_with_plans(offer),
                false => l.decide_offer(offer, start),
            }
            .map_err(|e| e.to_string())?;
        }
        Ok("".into())
    }
    fn discuss_proposal(&mut self, proposal: ProposalId, text: &str) -> Reply {
        let sent = Sent::TalkOver(proposal, text.to_owned());
        self.sent.borrow_mut().push(sent);
        Ok("".into())
    }
    /// As the engine does it: a file with uncommitted changes in the way stops an approval once.
    fn decide_proposal(&mut self, proposal: ProposalId, answer: &str) -> Reply {
        let sent = Sent::Review(proposal, answer.to_owned());
        self.sent.borrow_mut().push(sent);
        let path = self.ledger.borrow().clone().ok_or("no ledger")?;
        let l = Ledger::open(&path).map_err(|e| e.to_string())?;
        let fail = |e: theseus_ledger::Error| e.to_string();
        if let Some(why) = answer.strip_prefix("reject") {
            let why = Some(why.trim()).filter(|w| !w.is_empty());
            l.decide_proposal(proposal, Verdict::Rejected, Decider::Human, why)
                .map_err(fail)?;
            return Ok(format!("{proposal} is rejected. Nothing changed").into());
        }
        if answer == "approve" {
            l.decide_proposal(proposal, Verdict::Approved, Decider::Human, None)
                .map_err(fail)?;
            let dirty = "log.md has changes that are not committed; commit or undo them first";
            l.record_inscription(proposal, &Inscription::Failed(dirty.into()))
                .map_err(fail)?;
            return Err(
                format!("{proposal} is approved, but it is not in the World yet: {dirty}").into(),
            );
        }
        if answer != "try again" {
            return Err("say approve, or reject and why".into());
        }
        l.record_inscription(proposal, &Inscription::Begun(Default::default()))
            .map_err(fail)?;
        let commit = "0123456789abcdef".into();
        l.record_inscription(proposal, &Inscription::Applied { commit })
            .map_err(fail)?;
        Ok(format!("{proposal} is approved").into())
    }
    fn choose(&mut self, offer: OfferId, option: Option<usize>) -> Reply {
        self.sent.borrow_mut().push(Sent::Choose(offer, option));
        if let Some(path) = self.ledger.borrow().as_ref() {
            let l = Ledger::open(path).map_err(|e| e.to_string())?;
            let card = l.act_offer(offer).map_err(|e| e.to_string())?;
            if let Some(n) = option.filter(|n| card.options[*n].tells.is_some()) {
                let _ = (l.pass_on(offer, n, &"told".into())).map_err(|e| e.to_string())?;
                return Ok(Phrase::default());
            }
            l.choose_act(offer, option).map_err(|e| e.to_string())?;
            if option.is_some() {
                l.act_came(offer, &Ok("it is done".into()))
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok("".into())
    }
    fn moot(&self, line: &str) -> Option<Phrase> {
        let moot = self.moot.borrow();
        let (of, why) = moot.as_ref()?;
        (of == line).then(|| why.into())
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
    fn mode(&self) -> Option<Mode> {
        self.mode.get()
    }
    fn shield(&self) -> bool {
        self.shield.get()
    }
    fn set_mode(&mut self, mode: Mode, how: &str) -> Reply {
        self.mode.set(Some(mode));
        Ok(format!("{mode} by {how}").into())
    }
    fn yolo(&self) -> Option<ActOption> {
        self.yolo.borrow().clone()
    }
    fn trace(&mut self, target: &str) -> Option<Reply> {
        Some(match target.strip_prefix("procedure/")? {
            "guard@v1" => Ok("procedure/guard@v1 · rigging\n  ◀ imp/1 \"Guard\"\n".into()),
            _ => Err(format!("no plank {target}").into()),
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
        Ok("".into())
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
        Ok(format!("{alias} is {model}").into())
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

/// The same with nothing waiting for an answer and no work under way.
fn at_ease(w: u16, h: u16) -> Harness {
    let mut h = opened(w, h);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    l.answer(h.fx.ids.open, "Go ahead", &serde_json::json!("Go ahead"))
        .unwrap();
    // its crew was cut off in the fixture; here nothing is left to go on with
    l.set_task_status(h.fx.ids.triage, TaskStatus::Done)
        .unwrap();
    h.tui = again(&h);
    h
}

/// The TUI on the Log.
fn harness(w: u16, h: u16) -> Harness {
    let mut h = opened(w, h);
    h.go(View::Log);
    h
}

impl Harness {
    fn go(&mut self, view: View) {
        let n = view.key().trim_start_matches('F').parse().unwrap();
        self.press(KeyCode::F(n));
        assert_eq!(self.tui.view(), view);
    }

    fn ctrl(&mut self, ch: char) -> bool {
        self.tui
            .key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL))
    }

    /// On the Deck's first petition: the choice `n` to the right of `Why it asks`, chosen.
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
        if code == KeyCode::Enter {
            // it is for what is on the screen
            self.draw();
        }
        assert!(self.tui.key(KeyEvent::new(code, KeyModifiers::NONE)));
    }

    /// Goes down a list until the screen says `what`.
    fn down_to(&mut self, what: &str) -> String {
        for _ in 0..20 {
            let s = self.screen();
            if s.contains(what) {
                return s;
            }
            self.press(KeyCode::Down);
        }
        panic!("no {what:?}:\n{}", self.screen());
    }

    /// Long enough to see that a "yes" lit a button.
    fn glance(&self) {
        std::thread::sleep(std::time::Duration::from_millis(520));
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

/// Everything on screen as one line: what is wrapped is whole again.
fn words(screen: &str) -> String {
    let all: Vec<&str> = screen.split_whitespace().collect();
    all.join(" ")
}

/// The first row of the talk that names started work as `name`, and says `how` it stands.
fn started_row(screen: &str, name: &str, how: &str) -> Option<usize> {
    let row = format!("↳ {name} · {how}");
    screen.lines().position(|l| l.contains(&row))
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
    assert!(s.contains(" · ☾ night"), "{s}");
    // in a night watch a dream is the rule: italics, and no ☾ on every line
    let row = row_of(&s, "Rehearsed triageIssues");
    let entry = s.lines().nth(row).unwrap();
    assert!(!entry.contains('☾'), "{s}");
    let buf = h.draw();
    assert!(
        buf[cell_of(&buf, "Rehearsed")]
            .modifier
            .contains(Modifier::ITALIC)
    );
    assert!(s.contains("— shipwright · opus-5.5"), "{s}");
    // the day before it stands over it, in the same list
    assert!(row_of(&s, " · ☀ day") < row, "{s}");
}

#[test]
fn day_watch_shows_the_captain_and_the_correction() {
    let mut h = harness(120, 40);
    h.press(KeyCode::PageUp);
    let s = h.screen();
    assert!(s.contains(" · ☀ day"), "{s}");
    // what the user decided is told as theirs and set off by a bar
    let cap = row_of(&s, "You answered “");
    assert!(
        s.lines().nth(cap).unwrap().trim_start().starts_with('▌'),
        "{s}"
    );
    assert!(s.contains("[why]  — you"), "{s}");
    assert!(!s.contains("Captain"), "{s}");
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
fn enter_on_an_entry_opens_the_why_chain_to_the_vision() {
    let mut h = harness(120, 60);
    h.press(KeyCode::PageUp); // day watch; its first entry is the failure, citing exec/1#1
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
    assert!(s.contains("Goal Repo hygiene"), "{s}");
    assert!(s.contains("Goal Halve the maintenance burden"), "{s}");
    let vision = row_of(&s, "Vision Theseus");
    assert!(s.lines().nth(vision).unwrap().contains('✓'), "{s}");
    assert!(
        s.contains("procedures.triageIssues@v1"),
        "the planks are on the chain:\n{s}"
    );
    // Esc goes back to the entry
    h.press(KeyCode::Esc);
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
        s.lines().nth(row).unwrap().trim_start().starts_with('•'),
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
        .count()
        + usize::from(!s.contains("Awake."));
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
    for choice in [
        "Go ahead",
        "Stop the experiment",
        "Something else…",
        "Talk it over",
        "Why it asks",
    ] {
        assert!(s.contains(&format!(" {choice} ")), "{choice}: {s}");
    }
    // one row for the work, however many scripts ran for it
    assert_eq!(s.matches("Triage issues").count(), 2, "header, row: {s}");
    let row = s.lines().nth(row_of(&s, "▒ Triage issues")).unwrap();
    assert!(row.contains("needs you · "), "{s}");
    assert!(!s.contains("Dreams") && !s.contains("exec/"), "{s}");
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
    // Enter opens the work that asks, with the question and its answers
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("Esc back") && words(&s.replace('│', "")).contains(question),
        "{s}"
    );
    assert!(s.contains(" Go ahead ") && s.contains(" Why "), "{s}");
    // and Esc comes back to the question
    h.press(KeyCode::Esc);
    assert!(h.screen().contains(" Go ahead   Stop the experiment "));
}

#[test]
fn the_cursor_keeps_a_red_glyph_red() {
    let mut h = harness(120, 40);
    h.go(View::Deck);
    let buf = h.draw();
    let red = Color::Rgb(0xe8, 0x35, 0x2f);
    let flag = cell_of(&buf, "⚑ The pricing");
    assert_eq!(buf[flag].fg, red, "the ⚑ under the cursor");
    let raised = buf[flag].bg;
    assert_ne!(raised, INK, "a row never outshines the box");
    let word = buf[cell_of(&buf, "The pricing")].clone();
    assert_eq!((word.fg, word.bg), (INK, raised));
    assert!(word.modifier.contains(Modifier::BOLD));
    // while something is typed the row is only chosen
    h.keys("y");
    let buf = h.draw();
    let flag = cell_of(&buf, "⚑ The pricing");
    assert_eq!(buf[flag].fg, red);
    assert_ne!(buf[flag].bg, raised);
}

#[test]
fn answering_a_petition_leaves_a_receipt_and_wakes_its_execution() {
    let mut h = harness(120, 40);
    *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.clone());
    h.go(View::Deck);
    h.press(KeyCode::Right);
    assert!(h.screen().contains("Enter answer · it is final"));
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Answer(h.fx.ids.open, "Go ahead".into())]
    );
    let s = h.screen();
    assert!(
        s.contains("✓ answered “Go ahead” · The pricing experiment"),
        "{s}"
    );
    assert!(!s.contains("needs you"), "nothing waits now:\n{s}");
    // the cursor is on the work it woke, marked as news
    let woke = s.lines().nth(row_of(&s, "▒ Triage issues")).unwrap();
    assert!(woke.trim_start().starts_with('•'), "{s}");
    assert!(woke.contains("setting out"), "{s}");
    assert!(on_row(&h.draw(), "▒ Triage issues"), "{s}");
}

/// `approve8` was once the final answer to "8 or 9?": a draft set aside with Esc came back under
/// the choice picked after it.
#[test]
fn what_is_picked_wins_over_a_draft_set_aside() {
    let mut h = harness(120, 40);
    *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.clone());
    h.go(View::Deck);
    h.answer(3);
    h.keys("8");
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(s.contains("1 draft set aside"), "{s}");
    // the draft is still there for whoever wants it
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("› 8"));
    h.press(KeyCode::Esc);
    h.press(KeyCode::Left);
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Answer(h.fx.ids.open, "Stop the experiment".into())]
    );
    assert!(!h.screen().contains("draft"), "it went with the question");
}

#[test]
fn an_answer_in_ones_own_words_is_read_once_more_before_it_is_sent() {
    let mut h = harness(120, 40);
    h.go(View::Deck);
    h.answer(3);
    let s = h.screen();
    assert!(
        s.contains("⚑ Your answer to: The pricing experiment"),
        "{s}"
    );
    h.keys("only for new customers");
    h.press(KeyCode::Enter);
    assert!(h.sent.sent.borrow().is_empty(), "typing decides nothing");
    assert_eq!(h.tui.view(), View::Chat);
    let s = h.screen();
    assert!(s.contains("◇  Answer “only for new customers”?"), "{s}");
    assert!(
        s.contains(" Answer with this ") && s.contains(" Change it "),
        "{s}"
    );
    // nothing is picked at first
    h.press(KeyCode::Enter);
    assert!(h.sent.sent.borrow().is_empty());
    // the first arrow lands on the card nearest the box
    let pick = |h: &mut Harness, word: &str| {
        h.press(KeyCode::Right);
        if word == "Change it" {
            h.press(KeyCode::Right);
        }
        h.press(KeyCode::Enter);
    };
    pick(&mut h, "Change it");
    assert!(h.screen().contains("› only for new customers"));
    h.keys(" in May");
    h.press(KeyCode::Enter);
    // a refusal keeps the card
    *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.parent().unwrap().join("gone/none.db"));
    pick(&mut h, "Answer with this");
    let s = h.screen();
    assert!(s.contains("Answer “only for new customers in May”?"), "{s}");
    assert!(s.contains('✗'), "{s}");
    *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.clone());
    pick(&mut h, "Answer with this");
    let said = Sent::Answer(h.fx.ids.open, "only for new customers in May".into());
    assert_eq!(h.sent.sent.borrow().last(), Some(&said));
    let s = h.screen();
    assert!(s.contains("●  only for new customers in May"), "{s}");
    assert!(!s.contains("Answer with this"), "{s}");
    assert!(s.contains("›  Type a message"), "the box is free:\n{s}");
}

/// "네 좋아요" to a yes or no was sent as it was, and taken for a no.
#[test]
fn words_for_a_yes_or_no_go_along_with_a_verdict_that_is_picked() {
    let said = "네 좋아요, 그렇게 바꿔주세요";
    for (nth, sent) in [
        (1, format!("approve: {said}")),
        (2, "reject".to_owned()),
        (3, format!("reject: {said}")),
    ] {
        let mut h = at_ease(80, 24);
        let l = Ledger::open(&h.fx.ledger).unwrap();
        let both = ["approve".to_owned(), "reject".to_owned()];
        let id = l
            .park(h.fx.ids.asking, 2, "Change the World?", None, &both)
            .unwrap();
        *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.clone());
        h.tui.refresh();
        h.say(said);
        let s = h.screen();
        assert!(
            s.contains("a yes or a no?") && !s.contains("Answer with this"),
            "{s}"
        );
        h.press(KeyCode::Enter); // on nothing
        assert!(h.sent().is_empty(), "typing decides nothing");
        for _ in 0..nth {
            h.press(KeyCode::Right);
        }
        h.press(KeyCode::Enter);
        assert_eq!(h.sent(), [Sent::Answer(id, sent.clone())]);
        assert!(h.screen().contains(&sent));
    }
}

/// A bare yes to a yes or no lights "Approve" on the card it comes back on, and decides nothing.
#[test]
fn a_yes_to_a_yes_or_no_lights_approve_and_leaves_the_pick() {
    for arrow in [false, true] {
        let mut h = at_ease(80, 24);
        let l = Ledger::open(&h.fx.ledger).unwrap();
        let both = ["approve".to_owned(), "reject".to_owned()];
        let id = l
            .park(h.fx.ids.asking, 2, "Change the World?", None, &both)
            .unwrap();
        *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.clone());
        // work under way, which nobody could mean by a yes
        let talk = Talk::new(&h);
        let run = talk.answer(talk.say("고쳐 주세요"), "카드로 올렸습니다.");
        let work = talk.offer(run, "c1", "Fix the prices");
        talk.end(run, serde_json::json!({ "reason": "stop" }));
        talk.l.decide_offer(work, true).unwrap();
        talk.l.create_run(&talk.run(work)).unwrap();
        let _out = Hold::take(&h.fx.ledger, &work).unwrap().unwrap();
        h.tui.refresh();
        let s = h.screen();
        assert!(started_row(&s, "Fix the prices", "<1 min").is_some(), "{s}");
        h.say("네 좋아요");
        let s = h.screen();
        assert!(s.contains("Enter picks “Approve” · Esc leaves it"), "{s}");
        assert!(s.contains("a yes or a no?"), "{s}");
        h.press(KeyCode::Enter); // the second of two that end a line
        assert!(h.sent().is_empty(), "out of habit");
        let answer = if arrow {
            h.press(KeyCode::Right); // moved by hand: it was seen
            "reject"
        } else {
            h.glance();
            "approve: 네 좋아요"
        };
        h.press(KeyCode::Enter);
        assert_eq!(h.sent(), [Sent::Answer(id, answer.into())]);
    }
}

#[test]
fn words_typed_while_a_question_waits_come_back_and_talk_is_asked_about_once() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("hello"), "Hello.");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let sent = |h: &Harness| h.sent.sent.borrow().clone();
    let submit = |text: &str| Sent::Submit(text.into());

    // a question back is talk at once
    h.keys("What is this about?");
    h.press(KeyCode::Enter);
    assert_eq!(sent(&h), [submit("What is this about?")]);
    assert!(h.screen().contains("the question still waits"));

    // other words come back once
    h.keys("Lovely weather");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("◇  Answer “Lovely weather”?"), "{s}");
    assert!(s.contains("Nothing is sent until you pick."), "{s}");
    assert_eq!(sent(&h).len(), 1);
    // agreeing in words is not a pick
    h.keys("yes");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("Pick “Answer with this” with ← →"), "{s}");
    assert!(s.contains("Answer “Lovely weather”?"), "{s}");
    assert_eq!(sent(&h).len(), 1);
    // typing on makes it talk, in the order it was said, and is not asked about again
    h.keys("And how are you today");
    h.press(KeyCode::Enter);
    assert_eq!(
        sent(&h)[1..],
        [submit("Lovely weather"), submit("And how are you today")]
    );
    assert!(!h.screen().contains("Answer with this"));

    // an option always comes back, however it is typed
    h.keys("go ahead.");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("Answer “go ahead.”?"), "{s}");
    assert_eq!(sent(&h).len(), 3);
    // Ctrl+C says what would be lost
    assert!(h.ctrl('c'));
    assert!(h.screen().contains("“go ahead.” is not sent yet"));
    h.press(KeyCode::Right);
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    assert_eq!(sent(&h)[3..], [submit("go ahead.")]);
    assert_eq!(talk.l.open_petitions().unwrap().len(), 1);
    assert!(!sent(&h).iter().any(|s| matches!(s, Sent::Answer(..))));
}

#[test]
fn words_held_for_a_question_answered_elsewhere_go_back_to_the_box() {
    let mut h = opened(120, 50);
    h.keys("Lovely weather");
    h.press(KeyCode::Enter);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    l.answer(h.fx.ids.open, "Go ahead", &serde_json::json!("Go ahead"))
        .unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("› Lovely weather"), "{s}");
    assert!(s.contains("your words are back in the box"), "{s}");
    assert!(h.sent.sent.borrow().is_empty());
}

#[test]
fn a_question_shows_in_the_talk_with_its_options_and_how_it_was_answered_stays() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("hello"), "Hello.");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("⚑  The pricing experiment conflicts"), "{s}");
    assert!(
        s.contains("│  “Triage issues” waits for your answer"),
        "{s}"
    );
    // nothing is picked at first
    h.press(KeyCode::Enter);
    assert!(h.sent.sent.borrow().is_empty());
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let answer = Sent::Answer(h.fx.ids.open, "Go ahead".into());
    assert_eq!(h.sent.sent.borrow().as_slice(), [answer]);
    let s = h.screen();
    assert!(s.contains("●  Go ahead"), "{s}");
    assert!(!s.contains("Talk it over"), "{s}");
    // a bridge opened later reads it from the ledger
    h.tui = again(&h);
    let later = h.screen();
    assert!(
        row_of(&later, "The pricing experiment") < row_of(&later, "●  Go ahead"),
        "{later}"
    );
    assert!(
        row_of(&later, "Hello.") < row_of(&later, "The pricing"),
        "{later}"
    );
}

#[test]
fn the_deck_opens_on_the_question_and_keeps_its_choices_in_sight() {
    let mut h = harness(120, 40);
    h.go(View::Deck);
    h.press(KeyCode::Down);
    h.press(KeyCode::Down);
    h.go(View::Log);
    h.go(View::Deck);
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let answer = Sent::Answer(h.fx.ids.open, "Go ahead".into());
    assert_eq!(h.sent.sent.borrow().as_slice(), [answer]);

    let mut small = opened(40, 12);
    small.go(View::Deck);
    let s = small.screen();
    assert!(
        s.contains("Why it asks") && s.contains("Talk it over"),
        "{s}"
    );
}

#[test]
fn ctrl_u_clears_the_box() {
    let mut h = opened(120, 40);
    h.keys("half a thought");
    assert!(h.ctrl('u'));
    let s = h.screen();
    assert!(!s.contains("half a thought"), "{s}");
    // in an answer it clears the words and stays with the question
    h.go(View::Deck);
    h.answer(3);
    h.keys("no");
    h.ctrl('u');
    assert!(h.screen().contains("Your answer to: "));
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
    let mut h = at_ease(120, 40);
    h.go(View::Log);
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
    h.press(KeyCode::PageUp);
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
fn work_stands_under_the_goal_it_serves_and_no_talk_among_it() {
    let mut h = harness(120, 40);
    h.go(View::Deck);
    let s = h.screen();
    // what needs you, then the goal of that work, then the rest
    let needs = row_of(&s, "Needs you");
    let goal = row_of(&s, "  Repo hygiene");
    let task = row_of(&s, "▒ Triage issues");
    let polish = row_of(&s, "▒ Polish the Log view");
    assert!(needs < goal && goal < task && task < polish, "{s}");
    assert!(row_of(&s, "Other work") > task, "{s}");
    for no in ["Vision", "Your talk", "├", "└", "via "] {
        assert!(!s.contains(no), "{no}: {s}");
    }
    // a goal opens to what it says and what it is for
    to_row(&mut h, "Repo hygiene");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("What it is for") && s.contains("Esc back"),
        "{s}"
    );
}

#[test]
fn world_lists_the_canon_by_type_and_opens_what_it_goes_with() {
    let mut h = harness(120, 40);
    h.go(View::World);
    let s = h.screen();
    let world = row_of(&s, "  World 1");
    let charter = row_of(&s, "  Charter 1");
    let principle = row_of(&s, "  Principle 3");
    let design = row_of(&s, "  Design");
    assert!(
        world < charter && charter < principle && principle < design,
        "{s}"
    );
    // Enter opens the first, → goes to what it goes with, and Enter opens that the same way
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("Vision · settled · confirmed by owner"), "{s}");
    h.press(KeyCode::Right);
    assert!(h.screen().contains("→ grounded_in"), "{}", h.screen());
    h.press(KeyCode::Enter);
    let s = h.screen();
    let world = Bundle::load(&h.fx.world).unwrap();
    let ship = world_title(&world, "philosophy/ship-of-theseus.md");
    assert!(
        s.contains(ship.split(" — ").next().unwrap()),
        "{ship}:\n{s}"
    );
    assert!(s.contains("Principle · settled"), "{s}");
    // Esc comes back the way one went, to the same row
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("→ grounded_in"));
    h.press(KeyCode::Esc);
    h.press(KeyCode::Esc);
    assert!(
        on_row(&h.draw(), "An agent that turns goals"),
        "{}",
        h.screen()
    );
}

#[test]
fn a_settled_concept_carries_no_mark_and_a_draft_says_so() {
    let mut h = harness(120, 60);
    h.go(View::World);
    let s = h.screen();
    let world = Bundle::load(&h.fx.world).unwrap();
    let row = |title: &str| s.lines().nth(row_of(&s, title)).unwrap().trim_end();
    assert!(row("   Repo hygiene").ends_with(" draft"), "{s}");
    let epoch = world_title(&world, "goals/epoch-maintenance.md");
    let row = row(&format!("   {epoch}"));
    assert!(!row.ends_with("draft") && !row.ends_with("stable"), "{s}");
}

const INK: Color = Color::Rgb(0xee, 0xf1, 0xf6);

#[test]
fn it_opens_on_a_box_to_talk_in_at_the_end_of_the_thread() {
    let mut h = at_ease(120, 40);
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
    let mut h = at_ease(120, 40);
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
    let mut h = at_ease(120, 40);
    h.press(KeyCode::Enter);
    assert!(
        h.sent.sent.borrow().is_empty(),
        "an empty box sends nothing"
    );
    h.press(KeyCode::Down);
    assert!(h.screen().contains("› Tell me what needs work here"));
    h.press(KeyCode::Enter);
    let example = "Tell me what needs work here";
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
fn it_opens_on_the_question_that_waits() {
    let s = opened(120, 40).screen();
    assert!(s.contains("F3 answer"), "{s}");
    assert!(s.contains("⚑  The pricing experiment conflicts"), "{s}");
    assert!(
        s.contains(" Go ahead ") && s.contains("Talk to Theseus"),
        "{s}"
    );
}

#[test]
fn the_box_is_on_every_view_at_every_size() {
    for (w, ht) in [(40, 12), (60, 16), (80, 24), (120, 40), (200, 60)] {
        let mut h = opened(w, ht);
        for _ in 0..4 {
            let s = h.screen();
            assert!(s.contains("Talk to Theseus"), "{w}×{ht}:\n{s}");
            h.press(KeyCode::Tab);
        }
        assert_eq!(h.tui.view(), View::Chat, "Tab comes back around");
        h.keys(&"long words ".repeat(60));
        h.press(KeyCode::Home);
        for _ in 0..4 {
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
    // the few that come first, and how to find the others
    for name in ["/why", "/open", "/help", "type a letter to find"] {
        assert!(row_of(&s, name) < row_of(&s, "Talk to Theseus"), "{s}");
    }
    assert!(!s.contains("/dispatch"), "{s}");
    // a command that wants more is filled in, not sent
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("› /why "));
    h.press(KeyCode::Esc);
    // the start of one is filled in too: a slip of a letter must not send crews out
    h.keys("/dis");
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
    // help says the one thing that matters, and the rest when it is asked; it never reaches the
    // bridge
    h.say("/help");
    let s = h.screen();
    assert!(s.contains("Typing never decides."), "{s}");
    assert!(!s.contains("/dispatch   Send crews"), "{s}");
    h.press(KeyCode::Right);
    assert!(h.screen().contains("Enter read it"), "{}", h.screen());
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(!s.contains("Every command, view and key"), "said:\n{s}");
    assert!(s.contains("/dispatch   Send crews"), "{s}");
    assert!(s.contains("/dream      Show the dream: now, off"), "{s}");
    assert_eq!(h.sent.sent.borrow().len(), 1);
    // one that the arrows chose runs at once
    h.keys("/di");
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    let line = Sent::Submit("/dispatch".into());
    assert_eq!(h.sent.sent.borrow().as_slice(), [line.clone(), line]);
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
    h.answer(3);
    h.keys("wait");
    h.press(KeyCode::Tab);
    let s = h.screen();
    assert!(s.contains("Talk to Theseus"), "{s}");
    assert!(s.contains("1 draft set aside"), "{s}");
}

#[test]
fn the_header_carries_state_not_brand() {
    let mut h = harness(120, 40);
    // beside the talk it is told in the line above the box, and only there
    let talk = h.screen();
    let first = talk.lines().next().unwrap();
    assert_eq!(first.trim(), "Theseus");
    h.go(View::Deck);
    let buf = h.draw();
    let s = text(&buf);
    let header: String = s.lines().take(3).collect::<Vec<_>>().join("\n");
    for slop in ["T H E S E U S", "aegean", "budget", "executions ·", "live"] {
        assert!(!header.contains(slop), "{slop}:\n{header}");
    }
    // the project, the work in hand and what it is for, in the box's column
    assert!(
        header.starts_with(&format!(
            "{}Theseus · Triage issues  for Repo hygiene",
            " ".repeat(16)
        )),
        "{header}"
    );
    assert!(
        header.contains(" Chat   Work   History   Knowledge "),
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
    tui.key(KeyEvent::new(KeyCode::F(4), KeyModifiers::NONE));
    term.draw(|f| tui.render(f)).unwrap();
    let s = text(term.backend().buffer());
    assert!(s.contains("Nothing happened yet."), "{s}");
    assert!(!s.contains("ledger"), "{s}");
    assert!(
        !dir.path().join("none.db").exists(),
        "the TUI never creates the ledger"
    );
}

#[test]
fn news_from_the_engine_shows_in_the_chat_and_marks_its_tab() {
    let mut h = harness(120, 40);
    h.sent.news.borrow_mut().extend([
        Ok("task/3 \"Sort the notes\": t1-1 reported done — sorted".into()),
        Err("\"Chart the reef\" did not set sail: role reefer: no such role".into()),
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
    let mut h = harness(120, 70);
    let ids = h.fx.ids;
    let why = |h: &mut Harness, target: &str| {
        h.keys(&format!("/why {target}"));
        h.press(KeyCode::Enter);
        h.screen()
    };

    // A log entry: what its first citation leads to, over the Log.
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
    assert!(on_row(&h.draw(), "▒ Triage issues"), "{}", h.screen());

    // An answered petition: the user's decision in the Log, the petition unfolded.
    let s = why(&mut h, &ids.answered.to_string());
    assert_eq!(h.tui.view(), View::Log);
    assert!(s.contains(&format!("{} · answered", ids.answered)), "{s}");
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("You answered “"), "{}", h.screen());

    let _ = why(&mut h, &ids.triage.to_string());
    assert_eq!(h.tui.view(), View::Deck);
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
    assert!(s.contains("✗  there is no exec/999"), "{s}");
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

/// The header's budget line from `today` on: its text, and each cell's symbol and colour. Where
/// midnight UTC is not midnight here, the line ends with when its day began; that is left
/// out.
fn budget_row(buf: &Buffer) -> (String, Vec<(String, Color)>) {
    let (x, y) = cell_of(buf, "today  ");
    let cells: Vec<(String, Color)> = (x..buf.area.width)
        .map(|x| (buf[(x, y)].symbol().to_owned(), buf[(x, y)].fg))
        .collect();
    let line = cells.iter().map(|(s, _)| s.as_str()).collect::<String>();
    let from = theseus_tui::when::today_begins(Lang::En).map(|from| format!("  since {from}"));
    let line = line.trim_end();
    let line = from.and_then(|f| line.strip_suffix(&f)).unwrap_or(line);
    (line.to_owned(), cells)
}

#[test]
fn with_no_cap_the_header_says_so_in_words_and_draws_no_bar() {
    let mut h = harness(120, 40);
    let s = h.screen();
    assert!(
        !s.contains("today") && !s.contains("cap"),
        "nothing to tell yet:\n{s}"
    );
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
    h.keys(&format!("/why {e}"));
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
    /// Says a first goal, and that it is one.
    fn goal(&mut self, line: &str) {
        self.say(line);
        self.press(KeyCode::Down);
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
        x.goal("Build a booking app");
        x.say("small salons");
        x.press(KeyCode::Down);
        x.press(KeyCode::Enter);
        x.press(KeyCode::Up); // the last choice: Start over
        x.press(KeyCode::Up); // Skip
        x.press(KeyCode::Enter);
        x
    }
}

/// [`blank`] with no model connected.
fn unconnected(w: u16, h: u16) -> Harness {
    let mut x = blank(w, h);
    *x.sent.roster.borrow_mut() = Some(roster());
    x.tui.refresh();
    x
}

#[test]
fn a_first_goal_is_asked_about_and_laid_on_one_card() {
    let mut h = blank(110, 40);
    let s = h.screen();
    assert!(s.contains("or tell me your first goal"), "{s}");
    h.goal("Build a booking app");
    let s = h.screen();
    assert!(s.contains("Who is it for?") && s.contains("My team"), "{s}");
    assert_eq!(s.matches("Build a booking app").count(), 1, "{s}");
    assert!(
        s.chars()
            .filter(|c| ('\u{2801}'..='\u{28ff}').contains(c))
            .count()
            > 200,
        "{s}"
    );
    // a question back is talk, and the question stays open under it
    let mut h = unconnected(110, 40);
    h.goal("Build a booking app");
    h.say("why?");
    let s = h.screen();
    assert!(
        row_of(&s, "good enough") < row_of(&s, "Who is it for?"),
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
    assert_eq!(s.matches("not decided yet").count(), 1, "{s}");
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
        assert_eq!(
            (h.first().stage, h.first().card),
            (Stage::Card, 1),
            "{line}"
        );
    }
    let s = h.screen();
    assert!(
        s.contains("What must it keep to, or never do? · not decided yet"),
        "{s}"
    );
    h.press(KeyCode::Up);
    h.press(KeyCode::Enter); // None, just talking
    assert_eq!(
        h.sent().pop(),
        Some(Sent::Talk("Looks right, start".into()))
    );
    let s = h.screen();
    assert!(
        row_of(&s, "is this saved?") < row_of(&s, "This is what I understood"),
        "{s}"
    );
    // a line is changed where it stands, and the card asks again
    for _ in 0..3 {
        h.press(KeyCode::Up);
    }
    let s = h.screen();
    assert!(s.contains("›  not decided yet"), "{s}");
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Type the new wording"));
    h.say("Quick to use, always");
    let s = h.screen();
    let asks = row_of(&s, "What must it keep to");
    assert_eq!(row_of(&s, "Quick to use, always"), asks + 1, "{s}");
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
    let s = h.screen();
    assert!(s.contains("Agreed. I hold the work to this"), "{s}");
    // nobody is at it: it can be tried again, and there is no way back to offer
    assert!(s.contains("Try again") && !s.contains("Esc back"), "{s}");
}

fn no_goal(h: &Harness) -> bool {
    Store::open(&h.fx.ledger).unwrap().load().unwrap().is_none()
}

/// No list of words tells a greeting from a goal in every language: a pick does.
#[test]
fn a_first_message_is_a_goal_only_once_it_is_picked() {
    for line in ["도와줘", "그냥 둘러보는 중", "Build a till"] {
        let mut h = unconnected(80, 24);
        h.say(line);
        let s = h.screen();
        assert!(s.contains("Is this your first goal?"), "{line}\n{s}");
        assert!(no_goal(&h), "{line}");
        h.press(KeyCode::Enter); // on nothing
        assert!(no_goal(&h), "{line}");
        h.press(KeyCode::Up); // Connect a model
        h.press(KeyCode::Up);
        h.press(KeyCode::Enter);
        let s = h.screen();
        assert!(s.contains("tell me one thing you want done"), "{s}");
        assert!(no_goal(&h) && s.contains("Type your first goal"), "{s}");
        // it did say what else there is, and /new clears the talk
        h.say("/new");
        assert!(h.screen().contains("Press Enter to connect one"));
        assert_eq!(h.sent(), [], "{line}");
    }
    // a question is answered, and leaves the words that wait
    let mut h = blank(80, 24);
    h.say("예약 앱 만들기");
    // which people who type fast leave without its mark
    let asked = [
        "what are you?",
        "how do i use this program",
        "이건 무료인가요",
    ];
    for line in asked {
        h.say(line);
        let s = h.screen();
        assert!(s.contains("예약 앱 만들기"), "{line}\n{s}");
    }
    let mut sent = asked.map(|l| Sent::Submit(l.into()));
    // the first of them went out with the words before it
    sent[0] = Sent::Talk(format!("예약 앱 만들기\n{}", asked[0]));
    assert_eq!(h.sent(), sent);
}

/// A greeting, and a question that has its asking word in the middle, state no goal.
#[test]
fn how_a_newcomer_begins_is_answered_and_not_asked_about() {
    for line in ["안녕", "ㅎㅇ", "안녕 너 뭐 할 수 있어", "이거 어떻게 써"] {
        let mut h = blank(80, 24);
        h.say(line);
        assert_eq!(h.sent(), [Sent::Submit(line.into())]);
        assert!(!h.screen().contains("Is this your first goal?"), "{line}");
    }
    let mut h = blank(80, 24);
    h.say("뭐 하나 만들어줘");
    assert!(h.screen().contains("Is this your first goal?"));
}

/// Whoever types on without a pick was asked the same for every message, and never answered.
#[test]
fn whoever_types_on_is_answered_and_can_still_pick_what_they_said() {
    let begun = |picks: usize, goal: &str| {
        let mut h = blank(80, 24);
        h.say("예약 앱 만들기");
        h.say("손님이 많은 미용실이야");
        let said = "예약 앱 만들기\n손님이 많은 미용실이야";
        assert_eq!(h.sent(), [Sent::Talk(said.into())]);
        let s = h.screen();
        let last = row_of(&s, "Start with “손님이 많은 미용실이야”");
        assert!(row_of(&s, "Start with “예약 앱 만들기”") < last, "{s}");
        assert!(row_of(&s, "●  예약 앱 만들기") < last, "{s}");
        // and from then on every line is talk, a yes too
        for line in ["네", "음 글쎄"] {
            h.say(line);
            assert_eq!(h.sent().last(), Some(&Sent::Submit(line.into())));
        }
        let s = h.screen();
        assert!(s.contains("Type a message") && no_goal(&h), "{s}");
        h.press(KeyCode::Enter); // on nothing
        assert!(no_goal(&h));
        for _ in 0..picks {
            h.press(KeyCode::Down);
        }
        h.press(KeyCode::Enter);
        assert_eq!(h.first().goal, goal);
        h
    };
    begun(1, "예약 앱 만들기");
    let mut h = begun(2, "손님이 많은 미용실이야");
    assert_eq!(h.screen().matches("●  손님이 많은 미용실이야").count(), 1);
    // Esc leaves the offer, and what was said stays said
    let mut h = blank(80, 24);
    h.say("예약 앱 만들기");
    h.say("이게 뭐야");
    assert_eq!(h.screen().matches("Start with “").count(), 1);
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(
        !s.contains("Start with “") && s.contains("예약 앱 만들기"),
        "{s}"
    );
}

/// Between one question and the next there is a moment without one. What is sent in it was kept in
/// the box without a word, and what was typed next stuck to it.
#[test]
fn an_answer_sent_before_the_question_shows_waits_under_it() {
    let moving = || {
        let mut h = blank(110, 60);
        let mut opts = TuiOptions::new(&h.fx.ledger, &h.fx.world, Box::new(h.sent.clone()));
        opts.motion = true;
        opts.splash = false;
        h.tui = Tui::new(opts).unwrap();
        h.goal("Build a till");
        let s = h.screen();
        assert!(!s.contains("Who is it for?"), "not yet:\n{s}");
        h
    };
    let mut h = moving();
    h.say("우리 단골");
    let s = h.screen();
    assert!(
        s.contains("Who is it for?") && s.contains("●  우리 단골"),
        "{s}"
    );
    assert!(s.contains("Enter picks “It is my answer”"), "{s}");
    h.press(KeyCode::Enter); // the second of two that end a line
    assert_eq!(h.first().asking(), Some(Line::Who));
    h.glance();
    h.press(KeyCode::Enter);
    assert_eq!(h.first().who.text(), Some("우리 단골"));
    // the same before the next question; what is typed after it stays its own
    h.screen();
    h.say("돈이 돼");
    let s = h.screen();
    assert!(s.contains("What gets better when it is done?"), "{s}");
    h.say("손님이 다시 온다");
    assert_eq!(h.first().why.text(), Some("손님이 다시 온다"));
    assert!(h.screen().contains("●  돈이 돼"));
    // a question back is a question, also there
    let mut h = moving();
    h.say("이거 왜 물어보는거야");
    assert_eq!(
        h.sent().last(),
        Some(&Sent::Talk("이거 왜 물어보는거야".into()))
    );
    assert_eq!(h.first().asking(), Some(Line::Who));
}

/// The first goal lives in Chat. A line about it that was typed on another view did its work
/// there unseen: the view stayed as it was, and its box spoke of choices it did not have.
#[test]
fn what_is_typed_on_another_view_goes_to_the_first_goal_in_chat() {
    let away = |h: &mut Harness, view: View, hint: &str| {
        h.go(view);
        let s = h.screen();
        assert!(s.contains(hint) && !s.contains("to choose"), "{s}");
    };
    let waits = "A question waits for you in Chat";
    for view in [View::Deck, View::Log, View::World] {
        for mut h in [blank(80, 24), unconnected(80, 24)] {
            away(&mut h, view, "Type your first goal");
            h.say("Build a till");
            let s = h.screen();
            assert!(s.contains("Is this your first goal?"), "{s}");
        }
        // typed on, from there again
        let mut h = blank(80, 24);
        h.say("Build a till");
        away(&mut h, view, waits);
        h.say("for a small shop");
        let s = h.screen();
        assert!(s.contains("Start with “for a small shop”"), "{s}");
        away(&mut h, view, "Type a message");

        // an answer waits under its question, which was not on screen
        let mut h = blank(80, 24);
        h.goal("Build a till");
        away(&mut h, view, waits);
        h.say("my regulars");
        let s = h.screen();
        assert!(s.contains("Who is it for?"), "{s}");
        assert!(s.contains("Enter picks “It is my answer”"), "{s}");
        assert_eq!(h.first().asking(), Some(Line::Who));
        // and what came before it is not lost when another follows from there
        h.go(view);
        h.say("the neighbours");
        assert!(h.screen().contains("●  my regulars"));
        h.glance();
        h.press(KeyCode::Enter);
        assert_eq!(h.first().who.text(), Some("the neighbours"));
        // a choice by its name is no answer
        h.go(view);
        h.say("skip");
        assert!(h.screen().contains("What must it keep to"));
        assert_eq!(h.first().asking(), Some(Line::Rule));
        // and a question back is a question
        h.go(view);
        h.say("why do you ask?");
        assert!(h.screen().contains("What must it keep to"));
        assert_eq!(h.sent().last(), Some(&Sent::Talk("why do you ask?".into())));

        // words about the card
        let mut h = Harness::at_card(80, 40);
        away(&mut h, view, "What I understood waits for you in Chat");
        h.say("Only for the shop");
        let s = h.screen();
        assert!(
            s.contains("Only for the shop") && s.contains("None, just talking"),
            "{s}"
        );
    }
}

/// A question that comes while another view is open is marked on the tab of Chat.
#[test]
fn a_question_that_comes_on_another_view_is_marked_on_chat() {
    let mut h = blank(80, 24);
    h.goal("Build a till");
    h.go(View::Deck);
    assert!(!h.screen().contains("Chat •"));
    // answered on another screen, and the next one waits here
    let store = Store::open(&h.fx.ledger).unwrap();
    let answer = Event::Answered {
        question: Line::Who,
        text: Some("me".into()),
    };
    store.append(&answer).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("Chat •"), "{s}");
    h.go(View::Chat);
    let s = h.screen();
    assert!(
        !s.contains("Chat •") && s.contains("What gets better"),
        "{s}"
    );
}

/// Nothing that was typed on the way to a goal is lost.
#[test]
fn what_was_said_before_the_goal_stays() {
    let mut h = unconnected(80, 40);
    h.say("a few ideas");
    h.say("a little shop");
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(s.contains("┃ › a little shop"), "{s}");
    assert!(s.contains("●  a few ideas"), "it waits again: {s}");
    h.press(KeyCode::Enter);
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert_eq!(h.first().goal, "a little shop");
    assert!(
        row_of(&s, "a few ideas") < row_of(&s, "a little shop"),
        "{s}"
    );
    // a goal stated by the command leaves what waited in the talk as well
    let mut h = unconnected(80, 40);
    h.say("a few ideas");
    h.say("/genesis Build a till");
    assert_eq!(h.first().goal, "Build a till");
    assert!(h.screen().contains("●  a few ideas"));
}

/// With a model, whatever is no goal is talk, which the engine answers and keeps.
#[test]
fn a_project_without_a_goal_is_talked_about_once_a_model_is_connected() {
    let mut h = blank(80, 24);
    let said = "이 코드 좀 설명해줘";
    h.say(said);
    h.press(KeyCode::Up); // No, just talking
    h.press(KeyCode::Enter);
    assert_eq!(h.sent(), [Sent::Talk(said.into())]);
    let s = h.screen();
    assert!(no_goal(&h) && s.contains("이 코드 좀 설명해줘"), "{s}");
    assert!(!s.contains("Is this your first goal?"), "{s}");
    assert!(s.contains("Type a message"), "{s}");
    // from then on a plain line is talk too, and is not asked about
    h.say("그렇게 해줘");
    assert_eq!(h.sent().last(), Some(&Sent::Submit("그렇게 해줘".into())));
    assert!(!h.screen().contains("Is this your first goal?"));
    // a new conversation is the engine's to open
    h.say("/new");
    assert_eq!(h.sent().last(), Some(&Sent::Submit("/new".into())));

    // a question while the first goal is open is answered above it, and the question stays
    let mut h = blank(80, 30);
    h.goal("Build a till");
    h.say("누가 쓰는지가 왜 중요해?");
    let said = Sent::Talk("누가 쓰는지가 왜 중요해?".into());
    assert_eq!(h.sent().last(), Some(&said));
    let s = h.screen();
    assert!(
        row_of(&s, "왜 중요해?") < row_of(&s, "Who is it for?"),
        "{s}"
    );
    assert_eq!(h.first().asking(), Some(Line::Who));
    // Esc stops the answer before it takes anything back
    *h.sent.speaking.borrow_mut() = Some(Speaking::default());
    h.tui.refresh_if_due();
    h.press(KeyCode::Esc);
    assert_eq!(h.sent().last(), Some(&Sent::Hush));
    assert_eq!(h.first().asking(), Some(Line::Who));
}

#[test]
fn the_card_says_what_an_agreement_writes() {
    let mut h = Harness::at_card(110, 40);
    // the fixture's World is in no repository
    let s = h.screen();
    let flat = s.replace('│', "");
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains("I write this as 2 short pages"), "{s}");
    assert!(
        flat.contains("keep every earlier version of them there, with git"),
        "{s}"
    );
    assert!(flat.contains("Then the work starts."), "{s}");
    // a line that adds a page is counted
    for _ in 0..3 {
        h.press(KeyCode::Up);
    }
    h.press(KeyCode::Enter);
    h.say("Quick to use, always");
    let s = h.screen();
    assert!(s.contains("2 short pages"), "it is about this goal: {s}");
    for _ in 0..3 {
        h.press(KeyCode::Up);
    }
    h.press(KeyCode::Enter);
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter); // for everything done here
    let s = h.screen();
    assert!(s.contains("3 short pages"), "{s}");
}

#[test]
fn a_word_after_the_first_goal_does_not_lose_it() {
    let mut h = blank(80, 24);
    h.say("예약 앱 만들기");
    // a yes in any language decides nothing, and leaves the card and its words as they are
    h.say("네");
    let s = h.screen();
    assert!(s.contains("Pick “Yes, start with this”"), "{s}");
    assert!(s.contains("●  예약 앱 만들기"), "{s}");
    let mut h = unconnected(80, 24);
    h.say("예약 앱 만들기");
    h.say("음");
    let s = h.screen();
    assert!(s.contains("before it: 예약 앱 만들기"), "{s}");
    h.press(KeyCode::Down);
    h.press(KeyCode::Right); // the arrows are one
    h.press(KeyCode::Enter);
    assert_eq!(h.first().goal, "예약 앱 만들기");
    // Esc gives the words back, before anything is stated and after
    let mut h = blank(80, 24);
    h.say("Build a till");
    h.ctrl('c');
    assert!(h.screen().contains("is not saved yet"));
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("┃ › Build a till"));
    // an example was picked already
    let mut h = blank(80, 24);
    for _ in 0..3 {
        h.press(KeyCode::Down);
    }
    h.press(KeyCode::Enter);
    assert_eq!(h.first().goal, "Build a booking app for salons");
}

#[test]
fn the_first_goal_can_be_dropped_and_stepped_back_from_until_it_is_agreed_to() {
    // at each question, and at the card
    for answers in 0..4 {
        for how in ["pick", "/new", "start over"] {
            let mut h = blank(80, 24);
            h.goal("Build a till");
            for _ in 0..answers {
                h.press(KeyCode::Down);
                h.press(KeyCode::Enter);
            }
            assert!(h.screen().contains("Start over"));
            if how == "pick" {
                // the last choice; on the card the arrows begin above it
                h.press(KeyCode::Up);
                for _ in 0..5 {
                    h.press(KeyCode::Down);
                }
                h.press(KeyCode::Enter);
            } else {
                h.say(how);
                if how == "/new" && !no_goal(&h) {
                    // the stand-in bridge has no /new of its own
                    let store = Store::open(&h.fx.ledger).unwrap();
                    store.append(&Event::StartedOver).unwrap();
                    h.tui.refresh();
                }
            }
            let s = h.screen();
            assert!(no_goal(&h) && s.contains("nothing is saved"), "{how}\n{s}");
            h.goal("Build a kiosk");
            assert_eq!(h.first().asking(), Some(Line::Who));
        }
    }
    let mut h = Harness::at_card(80, 24);
    h.press(KeyCode::Esc);
    assert_eq!(h.first().asking(), Some(Line::Rule));
    assert!(
        h.screen().contains("›  Skip"),
        "what it was is under the cursor"
    );
    h.press(KeyCode::Esc);
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert_eq!(h.first().asking(), Some(Line::Who));
    assert!(s.contains("┃ › small salons"), "{s}");
    h.press(KeyCode::Esc); // clears the box
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(no_goal(&h), "{s}");
    assert!(
        s.contains("Is this your first goal?") && s.contains("Build a booking app"),
        "{s}"
    );
}

#[test]
fn a_change_typed_on_the_card_is_trimmed_before_it_goes_in() {
    let mut h = Harness::at_card(80, 24);
    h.say("대형 미용실용으로 바꿔줘");
    assert_eq!(h.first().card, 1);
    for _ in 0..3 {
        h.press(KeyCode::Down);
    }
    // the lines of the card can be picked, and say what they say now
    let s = h.screen();
    assert!(s.contains("›  Who is it for? · small salons"), "{s}");
    assert!(
        s.contains("What gets better when it is done? · It saves time"),
        "{s}"
    );
    h.press(KeyCode::Enter);
    // the words are trimmed before they go in
    let s = h.screen();
    assert!(s.contains("┃ › 대형 미용실용으로 바꿔줘"), "{s}");
    assert_eq!(h.first().who.text(), Some("small salons"));
    for _ in 0.."으로 바꿔줘".chars().count() {
        h.press(KeyCode::Backspace);
    }
    h.press(KeyCode::Enter);
    assert_eq!(h.first().who.text(), Some("대형 미용실용"));
    assert_eq!((h.first().stage, h.first().card), (Stage::Card, 2));
    // Esc gives the words back, and changes nothing
    h.say("faster");
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(
        s.contains("┃ › faster") && s.contains("Looks right, start"),
        "{s}"
    );
    assert_eq!(h.first().card, 2);
}

#[test]
fn the_card_connects_a_model_and_the_agreement_goes_on_by_itself() {
    let to_model = |h: &mut Harness| {
        h.press(KeyCode::Enter); // connect a model and start
        h.press(KeyCode::Down);
        h.press(KeyCode::Enter);
    };
    let mut h = Harness::at_card(80, 24);
    *h.sent.roster.borrow_mut() = Some(roster());
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("connect a model and start"), "{s}");
    // left without a model, nothing is agreed to
    h.press(KeyCode::Down);
    to_model(&mut h);
    for _ in 0..4 {
        h.press(KeyCode::Esc);
        if h.screen().contains("This is what I understood") {
            break;
        }
    }
    assert_eq!(h.first().stage, Stage::Card);
    // words lead there too, and agree to nothing
    h.say("connect a model");
    assert!(h.screen().contains("Whose model shall I think with?"));
    h.press(KeyCode::Esc);
    assert_eq!(h.first().stage, Stage::Card);
    // and what was picked before them is picked no more
    assert!(!h.screen().contains("›  Looks right, connect a model"));
    h.press(KeyCode::Down);
    assert!(h.screen().contains("›  Looks right, connect a model"));
    to_model(&mut h);
    let mut ready = roster();
    ready.blocked = None;
    *h.sent.roster.borrow_mut() = Some(ready);
    h.press(KeyCode::Enter);
    assert_eq!(h.first().agreed.unwrap().0, 1);
}

/// The globe has what the talk leaves over, comes to rest, and an arrow pressed before the
/// question is the first one of it.
#[test]
fn the_globe_gives_way_to_the_talk_and_rests() {
    let globe = |s: &str| s.chars().any(|c| ('\u{2801}'..='\u{28ff}').contains(&c));
    let moving = |h: &Harness| {
        let mut opts = TuiOptions::new(&h.fx.ledger, &h.fx.world, Box::new(h.sent.clone()));
        opts.motion = true;
        Tui::new(opts).unwrap()
    };
    let small = Harness::at_card(80, 24);
    let mut h = Harness::at_card(110, 60);
    assert!(globe(&h.screen()));
    h.tui = again(&small);
    h.term = Terminal::new(TestBackend::new(80, 24)).unwrap();
    assert!(!globe(&h.screen()));

    let mut h = blank(110, 60);
    h.tui = moving(&h);
    h.tui.refresh();
    h.goal("Build a till");
    assert!(h.tui.animating());
    assert!(!h.screen().contains("Who is it for?"), "it gathers");
    h.press(KeyCode::Down);
    // while the box settles there is room for the last choices only
    std::thread::sleep(std::time::Duration::from_millis(800));
    let s = h.screen();
    assert!(s.contains("›  Just me"), "{s}");
    std::thread::sleep(std::time::Duration::from_millis(5000));
    h.tui.refresh();
    h.screen();
    assert!(!h.tui.animating(), "at rest");
}

/// Nothing here can tell that a line answers another question, so the card shows which.
#[test]
fn a_line_of_the_card_stands_under_its_question_and_is_changed_in_one_step() {
    let mut h = blank(80, 24);
    h.goal("단골 손님 문자 만들기");
    let cry = "영어를 못 읽겠어요. 한국말로 해주세요";
    for line in ["우리 가게 단골", cry, "짧게"] {
        h.say(line);
    }
    let s = h.screen();
    let card = row_of(&s, "This is what I understood");
    assert!(row_of(&s, "Looks right, start") > card, "{s}");
    let lines: Vec<&str> = s.lines().skip(card).collect();
    let asks = lines
        .iter()
        .position(|l| l.contains("What gets better when it is done?"));
    assert!(lines[asks.unwrap() + 1].contains(cry), "{s}");
    // up to it, Enter, and the new words
    for _ in 0..4 {
        h.press(KeyCode::Up);
    }
    assert!(h.screen().contains(&format!("›  {cry}")));
    h.press(KeyCode::Enter);
    h.press(KeyCode::Enter); // Change the words
    h.say("단골이 다시 온다");
    let g = h.first();
    assert_eq!(
        (g.why.text(), g.stage),
        (Some("단골이 다시 온다"), Stage::Card)
    );
    h.press(KeyCode::Down);
    assert!(h.screen().contains("›  Looks right, start"));
}

/// The card says what each line holds for, and that can be changed on it.
#[test]
fn a_line_of_the_card_holds_for_this_goal_or_for_everything() {
    let mut h = blank(80, 24);
    h.goal("사과문 쓰기");
    for line in ["박 손님", "손님이 다시 온다", "할인 준다는 말은 하지마"] {
        h.say(line);
    }
    let s = h.screen();
    let under = |s: &str, asks: &str, holds: &str| {
        let row = row_of(s, asks);
        let text: Vec<_> = s.lines().skip(row).take(2).collect();
        assert!(text.join(" ").contains(holds), "{asks} {holds}\n{s}");
    };
    let (all, one) = ("for all work here", "for this goal only");
    under(&s, "What gets better when it is done?", all);
    under(&s, "What must it keep to, or never do?", one);
    under(&s, "Who is it for?", one);
    for _ in 0..3 {
        h.press(KeyCode::Up);
    }
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("“What must it keep to, or never do?” What about it?"),
        "{s}"
    );
    // Esc leaves it, with the cursor where it was
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("›  할인 준다는 말은 하지마"));
    h.press(KeyCode::Enter);
    // words do what the choice does, too
    h.say("hold it for all work here from now on");
    let g = h.first();
    assert_eq!((g.card, g.is_wide(Line::Rule)), (2, true));
    under(&h.screen(), "What must it keep to, or never do?", all);
    // and nothing holds that nobody said
    h.press(KeyCode::Esc);
    h.press(KeyCode::Esc);
    assert_eq!(h.first().asking(), Some(Line::Rule));
}

/// An answer that came while the card is open is not hidden by it, and the card not by the answer.
#[test]
fn the_card_folds_while_an_answer_is_newer() {
    let mut h = Harness::at_card(80, 24);
    *h.sent.roster.borrow_mut() = Some(roster());
    h.tui.refresh();
    h.say("why is this a card?");
    let s = h.screen();
    assert!(s.contains("why is this a card?"), "{s}");
    assert!(s.contains("These lines guide every choice I make."), "{s}");
    assert!(
        s.contains("Show the card") && s.contains("⚑  Your first goal waits"),
        "{s}"
    );
    assert!(
        !s.contains("│     Looks right"),
        "nothing to agree to unseen: {s}"
    );
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("│     Looks right") && !s.contains("Show the card"),
        "{s}"
    );
    assert_eq!(h.first().stage, Stage::Card);
    // where both have room, both are there
    let mut h = Harness::at_card(110, 60);
    *h.sent.roster.borrow_mut() = Some(roster());
    h.tui.refresh();
    h.say("why is this a card?");
    let s = h.screen();
    assert!(
        s.contains("│     Looks right") && s.contains("These lines guide"),
        "{s}"
    );
}

/// Where ↑ chooses it brings no dropped words back: Enter would send them.
#[test]
fn up_only_chooses_while_there_is_something_to_choose() {
    let mut h = Harness::at_card(80, 24);
    h.keys("서비스 준다는 말은 빼줘");
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(
        s.contains("cleared") && !s.contains("brings it back"),
        "{s}"
    );
    h.press(KeyCode::Up);
    let s = h.screen();
    assert!(!s.contains("서비스 준다는 말은 빼줘"), "{s}");
    assert!(s.contains("›  Build a booking app"), "{s}");
}

/// What may be an answer and may be a question is asked back; a question without its mark is one.
#[test]
fn a_question_is_no_answer_with_or_without_its_mark() {
    let mut h = blank(80, 24);
    h.goal("Build a till");
    for line in ["why do u ask", "왜 물어보시나요"] {
        h.say(line);
        assert_eq!(h.sent().pop(), Some(Sent::Talk(line.into())));
        assert_eq!(h.first().asking(), Some(Line::Who), "{line}");
    }
    h.say("whoever buys here, 단골 손님이죠");
    h.screen();
    assert_eq!(h.first().asking(), Some(Line::Who));
    let s = h.screen();
    assert!(s.contains("Is that your answer, or do you ask me"), "{s}");
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    let g = h.first();
    assert_eq!(g.who.text(), Some("whoever buys here, 단골 손님이죠"));
    h.say("when it rains we sell more");
    h.press(KeyCode::Up);
    h.press(KeyCode::Enter);
    let asked = Sent::Talk("when it rains we sell more".into());
    assert_eq!(h.sent().pop(), Some(asked));
    assert_eq!(h.first().asking(), Some(Line::Why));
    // the words go back into the box as well
    h.say("when it rains we sell more");
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("┃ › when it rains we sell more"));
}

/// What was answered and agreed to stands where it was said, after what came before it.
#[test]
fn answers_stand_in_the_order_they_were_given() {
    let mut h = unconnected(80, 60);
    h.goal("Build a till");
    h.say("small salons");
    h.say("why that?");
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter); // It saves time
    h.say("and why this one?");
    let s = h.screen();
    let rows = [
        "Build a till",
        "small salons",
        "why that?",
        "It saves time",
        "and why this one?",
    ]
    .map(|text| row_of(&s, text));
    assert!(rows.is_sorted(), "{rows:?}\n{s}");
}

#[test]
fn a_first_goal_fits_small_terminals_and_goes_on_after_a_restart() {
    for (w, hh) in [(80, 24), (60, 20), (40, 14), (200, 60)] {
        let mut h = Harness::at_card(w, hh);
        let s = h.screen();
        assert!(
            s.contains("Looks right, start") && s.contains("Start over"),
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
        keeps: None,
        tells: None,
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

    /// The standing order of this bridge.
    fn sets_yolo(&self, at: &str) -> ModeChangeId {
        let change = NewModeChange {
            session: None,
            was: Some(Mode::Pilot),
            mode: Mode::Yolo,
            how: "Shift+Tab".into(),
            at: at.into(),
        };
        self.l.record_mode_in(Some("this bridge"), &change).unwrap()
    }

    fn script(&self, run: RunId, call: &str) -> ExecutionId {
        self.l.create_call_execution(run, call, &script()).unwrap()
    }

    fn card(&self, run: RunId, options: &[ActOption]) -> OfferId {
        let e = self
            .l
            .create_call_execution(run, "card", &script())
            .unwrap();
        self.l.offer_acts(e, 1, options).unwrap()
    }

    fn work(&self, title: &str, parent: TaskId, by: Option<(ExecutionId, u32)>) -> NewTask {
        NewTask {
            title: title.into(),
            serves: "goals/voyage-hygiene.md".into(),
            status: TaskStatus::Proposed,
            parent: Some(parent),
            created_by: by,
        }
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

/// Briefing.tla: the card shows whose words are whose before the work is started, and `/why` where
/// they are from.
#[test]
fn a_card_shows_what_was_agreed_and_whose_words_they_are() {
    let mut h = opened(80, 50);
    let talk = Talk::new(&h);
    let message = talk.say("do it again but use the median. dont touch the old file");
    let run = talk.answer(message, "I offer it.");
    let exec = talk.script(run, "c1");
    let quoted = |words: &str| Quoted {
        words: words.into(),
        message,
        pasted: false,
    };
    let orders = Orders {
        brief: Brief {
            said: vec![quoted("use the median."), quoted("dont touch the old file")],
            added: vec!["The new report goes to report-2.md, beside the one from yesterday that they liked.".into()],
        },
        ..Orders::default()
    };
    let new = NewTask {
        title: "The report uses the median".into(),
        serves: "goals/voyage-hygiene.md".into(),
        status: TaskStatus::Proposed,
        parent: Some(talk.id),
        created_by: Some((exec, 1)),
    };
    let task = talk.l.create_task_with(&new, &orders).unwrap();
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    let places: Vec<_> = [
        "◇  The report uses the median",
        "│  you said",
        "│  “use the median.”",
        "│  “dont touch the old file”",
        "│  Theseus also tells the crew",
        "│  • The new report goes to report-2.md,",
        "Start it",
    ]
    .iter()
    .map(|line| s.find(line).unwrap_or_else(|| panic!("{line}\n{s}")))
    .collect();
    assert!(places.is_sorted(), "{s}");
    h.say(&format!("/why {task}"));
    let s = h.screen();
    assert!(s.contains(&format!("“use the median.” · {message}")), "{s}");
}

/// A brief of many lines is read in two groups, each named once, and not as one block.
#[test]
fn a_long_brief_is_read_in_groups() {
    let mut h = at_ease(80, 50);
    let mut opts = TuiOptions::new(&h.fx.ledger, &h.fx.world, Box::new(h.sent.clone()));
    opts.motion = false;
    opts.language = theseus_lang::Setting::Always(Lang::Ko);
    h.tui = Tui::new(opts).unwrap();
    let talk = Talk::new(&h);
    let message = talk.say("오케이 좋아 그러면 우리 철학에 맞게 잘 돌도록 아키텍쳐 잡아봐");
    let run = talk.answer(message, "카드에 올렸어요.");
    let exec = talk.script(run, "c1");
    let orders = Orders {
        brief: Brief {
            said: vec![Quoted {
                words: "오케이 좋아 그러면 우리 철학에 맞게 잘 돌도록 아키텍쳐 잡아봐".into(),
                message,
                pasted: false,
            }],
            added: vec![
                "기억은 프로젝트 전체로 이어진다. 지금 대화의 최근 내용이 우선이고, 다른 대화의 내용은 필요할 때만 찾아온다.".into(),
                "자동 요약은 이번 범위가 아니다.".into(),
            ],
        },
        ..Orders::default()
    };
    let new = NewTask {
        title: "지난 대화를 출처와 함께 찾아 답하기".into(),
        serves: "goals/voyage-hygiene.md".into(),
        status: TaskStatus::Proposed,
        parent: Some(talk.id),
        created_by: Some((exec, 1)),
    };
    talk.l.create_task_with(&new, &orders).unwrap();
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    let card = &s[s.find("◇  지난 대화를").unwrap_or_else(|| panic!("{s}"))..];
    let rows: Vec<&str> = card.lines().map(str::trim).skip(2).take(12).collect();
    let shown = [
        "│",
        "│  하신 말",
        "│  “오케이 좋아 그러면 우리 철학에 맞게 잘 돌도록 아키텍쳐 잡아봐”",
        "│",
        "│  Theseus가 크루에게 주는 추가 지시",
        "│  • 기억은 프로젝트 전체로 이어진다. 지금 대화의 최근 내용이 우선이고,",
        "│    다른 대화의 내용은 필요할 때만 찾아온다.",
        "│",
        "│  • 자동 요약은 이번 범위가 아니다.",
        "│",
    ];
    assert_eq!(rows[..shown.len()], shown, "{s}");
    assert!(rows[shown.len()].contains("시작"), "{s}");
}

/// Enter takes the words of a card only once they were on the screen: until then it goes on to
/// those that were not. Words that need more than a row are not cut on what takes them.
#[test]
fn a_pick_takes_no_words_that_were_never_on_the_screen() {
    let words = |n: usize| -> Vec<String> { (0..n).map(|i| format!("word{i:04}")).collect() };
    for (w, rows) in [(100, 24), (80, 24)] {
        for n in [12, 60, 2000] {
            let long = words(n);
            let presses = |h: &mut Harness, arrow: KeyCode, arrows: usize, of: &str| {
                let mut seen = h.screen();
                h.sent();
                for _ in 0..arrows {
                    h.press(arrow);
                    seen += &h.screen();
                }
                let mut sent = Vec::new();
                for _ in 0..500 {
                    h.press(KeyCode::Enter);
                    sent = h.sent();
                    if !sent.is_empty() {
                        break;
                    }
                    seen += &h.screen();
                }
                for word in &long {
                    assert!(
                        seen.contains(word),
                        "{of}, {w}x{rows}, {n}: {word} not drawn"
                    );
                }
                sent
            };

            // work with a long brief: in the talk, from Work, which lists its title alone, and on
            // its own page; then what Theseus offers in an answer on that page
            for place in ["the talk", "Work", "its page", "an answer"] {
                let mut h = at_ease(w, rows);
                let talk = Talk::new(&h);
                let offer = |run: RunId, title: &str| {
                    let exec = talk.script(run, "c1");
                    let added = long.chunks(n.div_ceil(12)).map(|c| c.join(" ")).collect();
                    let orders = Orders {
                        brief: Brief {
                            said: Vec::new(),
                            added,
                        },
                        ..Orders::default()
                    };
                    let new = talk.work(title, talk.id, Some((exec, 1)));
                    let task = talk.l.create_task_with(&new, &orders).unwrap();
                    talk.end(run, serde_json::json!({ "reason": "stop" }));
                    task
                };
                let mut task = offer(talk.answer(talk.say("do it"), "I offer it."), "Sort it");
                h.tui.refresh();
                if place != "the talk" {
                    h.go(View::Deck);
                    h.down_to(" Start it ");
                }
                if ["its page", "an answer"].contains(&place) {
                    h.press(KeyCode::Enter);
                }
                if place == "an answer" {
                    let about = Some(Ref::Task(task));
                    let asked = talk.l.say(talk.id, "and the old ones?", about).unwrap();
                    task = offer(talk.answer(asked, "Those too?"), "Sort the old ones");
                    h.tui.refresh();
                    h.screen();
                }
                if place != "Work" {
                    h.press(KeyCode::Home);
                }
                let sent = presses(&mut h, KeyCode::Right, 1, place);
                assert_eq!(sent, [Sent::Decide(task, true)], "{place}");
            }

            // a question, and one with a long option, from Work and from the page of its work
            let question = format!("Shall I?\n\n{}", long.join(" "));
            let yes = format!("Yes: {}", long.join(" "));
            for (question, yes) in [(&*question, "Yes"), ("Shall I?", &*yes)] {
                for page in [false, true] {
                    let mut h = at_ease(w, rows);
                    let l = Ledger::open(&h.fx.ledger).unwrap();
                    l.set_task_status(h.fx.ids.triage, TaskStatus::Active)
                        .unwrap();
                    let p = l
                        .park(
                            h.fx.ids.asking,
                            2,
                            question,
                            None,
                            &[yes.into(), "No".into()],
                        )
                        .unwrap();
                    h.tui.refresh();
                    h.go(View::Deck);
                    h.down_to("Talk it over");
                    if page {
                        h.press(KeyCode::Enter);
                        h.press(KeyCode::Home);
                    }
                    let sent = presses(&mut h, KeyCode::Right, 1, "a question");
                    assert_eq!(sent, [Sent::Answer(p, yes.into())]);
                }
            }

            // an offer to hold a rule from now on: by itself, beside another with the same name on
            // its button, and with the words under its button, behind an empty line
            let says = format!("Hold all work to: {}", long.join(" "));
            let always = option("/always x", "Always", &says);
            let other = option("/always y", "Always", "Hold it to y");
            let noted = ActOption {
                note: format!("It ends.\n\n{}", long.join(" ")).into(),
                ..option("/never", "Never", "Hold it to nothing")
            };
            for (options, at) in [
                (vec![always.clone()], 0),
                (vec![other.clone(), always], 1),
                (vec![other, noted], 1),
            ] {
                let mut h = at_ease(w, rows);
                let talk = Talk::new(&h);
                let run = talk.answer(talk.say("always so"), "As a rule?");
                let card = talk.card(run, &options);
                talk.end(run, serde_json::json!({ "reason": "stop" }));
                h.tui.refresh();
                let sent = presses(&mut h, KeyCode::Right, at + 1, "a rule on offer");
                assert_eq!(sent, [Sent::Choose(card, Some(at))]);
            }

            // a first goal, asked about and then offered again under an answer
            for offered in [false, true] {
                let mut h = blank(w, rows);
                h.tui.paste(&long.join(" "));
                h.press(KeyCode::Enter);
                if offered {
                    h.say("what can you do?");
                    let s = h.screen();
                    assert!(n > 60 || s.contains("Or just type on."), "{s}");
                }
                let sent = presses(&mut h, KeyCode::Down, 1, "a goal");
                assert_eq!(h.first().goal.split_whitespace().count(), n, "{sent:?}");
            }
        }
    }
}

/// A plan offered in the talk, for a crew that only plans.
fn plan(talk: &Talk) -> TaskId {
    let run = talk.answer(talk.say("Survey the readers"), "I would plan it first.");
    let exec = talk.script(run, "c1");
    let new = talk.work("Plan the survey", talk.id, Some((exec, 1)));
    let orders = Orders {
        role: Some("navigator".into()),
        ..Orders::default()
    };
    let task = talk.l.create_task_with(&new, &orders).unwrap();
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    task
}

/// The name of a role means nothing to who never picked one.
#[test]
fn a_card_leaves_the_role_to_its_why() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let task = plan(&talk);
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("Plan the survey") && !s.contains("navigator"),
        "{s}"
    );
    h.say(&format!("/why {task}"));
    assert!(h.screen().contains("navigator"), "{}", h.screen());
}

/// Two buttons of one name in a row say nothing about which is which.
#[test]
fn opened_work_names_the_button_of_a_card_apart_from_its_own() {
    let mut h = at_ease(120, 50);
    let (talk, task, _) = under_way(&h);
    let _hold = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    let about = Some(Ref::Task(task));
    let asked = talk.l.say(talk.id, "is it worth it?", about).unwrap();
    let run = talk.answer(asked, "I would stop it here.");
    talk.card(
        run,
        &[option(&format!("/stop {task}"), "Stop it", "Stop the work")],
    );
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    open_row(&mut h, "Sort the notes");
    let s = h.screen();
    let row = s
        .lines()
        .find(|l| l.contains("Yes, stop it") && l.contains("Why"));
    let row = row.unwrap_or_else(|| panic!("{s}"));
    assert_eq!(row.matches("Stop it").count(), 1, "{s}");
}

/// Parts.tla `Says`, `WordsAsShown`: the promise is on the card before it counts, and what counts
/// is what the card said.
#[test]
fn the_card_of_a_plan_says_that_it_starts_what_it_plans() {
    let promise = "it plans the work, and starts what it plans";
    for (mode, says) in [
        (Mode::Ask, false),
        (Mode::Pilot, true),
        (Mode::Auto, true),
        (Mode::Yolo, false),
    ] {
        let mut h = opened(80, 50);
        h.sent.mode.set(Some(mode));
        let talk = Talk::new(&h);
        let task = plan(&talk);
        h.tui.refresh();
        let s = h.screen();
        assert_eq!(s.contains(promise), says, "{mode}:\n{s}");
        h.press(KeyCode::Right);
        h.press(KeyCode::Enter);
        let sent = h.sent.sent.borrow().clone();
        let expected = match says {
            true => Sent::StartPlans(task),
            false => Sent::Decide(task, true),
        };
        assert_eq!(sent, [expected], "{mode}");
    }
    let mut h = opened(80, 50);
    h.sent.mode.set(Some(Mode::Pilot));
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("Label them"), "I offer it.");
    talk.offer(run, "c1", "Every issue has a label");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("Start it") && !s.contains("plans"), "{s}");
}

/// Work says the same before its button, also of a plan from an earlier talk.
#[test]
fn a_plan_under_work_says_that_it_starts_what_it_plans() {
    let mut h = opened(120, 60);
    h.sent.mode.set(Some(Mode::Pilot));
    let talk = Talk::new(&h);
    let task = plan(&talk);
    talk.l.open_conversation("Talk", "world.md").unwrap();
    h.tui.refresh();
    assert!(!h.screen().contains("Plan the survey"), "{}", h.screen());
    h.go(View::Deck);
    let s = h.down_to(" Start it ");
    assert!(
        s.contains("it plans the work, and starts what it plans"),
        "{s}"
    );
    // and on its page
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("it plans the work, and starts what it plans"),
        "{s}"
    );
    h.press(KeyCode::Esc);
    h.press(KeyCode::Right);
    // the list has its title alone: its page comes first
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.sent.borrow().as_slice(), []);
    h.press(KeyCode::Enter);
    let sent = h.sent.sent.borrow().clone();
    assert_eq!(sent, [Sent::StartPlans(task)]);
}

/// Parts.tla `ToAsk`, `StartParts`: one card names every part that waits, and one pick starts
/// those and no others.
#[test]
fn one_card_names_the_parts_that_wait_and_starts_them_with_one_pick() {
    let mut h = opened(80, 60);
    h.sent.mode.set(Some(Mode::Pilot));
    let talk = Talk::new(&h);
    let work = plan(&talk);
    talk.l.start_with_plans(work).unwrap();
    let run = talk.l.create_run(&talk.run(work)).unwrap();
    let near = talk.work("Ask ten readers", work, None);
    let near = talk.l.create_task(&near).unwrap();
    let mut far = talk.work("Send the letters", work, None);
    far.serves = "world.md".into();
    let far = talk.l.create_task(&far).unwrap();
    h.tui.refresh();
    assert!(!h.screen().contains("split up"), "it still plans");
    let report = serde_json::json!({ "report": { "status": "done", "summary": "Planned." } });
    let stop = serde_json::json!({ "reason": "concluded", "call": "c", "value": report });
    talk.end(run, stop);
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("it has 2 parts: 1 in line, 1 for you to start"),
        "{s}"
    );
    assert!(
        s.contains("◇  “Plan the survey” was split up, and one part waits for you"),
        "{s}"
    );
    assert!(s.contains("• Send the letters · for another goal: "), "{s}");
    assert!(
        !s.contains("• Ask ten readers"),
        "its start covers it:\n{s}"
    );
    assert_eq!(s.matches("Stop it").count(), 1, "{s}");

    h.sent.mode.set(Some(Mode::Yolo));
    let s = h.screen();
    assert!(!s.contains("split up"), "yolo starts them by itself:\n{s}");
    // whoever wants to be asked is asked about both
    h.sent.mode.set(Some(Mode::Ask));
    let s = h.screen();
    assert!(
        s.contains("• Ask ten readers") && s.contains("Start its 2 parts"),
        "{s}"
    );
    let line = format!("/start {near} {far}");
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let sent = h.sent.sent.borrow().clone();
    assert_eq!(sent, [Sent::Submit(line.clone())]);
    // asked for in words, the same start stands on the answer's card, and there alone
    let run = talk.begin(talk.say("go on with it"));
    let card = talk.card(run, &[option(&line, "Start them", "Start the parts")]);
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("Start them") && !s.contains("split up"), "{s}");
    assert_eq!(s.matches("Stop it").count(), 1, "{s}");
    talk.l.choose_act(card, None).unwrap();
    h.tui.refresh();
    assert!(
        h.screen().contains("Start its 2 parts"),
        "not now: it waits"
    );

    talk.l.start_parts(work, &[near, far]).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(!s.contains("split up") && s.contains("Stop it"), "{s}");
    let line = "it has 2 parts: 2 in line";
    assert!(s.contains(line), "the pick is seen to count:\n{s}");
}

/// Dispatch.tla `PickedCanStart`: a part that waits for a stopped one is offered with it, named,
/// and while that is still being stopped there is no button. Work lists the stopped one.
#[test]
fn a_part_after_a_stopped_one_is_offered_from_there() {
    let mut h = opened(100, 60);
    h.sent.mode.set(Some(Mode::Pilot));
    let talk = Talk::new(&h);
    let work = plan(&talk);
    talk.l.start_with_plans(work).unwrap();
    let run = talk.l.create_run(&talk.run(work)).unwrap();
    let ask = talk.work("Ask ten readers", work, None);
    let ask = talk.l.create_task(&ask).unwrap();
    let after = Orders {
        after: vec![ask],
        ..Orders::default()
    };
    let count = talk.work("Count the answers", work, None);
    let count = talk.l.create_task_with(&count, &after).unwrap();
    let ended = |run: RunId, status: &str| {
        let report = serde_json::json!({ "report": { "status": status, "summary": "" } });
        let stop = serde_json::json!({ "reason": "concluded", "call": "c", "value": report });
        talk.end(run, stop);
    };
    ended(run, "done");
    talk.l.set_task_status(ask, TaskStatus::Active).unwrap();
    let crew = talk.l.create_run(&talk.run(ask)).unwrap();
    talk.l.stop_all(&[ask]).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("• Count the answers · after “Ask ten readers”, which is being stopped"),
        "{s}"
    );
    assert!(
        !s.contains("Start this part") && s.contains("Show its parts"),
        "{s}"
    );

    talk.end(crew, serde_json::json!({ "reason": "aborted" }));
    talk.l.set_task_status(ask, TaskStatus::Failed).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("• Ask ten readers · was stopped, starts again"),
        "{s}"
    );
    assert!(
        s.contains("• Count the answers") && !s.contains("Start this part"),
        "{s}"
    );
    h.go(View::Deck);
    let s = h.screen();
    let at = |title: &str| {
        let row = s.lines().position(|l| l.contains(title));
        row.unwrap_or_else(|| panic!("{title}\n{s}"))
    };
    let (stopped, waits) = (at("Ask ten readers"), at("Count the answers"));
    assert!(stopped < waits, "{s}");
    let row = s.lines().nth(stopped).unwrap();
    assert!(row.contains("stopped "), "{s}");
    h.go(View::Chat);
    let s = h.screen();
    assert!(s.contains("Start again from “Ask ten readers”"), "{s}");
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let sent = h.sent.sent.borrow().clone();
    assert_eq!(sent, [Sent::Submit(format!("/start {ask} {count}"))]);

    talk.l.start_parts(work, &[ask, count]).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("it has 2 parts: 2 in line"),
        "one counts once:\n{s}"
    );
}

/// Parts.tla `TriedAsSaid`: the card of a plan to be tried again says what that starts, in the
/// talk, in Work and on its page, and the pick carries it.
#[test]
fn a_plan_to_be_tried_again_says_that_it_starts_what_it_plans() {
    let promise = "it plans the work, and starts what it plans";
    for (mode, says) in [(Mode::Pilot, true), (Mode::Ask, false)] {
        let mut h = opened(100, 60);
        h.sent.mode.set(Some(mode));
        let talk = Talk::new(&h);
        let work = plan(&talk);
        *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.clone());
        talk.l.start_with_plans(work).unwrap();
        talk.l.set_task_status(work, TaskStatus::Failed).unwrap();
        h.tui.refresh();
        let s = h.screen();
        assert!(s.contains("Try again"), "{s}");
        assert_eq!(s.contains(promise), says, "{mode}:\n{s}");
        h.go(View::Deck);
        let s = h.down_to(" Try again ");
        assert_eq!(s.contains(promise), says, "{mode}:\n{s}");
        h.press(KeyCode::Enter);
        let s = h.screen();
        assert_eq!(s.contains(promise), says, "{mode}:\n{s}");
        h.press(KeyCode::Esc);
        h.go(View::Chat);
        h.press(KeyCode::Right);
        h.press(KeyCode::Enter);
        let sent = h.sent.sent.borrow().clone();
        let expected = match says {
            true => Sent::AgainPlans(work),
            false => Sent::Submit(format!("/again {work}")),
        };
        assert_eq!(sent, [expected], "{mode}");
    }
}

/// Every part is named with what it does or waits for, one choice away from the line that counts
/// them, and that line stays one line however many there are.
#[test]
fn the_parts_of_work_are_shown_by_name_with_what_each_waits_for() {
    let mut h = opened(80, 24);
    h.sent.mode.set(Some(Mode::Pilot));
    let talk = Talk::new(&h);
    let work = plan(&talk);
    talk.l.start_with_plans(work).unwrap();
    let run = talk.l.create_run(&talk.run(work)).unwrap();
    let step = talk.script(run, "split");
    let seq = std::cell::Cell::new(0);
    let part = |title: &str, serves: &str, after: &[TaskId]| {
        seq.set(seq.get() + 1);
        let mut new = talk.work(title, work, Some((step, seq.get())));
        new.serves = serves.into();
        let after = after.to_vec();
        let orders = Orders {
            after,
            ..Orders::default()
        };
        talk.l.create_task_with(&new, &orders).unwrap()
    };
    let goal = "goals/voyage-hygiene.md";
    let read = part("Read the messages", goal, &[]);
    let sort = part("Sort them by topic", goal, &[read]);
    part("Find ten readers", goal, &[]);
    part("Send the letters", "world.md", &[read, sort]);
    let state = |h: &mut Harness, title: &str| {
        h.say(&format!("/why {work}"));
        let s = h.screen();
        assert!(s.contains("Its parts"), "{s}");
        let row = s.lines().find(|l| l.contains(&format!(" {title} · ")));
        let row = row.unwrap_or_else(|| panic!("{title}\n{s}")).to_owned();
        h.press(KeyCode::Esc);
        row.trim().to_owned()
    };
    h.tui.refresh();
    let planned = "▒ Find ten readers · until the plan is complete";
    assert_eq!(state(&mut h, "Find ten readers"), planned);

    let done =
        serde_json::json!({ "outcome": "done", "completion": { "return": 1 }, "console": [] });
    let ended = theseus_ledger::Status::Done;
    talk.l.finish(step, ended, &done).unwrap();
    let report = serde_json::json!({ "report": { "status": "done", "summary": "Planned." } });
    let stop = serde_json::json!({ "reason": "concluded", "call": "c", "value": report });
    talk.end(run, stop);
    talk.l.set_task_status(read, TaskStatus::Active).unwrap();
    talk.l.create_run(&talk.run(read)).unwrap();
    let _hold = Hold::take(&h.fx.ledger, &read).unwrap().unwrap();
    h.tui.refresh();
    for (title, row) in [
        ("Read the messages", "█ Read the messages · working"),
        (
            "Sort them by topic",
            "▒ Sort them by topic · after “Read the messages”",
        ),
        (
            "Find ten readers",
            "▒ Find ten readers · until a crew is free",
        ),
        (
            "Send the letters",
            "▒ Send the letters · for you to start, after “Read the messages” and 1",
        ),
    ] {
        assert_eq!(state(&mut h, title), row);
    }

    // from the talk, by hand: the choice stands on the card
    h.go(View::Chat);
    let s = h.screen();
    assert!(s.contains("Show its parts"), "{s}");
    h.press(KeyCode::Right);
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let s = h.screen();
    for (title, waits) in [
        ("Sort them by topic", "after “Read the messages”"),
        ("Find ten readers", "until a crew is free"),
    ] {
        let row = s.lines().find(|l| l.contains(&format!("▸ Part  {title}")));
        assert!(row.is_some_and(|r| r.contains(waits)), "{title}:\n{s}");
    }
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("Show its parts"), "back in the talk");
    // and in Work, under the work they are part of
    h.go(View::Deck);
    let s = h.screen();
    let row = s.lines().find(|l| l.contains("▒ Find ten readers"));
    assert!(
        row.is_some_and(|r| r.contains("until a crew is free")),
        "{s}"
    );

    // many: the card names each one its button starts, and still leaves room
    h.sent.mode.set(Some(Mode::Ask));
    for n in 1..=20 {
        part(&format!("Letter {n}"), goal, &[]);
    }
    h.tui.refresh();
    h.go(View::Chat);
    let s = h.screen();
    assert!(s.contains("Start its 23 parts"), "{s}");
    let told = s.split_whitespace().collect::<Vec<_>>().join(" ");
    for n in 4..=20 {
        assert!(told.contains(&format!("Letter {n}")), "{n}:\n{s}");
    }
    h.press(KeyCode::PageUp);
    let s = h.screen();
    assert!(s.contains("was split up, and 23 parts wait for you"), "{s}");
}

/// Two buttons with one word on them, as older records hold them, say what each of them does.
#[test]
fn two_buttons_never_read_the_same() {
    let mut h = opened(80, 50);
    let talk = Talk::new(&h);
    let run = talk.begin(talk.say("start both"));
    let options = [
        option("/start task/8", "Start it", "Start “Count the pears”"),
        option("/start task/9", "Start it", "Start “Weigh them”"),
        option("/stop all", "Stop all", "Stop all work"),
    ];
    let card = talk.card(run, &options);
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(!s.contains("Start it"), "{s}");
    assert!(
        s.contains("Stop all work"),
        "the others keep their word: {s}"
    );
    for button in [" Start “Count the pears” ", " Start “Weigh them” "] {
        assert_eq!(s.matches(button).count(), 1, "{button}:\n{s}");
    }
    h.press(KeyCode::Right);
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let sent = h.sent.sent.borrow().clone();
    assert_eq!(sent, [Sent::Choose(card, Some(1))]);
}

/// Asked for in a talk, the models open as if `/models` had been typed.
#[test]
fn models_open_at_once_when_they_are_asked_for() {
    let mut h = opened(100, 50);
    let talk = Talk::new(&h);
    let run = talk.begin(talk.say("can u use gpt instead"));
    h.tui.refresh();
    let look = ActOption {
        look: true,
        keeps: None,
        tells: None,
        ..option("/models", "Open it", "Connect a model")
    };
    talk.card(run, &[look]);
    talk.turn(run, "Pick one here.");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("Models"), "{s}");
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
    assert!(s.contains("│  serves Repo hygiene"), "{s}");
    // a stray Enter starts nothing
    h.press(KeyCode::Enter);
    assert!(h.sent.sent.borrow().is_empty());
    // the arrows begin at the card the answer put up, though a question is nearer the box
    // not yet: written down, and it can still be started
    h.press(KeyCode::Right);
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("you said not yet"), "{s}");
    assert!(!s.contains("Not yet"), "said once is enough:\n{s}");
    h.press(KeyCode::Left);
    assert!(h.screen().contains("Enter do it"));
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Decide(task, false), Sent::Decide(task, true)]
    );
    let s = h.screen();
    // nobody works on it yet, so nothing says somebody does
    assert!(s.contains("setting out") && !s.contains("at work"), "{s}");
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
    assert!(s.contains("↳ Every open issue has a label · done"), "{s}");
    assert!(s.contains("│  12 labelled"), "{s}");
}

/// A pick is for the Enter that follows it. What was picked and then typed over is picked no
/// more, wherever the words went: to Theseus, onto a card, to a command.
#[test]
fn after_a_message_is_sent_nothing_is_picked_and_a_stray_enter_starts_nothing() {
    for (words, waits) in [
        ("what does it touch?", true),
        ("Lovely weather", false),
        ("Lovely weather", true),
        ("/dream", false),
        ("/nonsense", false),
    ] {
        for from in [View::Chat, View::Log] {
            let mut h = if waits { opened } else { at_ease }(120, 50);
            let talk = Talk::new(&h);
            let run = talk.answer(talk.say("What needs work?"), "The issues pile up.");
            talk.offer(run, "c1", "Every open issue has a label");
            talk.end(run, serde_json::json!({ "reason": "stop" }));
            h.tui.refresh();
            h.press(KeyCode::Right);
            let s = h.screen();
            assert!(s.contains("Enter do it"), "it is picked:\n{s}");
            h.go(from);
            h.keys(words);
            h.press(KeyCode::Enter);
            if h.screen().contains("Enter again runs") {
                h.press(KeyCode::Enter);
            }
            h.go(View::Chat);
            let s = h.screen();
            assert!(!s.contains("Enter do it"), "{words:?} from {from:?}:\n{s}");
            let before = h.sent.sent.borrow().clone();
            h.press(KeyCode::Enter);
            assert_eq!(*h.sent.sent.borrow(), before, "{words:?} from {from:?}");
            assert!(!before.iter().any(|s| matches!(s, Sent::Decide(..))));
        }
    }
}

#[test]
fn a_question_at_the_first_goals_card_leaves_nothing_picked_there_either() {
    let mut h = Harness::at_card(120, 44);
    h.press(KeyCode::Right);
    h.keys("what is a principle?");
    h.press(KeyCode::Enter);
    let before = h.first().stage;
    h.press(KeyCode::Enter);
    assert_eq!(h.first().stage, before, "{}", h.screen());
    assert!(h.screen().contains("pick with ↑ ↓ first"), "{}", h.screen());
}

/// Why finished work was done is a choice under it, and never where the arrows begin while
/// something waits.
#[test]
fn a_result_offers_why_and_what_waits_still_comes_first() {
    let mut h = at_ease(120, 50);
    let (talk, task, crew) = under_way(&h);
    let report = serde_json::json!({ "status": "done", "summary": "in order" });
    talk.end(
        crew,
        serde_json::json!({ "reason": "concluded", "call": "c", "value": { "report": report } }),
    );
    talk.l.set_task_status(task, TaskStatus::Done).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("│   Why "), "{s}");
    assert!(!s.contains("/why"), "no command to copy:\n{s}");
    h.press(KeyCode::Right);
    assert!(h.screen().contains("Enter read it"), "{}", h.screen());
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("The work is done: in order"), "{s}");
    assert!(h.sent.sent.borrow().is_empty(), "it only shows");
    h.press(KeyCode::Esc);
    assert_eq!(h.tui.view(), View::Chat);

    let run = talk.answer(talk.say("And the pears"), "I can.");
    let pears = talk.offer(run, "c2", "Count the pears");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.sent.borrow().as_slice(), [Sent::Decide(pears, true)]);
}

/// The logbook keeps what the engine wrote; History says it to the user, with the ids beside it.
#[test]
fn history_tells_a_decided_change_as_the_users_own() {
    let mut h = with_proposals(140, 70);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    let id = ProposalId(1);
    let write = |seq: u32, signer: &str, text: &str| {
        l.append_log(&NewLogEntry {
            execution: h.fx.ids.dream,
            seq,
            watch: "day".into(),
            kind: "decision".into(),
            text: text.into(),
            template: None,
            cites: vec![Ref::Proposal(id)],
            signer: signer.into(),
            dream: false,
            corrects: None,
        })
        .unwrap()
    };
    let world = "It is in the World: commit 0123456789.";
    let stored = format!("The sovereign approved {id}, to update goals/a.md. {world}");
    let entry = write(90, "operator", &stored);
    let no = format!("The sovereign rejected {id}, to update goals/b.md: too long");
    write(91, "operator", &no);
    let goal = format!("The sovereign set a goal: goals/c.md. {world}");
    write(92, "operator", &goal);
    // a crew's own words are left alone
    let crew = format!("The sovereign approved {id}, to update goals/d.md");
    write(93, "scout", &crew);
    h.tui.refresh();
    h.keys(&format!("/why {entry}"));
    h.press(KeyCode::Enter);
    h.press(KeyCode::Esc);
    let s = h.screen();
    for told in [
        "You agreed to change goals/a.md. It is in the World.",
        "You said no to changing goals/b.md: too long",
        "You set a goal: goals/c.md. It is in the World.",
        crew.as_str(),
    ] {
        assert!(s.contains(told), "{told}:\n{s}");
    }
    assert!(!s.contains("commit 0123"), "{s}");
    assert!(s.contains("— you") && s.contains("— scout"), "{s}");
    assert_eq!(l.log_entry(entry).unwrap().unwrap().text, stored);
}

/// Nothing writes the end of work in the logbook; the ledger knows it, and History tells it.
#[test]
fn history_tells_what_work_ended_and_how() {
    let mut h = at_ease(100, 50);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("Four things"), "I can do them.");
    let report = |status: &str, summary: &str| {
        let report = serde_json::json!({ "status": status, "summary": summary });
        serde_json::json!({ "reason": "finish", "value": { "report": report } })
    };
    let work = [
        (
            TaskStatus::Done,
            "답장 두 통",
            "Two replies are in `replies/`,\n**not sent**.",
        ),
        (TaskStatus::Partial, "The notice", "It has no date yet."),
        (TaskStatus::Failed, "The sign", "No printer answers."),
    ];
    for (i, (status, title, said)) in work.iter().enumerate() {
        let task = talk.offer(run, &format!("c{i}"), title);
        talk.l.decide_offer(task, true).unwrap();
        let crew = talk.l.create_run(&talk.run(task)).unwrap();
        talk.end(crew, report(status.as_str(), said));
        talk.l.set_task_status(task, *status).unwrap();
    }
    let stopped = talk.offer(run, "c8", "The flyer");
    talk.l.decide_offer(stopped, true).unwrap();
    talk.l.stop_task(stopped).unwrap();
    talk.l.set_task_status(stopped, TaskStatus::Failed).unwrap();
    let waits = talk.offer(run, "c9", "Not begun");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    h.go(View::Log);
    let s = h.screen();
    let mut last = 0;
    for (told, said) in [
        (
            "Finished “답장 두 통”",
            "Two replies are in replies/, not sent.",
        ),
        ("Finished in part: “The notice”", "It has no date yet."),
        ("Could not finish “The sign”", "No printer answers."),
        ("You stopped “The flyer”", "What it did until then stays"),
    ] {
        let row = row_of(&s, told);
        assert!(row > last, "{told}:\n{s}");
        assert_eq!(row_of(&s, said), row + 1, "{said}:\n{s}");
        last = row;
    }
    assert!(!s.contains("Not begun"), "{waits}\n{s}");
    // the cursor goes over them as over the rest, and Enter opens the work
    to_row(&mut h, "You stopped “The flyer”");
    let s = h.screen();
    assert!(s.contains("Enter open"), "{s}");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("Esc back") && s.contains("  The flyer"), "{s}");
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("You stopped “The flyer”"));
    h.ctrl('e');
    assert!(
        h.screen().contains("this is work that ended"),
        "{}",
        h.screen()
    );
}

/// A page asked for in the talk is the talk's: another view is not found covered by it.
#[test]
fn a_page_of_the_talk_does_not_cover_the_view_it_lay_on() {
    let mut h = at_ease(100, 40);
    let (talk, task, crew) = under_way(&h);
    let report = serde_json::json!({ "status": "done", "summary": "It is in `notes.md`." });
    talk.end(
        crew,
        serde_json::json!({ "reason": "finish", "value": { "report": report } }),
    );
    talk.l.set_task_status(task, TaskStatus::Done).unwrap();
    h.tui.refresh();
    h.say(&format!("/why {task}"));
    let s = h.screen();
    assert!(s.contains("Why · "), "{s}");
    assert!(s.contains("The work is done: It is in notes.md."), "{s}");
    let on = h.tui.view();
    assert_ne!(on, View::Chat);
    h.go(View::Log);
    h.go(on);
    assert!(!h.screen().contains("Why · "), "{}", h.screen());
    // one opened on the view itself stays there
    h.go(View::Log);
    h.press(KeyCode::End);
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Esc back"), "{}", h.screen());
    h.go(View::Chat);
    h.go(View::Log);
    assert!(h.screen().contains("Esc back"), "{}", h.screen());
}

#[test]
fn the_box_says_what_it_thinks_with_in_plain_words() {
    let of = |deep: &str, fast: &str| {
        let mut r = roster();
        r.blocked = None;
        for (a, model) in r.aliases.iter_mut().zip([deep, fast]) {
            a.model = Some(model.into());
            a.trouble = None;
        }
        r
    };
    let says = |w: u16, r: Roster| knows(w, 24, r).screen();
    let s = says(80, of("gone/voice", "gone/voice"));
    assert!(
        s.contains(" thinks with voice ") && !s.contains("deep"),
        "{s}"
    );
    let s = says(120, of("gone/voice", "gone/swift"));
    assert!(
        s.contains("thinks with voice · swift for short jobs"),
        "{s}"
    );
    // no room for both: what answers comes first
    let s = says(40, of("gone/voice", "gone/swift"));
    assert!(
        s.contains("thinks with voice") && !s.contains("swift"),
        "{s}"
    );
}

#[test]
fn a_refused_call_is_not_told_as_done() {
    let mut h = at_ease(120, 50);
    let (talk, task, _) = under_way(&h);
    let step = talk.l.resumable().unwrap().pop().unwrap();
    let call = |seq, name: &str, result: serde_json::Value| {
        let key = theseus_ledger::CallKey {
            name: name.into(),
            args_hash: "0".into(),
        };
        let grade = theseus_ledger::Grade::Once;
        talk.l.commit_intent(step, seq, &key, grade).unwrap();
        talk.l.commit_done(step, seq, &result).unwrap();
    };
    let err = |name: &str| serde_json::json!({ "err": { "name": name, "message": "no" } });
    call(1, "sh", err("NotGranted"));
    call(2, "fs.edit", err("Denied"));
    call(3, "fs.write", err("Error"));
    let why = |h: &mut Harness| {
        h.say(&format!("/why {task}"));
        let s = h.screen();
        h.press(KeyCode::Esc);
        s
    };
    let s = why(&mut h);
    let did = s.contains("ran a command") || s.contains("wrote to a file");
    assert!(!did, "{s}");
    let kept = "It tried to write to a file and to run a command, and was refused";
    assert!(s.contains(kept), "{s}");
    // one that ran and failed did run
    call(4, "sh", err("Error"));
    call(5, "fs.write", serde_json::json!({ "ok": null }));
    let s = why(&mut h);
    let did = "It wrote to a file once and ran a command";
    assert!(s.contains(did), "{s}");
}

#[test]
fn a_name_keeps_its_underscores() {
    let mut h = at_ease(120, 50);
    let talk = Talk::new(&h);
    let words =
        "Changed tidy/__main__.py, __init__.py and a/_b_/c. __This stands out__, _so does this_.";
    let run = talk.answer(talk.say("What changed?"), words);
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    let shown = "Changed tidy/__main__.py, __init__.py and a/_b_/c. This stands out, so does this.";
    assert!(s.contains(shown), "{s}");
}

/// The mode is beside the box on every view, by name and in its own colour; Shift+Tab goes round
/// them; in yolo the whole box takes the colour, but not while it takes the user's own decision.
#[test]
fn the_mode_is_always_beside_the_box_and_shift_tab_goes_round() {
    for (w, ht) in [(40, 12), (80, 24), (120, 40)] {
        let mut h = opened(w, ht);
        h.sent.mode.set(Some(Mode::Ask));
        let mut colours = Vec::new();
        for name in ["ask", "pilot", "auto", "yolo"] {
            for n in 1..=5 {
                h.press(KeyCode::F(n));
                let buf = h.draw();
                let s = text(&buf);
                assert!(s.contains(&format!("┗━ {name} ")), "{w}×{ht} F{n}:\n{s}");
                let (x, y) = cell_of(&buf, &format!("┗━ {name} "));
                // pilot is plain ink, as the frame is
                if name != "pilot" {
                    let framed = buf[(x, y)].fg == buf[(x + 3, y)].fg;
                    assert_eq!(framed, name == "yolo", "{name}:\n{s}");
                }
                if n == 1 {
                    colours.push(buf[(x + 3, y)].fg);
                }
            }
            h.press(KeyCode::BackTab);
            if name == "auto" {
                assert_eq!(h.sent.mode.get(), Some(Mode::Auto), "yolo is asked about");
                h.press(KeyCode::Right);
                h.press(KeyCode::Enter);
            }
        }
        assert_eq!(h.sent.mode.get(), Some(Mode::Ask), "round again");
        assert!(!colours.contains(&RED));
        colours.dedup();
        assert_eq!(colours.len(), 4);
    }

    let mut h = harness(120, 40);
    h.sent.mode.set(Some(Mode::Auto));
    h.press(KeyCode::BackTab);
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("yolo by Shift+Tab · /autonomy explains"), "{s}");
}

/// The shield is named beside the mode while it is up, and nothing speaks of it while it is not.
#[test]
fn the_shield_is_beside_the_mode_while_it_is_up() {
    for (w, ht) in [(40, 12), (80, 24), (120, 40)] {
        let mut h = opened(w, ht);
        h.sent.mode.set(Some(Mode::Pilot));
        assert!(!h.screen().contains("shield"));
        for up in [true, false] {
            h.sent.shield.set(up);
            h.tui.refresh_if_due();
            let s = h.screen();
            assert_eq!(s.contains("┗━ pilot · shield "), up, "{w}×{ht}:\n{s}");
        }
    }
}

/// The words of the engine's own card.
fn yolo_card() -> ActOption {
    let says = "Start all work without asking you, 8 crews at a time, until you pick another mode";
    let note = "All the work that is ready and offered begins at once, 21 pieces, and what they plan \
                goes on by itself. Questions and changes to the World still wait for you.";
    ActOption {
        name: "autonomy.yolo".into(),
        line: "/autonomy yolo".into(),
        button: "Switch to yolo".into(),
        says: says.into(),
        note: note.into(),
        look: false,
        keeps: None,
        tells: None,
    }
}

/// A bridge in auto, one Shift+Tab before yolo.
fn before_yolo(w: u16, ht: u16) -> Harness {
    let h = opened(w, ht);
    h.sent.mode.set(Some(Mode::Auto));
    *h.sent.yolo.borrow_mut() = Some(yolo_card());
    h
}

/// The words of a screen, without the frame around them and where its rows end.
fn flowed(s: &str) -> String {
    let words = s.split(|c: char| c.is_whitespace() || "│┃".contains(c));
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    words.join(" ")
}

#[test]
fn shift_tab_asks_before_yolo_on_every_view_and_only_a_pick_enters_it() {
    let card = yolo_card();
    for (w, ht) in [(40, 14), (60, 20), (80, 24), (100, 30), (200, 60)] {
        for n in 1..=5 {
            let mut h = before_yolo(w, ht);
            h.press(KeyCode::F(n));
            h.press(KeyCode::BackTab);
            let s = h.screen();
            let at = format!("{w}×{ht} F{n}:\n{s}");
            assert_eq!(h.sent.mode.get(), Some(Mode::Auto), "{at}");
            assert!(s.contains("┗━ auto "), "{at}");
            assert!(flowed(&s).contains(card.says.en()), "{at}");
            assert!(
                s.contains("Switch to yolo") && s.contains("Not now"),
                "{at}"
            );
            if ht >= 20 {
                assert!(flowed(&s).contains(card.note.en()), "{at}");
            }
            // nothing is lit yet, so Enter picks nothing
            h.press(KeyCode::Enter);
            assert_eq!(h.sent.mode.get(), Some(Mode::Auto));
            assert!(h.screen().contains("pick with ← → first"));
            h.press(KeyCode::Right);
            let buf = h.draw();
            let (x, y) = cell_of(&buf, "Switch to yolo");
            assert_eq!(buf[(x, y)].bg, INK, "{}", text(&buf));
            h.press(KeyCode::Enter);
            assert_eq!(h.sent.mode.get(), Some(Mode::Yolo), "{at}");
            let s = h.screen();
            assert!(!s.contains("Not now"), "the question is gone:\n{s}");
            assert_eq!(h.sent.sent.borrow().len(), 0, "nothing was said");
        }
    }
}

#[test]
fn whatever_else_is_pressed_never_enters_yolo_and_keeps_the_draft() {
    for draft in ["", "my long draft"] {
        let asked = || {
            let mut h = before_yolo(100, 30);
            h.keys(draft);
            h.press(KeyCode::BackTab);
            assert!(h.screen().contains("Switch to yolo"));
            h
        };
        let kept = |h: &mut Harness, mode: Mode| {
            let s = h.screen();
            assert_eq!(h.sent.mode.get(), Some(mode), "{s}");
            assert!(!s.contains("Switch to yolo"), "{s}");
            assert!(s.contains(draft), "{s}");
            assert_eq!(h.sent.sent.borrow().len(), 0);
        };
        // Esc closes the question, and only that
        let mut h = asked();
        h.press(KeyCode::Esc);
        kept(&mut h, Mode::Auto);
        // "Not now"
        let mut h = asked();
        h.press(KeyCode::Right);
        h.press(KeyCode::Right);
        h.press(KeyCode::Enter);
        kept(&mut h, Mode::Auto);
        // Shift+Tab goes on, whatever is lit
        for lit in [None, Some(KeyCode::Right), Some(KeyCode::Left)] {
            let mut h = asked();
            lit.into_iter().for_each(|k| h.press(k));
            h.press(KeyCode::BackTab);
            kept(&mut h, Mode::Ask);
            // and round again, any number of times
            for mode in [Mode::Pilot, Mode::Auto, Mode::Auto, Mode::Ask] {
                h.press(KeyCode::BackTab);
                assert_eq!(h.sent.mode.get(), Some(mode));
            }
        }
        // it is asked each time, also of who said yes before
        let mut h = asked();
        h.press(KeyCode::Right);
        h.press(KeyCode::Enter);
        kept(&mut h, Mode::Yolo);
        for _ in 0..3 {
            h.press(KeyCode::BackTab);
        }
        assert_eq!(h.sent.mode.get(), Some(Mode::Auto));
        h.press(KeyCode::BackTab);
        assert_eq!(h.sent.mode.get(), Some(Mode::Auto));
        assert!(h.screen().contains("Switch to yolo"));
    }
}

#[test]
fn the_question_before_yolo_gives_way_to_who_types_and_a_yes_brings_it_back() {
    // a letter, and what is pasted
    let mut h = at_ease(100, 30);
    h.sent.mode.set(Some(Mode::Auto));
    h.press(KeyCode::BackTab);
    h.press(KeyCode::Right);
    h.keys("n");
    let s = h.screen();
    assert!(!s.contains("Switch to yolo") && s.contains("┃ › n"), "{s}");
    h.keys("ext, the tests");
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.mode.get(), Some(Mode::Auto));
    let sent = h.sent.sent.borrow().clone();
    assert_eq!(sent, [Sent::Submit("next, the tests".into())]);

    let mut h = before_yolo(100, 30);
    h.press(KeyCode::BackTab);
    h.tui.paste("from elsewhere");
    let s = h.screen();
    assert!(
        !s.contains("Switch to yolo") && s.contains("from elsewhere"),
        "{s}"
    );

    // "yes" is an answer to it, and it is picked like any other: with Enter, once it was seen
    let mut h = before_yolo(100, 30);
    h.press(KeyCode::BackTab);
    h.keys("yes");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("Enter picks “Switch to yolo”"), "{s}");
    assert_eq!(h.sent.mode.get(), Some(Mode::Auto));
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.mode.get(),
        Some(Mode::Auto),
        "a double Enter is no pick"
    );
    h.glance();
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.mode.get(), Some(Mode::Yolo));
    assert_eq!(h.sent.sent.borrow().len(), 0, "the yes went nowhere else");

    // a draft that was there before the question answers nothing
    let mut h = before_yolo(100, 30);
    h.keys("ye");
    h.press(KeyCode::BackTab);
    h.keys("s");
    h.press(KeyCode::Enter);
    h.glance();
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.mode.get(), Some(Mode::Auto));
}

#[test]
fn who_names_yolo_is_not_asked_again() {
    let mut h = before_yolo(100, 30);
    h.keys("/autonomy yolo");
    h.press(KeyCode::Enter);
    let sent = h.sent.sent.borrow().clone();
    assert_eq!(sent, [Sent::Submit("/autonomy yolo".into())]);
    assert!(!h.screen().contains("Not now"));
}

#[test]
fn the_question_before_yolo_goes_when_the_mode_changes_elsewhere() {
    for mode in Mode::ALL.into_iter().filter(|m| *m != Mode::Auto) {
        let mut h = before_yolo(100, 30);
        h.press(KeyCode::BackTab);
        h.press(KeyCode::Right);
        h.sent.mode.set(Some(mode));
        h.press(KeyCode::Enter);
        assert_eq!(h.sent.mode.get(), Some(mode));
        assert!(!h.screen().contains("Not now"));
    }
}

#[test]
fn a_window_without_room_for_the_question_enters_no_yolo() {
    let mut h = before_yolo(100, 30);
    h.press(KeyCode::BackTab);
    h.press(KeyCode::Right);
    // the buttons may be there, but not all of what they do
    for (w, ht) in [(39, 30), (100, 11)] {
        h.term.backend_mut().resize(w, ht);
        h.press(KeyCode::Enter);
        assert_eq!(h.sent.mode.get(), Some(Mode::Auto), "{w}×{ht}");
    }
    h.term.backend_mut().resize(100, 30);
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.mode.get(), Some(Mode::Yolo));

    // a draft of many lines takes no row from it
    let mut h = before_yolo(40, 12);
    h.tui.paste(&["a line of it"; 30].join("\n"));
    h.press(KeyCode::BackTab);
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let s = h.screen();
    match h.sent.mode.get() {
        Some(Mode::Yolo) => {}
        _ => assert!(s.contains("no room to show this whole"), "{s}"),
    }
}

#[test]
fn what_yolo_started_says_so_in_its_why_chain() {
    let at = "2026-12-25T10:30:00.000Z";
    let mut h = opened(120, 50);
    h.sent.mode.set(Some(Mode::Yolo));
    let talk = Talk::new(&h);
    let order = talk.sets_yolo(at);
    let run = talk.answer(talk.say("What needs work?"), "The issues.");
    talk.l.record_answerer(run, Some("this bridge")).unwrap();
    let task = talk.offer(run, "c1", "Every open issue has a label");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    talk.l.start_by_order(task, order).unwrap();
    h.tui.refresh();
    let s = h.screen();
    let row = started_row(&s, "Every open issue has a label", "setting out");
    assert!(row.is_some() && !s.contains("started by yolo"), "{s}");
    assert!(!s.contains("Start it"), "{s}");
    h.keys(&format!("/why {task}"));
    h.press(KeyCode::Enter);
    let s = h.screen();
    // the story first, then the record of the order
    let told = "Theseus started it, as you had told it to do without asking";
    assert!(s.contains(told), "{s}");
    assert!(!s.contains("You started it"), "{s}");
    assert!(
        s.contains(&format!("you set yolo at {} with Shift+Tab", clock(at))),
        "{s}"
    );
    assert!(s.contains(&format!("({order})")), "{s}");
}

#[test]
fn why_a_command_was_refused_is_not_covered_by_the_list() {
    let mut h = opened(120, 50);
    h.keys("/why ");
    assert!(h.screen().contains("Show the reason behind something"));
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("✗  /why <exec/N"), "{s}");
    assert!(!s.contains("Show the reason behind something"), "{s}");
    // the line is still there to mend, and the list is back once it changes
    h.press(KeyCode::Backspace);
    assert!(h.screen().contains("Show the reason behind something"));
}

/// Work offered and started here, its crew's first script under way in the ledger.
fn under_way(h: &Harness) -> (Talk, TaskId, RunId) {
    let talk = Talk::new(h);
    let run = talk.answer(talk.say("Sort my notes"), "I can sort them.");
    let task = talk.offer(run, "c1", "Sort the notes");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    talk.l.decide_offer(task, true).unwrap();
    let crew = talk.l.create_run(&talk.run(task)).unwrap();
    talk.script(crew, "s1");
    (talk, task, crew)
}

/// A talk of twelve questions and answers, and further up work that was offered.
fn long_talk(h: &Harness) -> (Talk, TaskId) {
    let talk = Talk::new(h);
    let end = |run| talk.end(run, serde_json::json!({ "reason": "stop" }));
    let run = talk.answer(talk.say("Sort my notes"), "I can sort them.");
    let task = talk.offer(run, "c1", "Sort the notes");
    end(run);
    for n in 1..=12 {
        end(talk.answer(talk.say(&format!("Question {n}")), &format!("Answer {n}.")));
    }
    (talk, task)
}

/// What of the talk is on the screen.
fn talk_rows(h: &mut Harness) -> Vec<String> {
    let s = h.screen();
    let rows = s.lines().skip_while(|l| !l.contains("───")).skip(1);
    let rows = rows.take_while(|l| !l.contains("↓ ") && !l.contains("Talk to Theseus"));
    rows.map(|l| l.trim_end().to_owned()).collect()
}

#[test]
fn whoever_reads_further_up_keeps_their_place_when_a_card_above_it_changes() {
    let mut h = at_ease(100, 24);
    let (talk, task) = long_talk(&h);
    h.tui.refresh();
    h.screen();
    h.press(KeyCode::PageUp);
    let before = talk_rows(&mut h);
    assert!(
        before.iter().any(|r| r.contains("Question 7")),
        "{before:#?}"
    );
    // at work, its card has a row more or less than before
    talk.l.decide_offer(task, true).unwrap();
    talk.l.create_run(&talk.run(task)).unwrap();
    let _hold = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    h.tui.refresh();
    // the line above the box takes the last row
    let now = talk_rows(&mut h);
    assert_eq!(now, before[..before.len() - 1]);
    // the keys go on from there
    h.press(KeyCode::Up);
    assert_eq!(talk_rows(&mut h)[1..], now[..now.len() - 1]);
    // whoever follows the newest still does
    h.press(KeyCode::End);
    assert!(talk_rows(&mut h).iter().any(|r| r.contains("Answer 12.")));
}

#[test]
fn work_shows_as_under_way_only_while_somebody_does_it() {
    let mut h = at_ease(120, 50);
    let (talk, task, crew) = under_way(&h);
    let hold = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("█  Sort the notes · Thinking"), "{s}");
    assert!(started_row(&s, "Sort the notes", "<1 min").is_some(), "{s}");
    talk.l.stop_task(task).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("█  Sort the notes · stopping…"), "{s}");
    assert!(!s.contains("working"), "{s}");
    drop(hold);
    talk.end(crew, serde_json::json!({ "reason": "aborted" }));
    talk.l.set_task_status(task, TaskStatus::Failed).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("↳ Sort the notes · stopped"), "{s}");
    assert!(
        s.contains("Start it again") && s.contains("Talk it over"),
        "{s}"
    );
    h.keys(&format!("/why {task}"));
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("You stopped it · "),
        "the stop is on record: {s}"
    );
    assert!(s.contains("Task Sort the notes · stopped · "), "{s}");
    h.press(KeyCode::Esc);
    h.go(View::Chat);
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let sent = h.sent.sent.borrow().clone();
    assert_eq!(sent, [Sent::Submit(format!("/again {task}"))]);
}

/// The bridge goes on with what was cut off; what could not go on says why and waits for a word.
#[test]
fn cut_off_work_that_cannot_go_on_waits_for_continue() {
    let mut h = at_ease(120, 50);
    let (_talk, task, _) = under_way(&h);
    let why = "it was cut off and cannot go on yet: no model is connected";
    h.sent.no_crew.borrow_mut().insert(task, why.into());
    // opened anew: the crew died with the bridge before this one
    let mut opts = TuiOptions::new(&h.fx.ledger, &h.fx.world, Box::new(h.sent.clone()));
    opts.motion = true;
    opts.splash = false;
    opts.color = Some(ColorMode::TrueColor);
    h.tui = Tui::new(opts).unwrap();
    let s = h.screen();
    assert!(!s.contains("Continue"), "it is given its moment:\n{s}");
    std::thread::sleep(Duration::from_millis(1100));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains(why) && s.contains("Continue"), "{s}");
    assert!(!s.contains("running") && !s.contains("at work"), "{s}");
    assert!(!h.tui.animating(), "nothing moves where nothing works");
    // a stray Enter takes nothing up
    h.press(KeyCode::Enter);
    assert!(h.sent.sent.borrow().is_empty());
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let sent = h.sent.sent.borrow().clone();
    assert_eq!(sent, [Sent::Submit(format!("/resume {task}"))]);
    h.go(View::Deck);
    let s = h.screen();
    assert!(s.contains("cut off") && !s.contains("1 working"), "{s}");
}

/// Work that was started is a name over its answer, and Enter there opens its page, where it is
/// stopped.
#[test]
fn work_under_way_is_a_name_that_leads_to_its_page() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("What needs work?"), "Two things.");
    let first = talk.offer(run, "c1", "Label the issues");
    let second = talk.offer(run, "c2", "Close the stale ones");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    talk.l.decide_offer(first, true).unwrap();
    talk.l.create_run(&talk.run(first)).unwrap();
    let _one = Hold::take(&h.fx.ledger, &first).unwrap().unwrap();
    h.tui.refresh();
    let s = h.screen();
    let line = started_row(&s, "Label the issues", "<1 min").unwrap();
    assert_eq!(line + 1, row_of(&s, "│  Two things."), "{s}");
    assert!(line < row_of(&s, "◇  Close the stale ones"), "{s}");
    assert!(!s.contains("Stop it") && s.contains("Start it"), "{s}");
    assert!(s.contains("←→ choose"), "{s}");
    // the first choice is one that waits, though the line stands higher up
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    assert_eq!(h.sent(), [Sent::Decide(second, true)]);
    talk.l.create_run(&talk.run(second)).unwrap();
    let _two = Hold::take(&h.fx.ledger, &second).unwrap().unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(
        started_row(&s, "Close the stale ones", "<1 min").is_some(),
        "{s}"
    );
    assert!(!s.contains("Start it"), "{s}");

    // to the choice that stands highest
    for _ in 0..12 {
        h.press(KeyCode::Left);
    }
    assert!(h.screen().contains("Enter open"), "{}", h.screen());
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert_eq!(h.tui.view(), View::Deck);
    assert!(s.contains("Stop it") && s.contains(" Why "), "{s}");
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    assert_eq!(h.sent(), [Sent::Submit(format!("/stop {first}"))]);
    talk.l.stop_task(first).unwrap();
    h.tui.refresh();
    h.press(KeyCode::Esc);
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert_eq!(h.tui.view(), View::Chat, "{s}");
    assert!(
        started_row(&s, "Label the issues", "stopping…").is_some(),
        "{s}"
    );
    assert!(
        started_row(&s, "Close the stale ones", "<1 min").is_some(),
        "{s}"
    );
}

/// The line of work that asks says where, and that of work that ended where its result is. What
/// was cut off keeps its card, for somebody has to go on with it.
#[test]
fn the_line_of_started_work_says_how_it_stands() {
    let mut h = at_ease(100, 40);
    let (talk, task, crew) = under_way(&h);
    let long = "Bring the notes on every recipe into one layout that a person can follow at the \
        stove without a pencil in hand";
    let run = talk.answer(talk.say("And the recipes"), "They need one layout.");
    let wide = talk.offer(run, "c9", long);
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    talk.l.decide_offer(wide, true).unwrap();
    h.tui.refresh();
    let s = h.screen();
    let line = s.lines().find(|l| l.contains("↳ Bring the notes")).unwrap();
    assert!(line.trim_end().ends_with("… · setting out"), "{line}");
    std::thread::sleep(Duration::from_millis(1100));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("│   Continue    Stop it"), "cut off:\n{s}");

    let hold = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    let step = talk.script(crew, "s2");
    let options = ["By date".to_owned(), "By name".to_owned()];
    let id = talk
        .l
        .park(step, 1, "By date or by name?", None, &options)
        .unwrap();
    h.tui.refresh();
    let s = h.screen();
    let line = started_row(&s, "Sort the notes", "asks below").unwrap();
    assert!(line < row_of(&s, "⚑  By date or by name?"), "{s}");
    talk.l
        .answer(id, "By date", &serde_json::json!("By date"))
        .unwrap();
    drop(hold);
    talk.end(crew, serde_json::json!({ "reason": "stop" }));
    talk.l.set_task_status(task, TaskStatus::Done).unwrap();
    h.tui.refresh();
    let s = h.screen();
    let named = s.matches("↳ Sort the notes · done").count();
    assert_eq!(named, 2, "over the answer and over the end: {s}");
}

/// Work that was started is named over the answer that is about it, whoever started it, and again
/// over what it came to. All its crew was told is on its page.
#[test]
fn started_work_is_named_over_its_answer_and_over_its_result() {
    let mut h = at_ease(100, 40);
    let talk = Talk::new(&h);
    let order = talk.sets_yolo("2026-12-25T10:30:00.000Z");
    let said = "[Image 1: a.png] too many numbers here";
    let message = talk.say(said);
    let run = talk.answer(message, "I fold them.");
    talk.l.record_answerer(run, Some("this bridge")).unwrap();
    let exec = talk.script(run, "c1");
    let orders = Orders {
        brief: Brief {
            said: vec![Quoted {
                words: said.into(),
                message,
                pasted: false,
            }],
            added: (0..8).map(|n| format!("Condition {n}")).collect(),
        },
        ..Orders::default()
    };
    let new = talk.work("Fold the numbers", talk.id, Some((exec, 1)));
    let task = talk.l.create_task_with(&new, &orders).unwrap();
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    talk.l.start_by_order(task, order).unwrap();
    let crew = talk.l.create_run(&talk.run(task)).unwrap();
    let hold = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    h.tui.refresh();
    let s = h.screen();
    let at = started_row(&s, "Fold the numbers", "<1 min").unwrap_or_else(|| panic!("{s}"));
    let rows: Vec<&str> = s.lines().map(str::trim).collect();
    assert_eq!(rows[at + 1], "│  I fold them.", "{s}");
    assert_eq!(rows[at + 2], "│", "{s}");
    for what in ["Condition", "started by yolo", "Stop it"] {
        assert!(!s.contains(what), "{what}: {s}");
    }
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("Condition 0") && s.contains("Condition 7"),
        "{s}"
    );
    h.press(KeyCode::Esc);
    // how it ended stands there too, and over what it came to
    drop(hold);
    concluded(&talk, task, crew);
    h.tui.refresh();
    h.go(View::Chat);
    let s = h.screen();
    let named = s.matches("↳ Fold the numbers · done").count();
    assert_eq!(named, 2, "{s}");
}

/// Beside a wide talk the panel shows the work whose name was picked, and the talk stays where it
/// is. Enter once more opens its page, and Esc brings the list back.
#[test]
fn a_picked_name_shows_its_work_in_the_panel() {
    let mut h = at_ease(160, 40);
    let (_talk, task, _crew) = under_way(&h);
    let _hold = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    h.tui.refresh();
    let list = h.screen();
    assert!(list.contains("1 working"), "{list}");
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert_eq!(h.tui.view(), View::Chat, "{s}");
    assert_eq!(s.matches("↳ Sort the notes").count(), 2, "{s}");
    assert!(s.contains("What ran") && !s.contains("1 working"), "{s}");
    assert!(s.contains("Enter its page  Esc back to the list"), "{s}");
    assert_eq!(
        row_of(&s, "●  Sort my notes"),
        row_of(&list, "●  Sort my notes")
    );
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(s.contains("1 working") && !s.contains("What ran"), "{s}");
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert_eq!(h.tui.view(), View::Deck, "{s}");
    assert!(s.contains("Stop it"), "{s}");
}

/// Whoever reads further up does not see a card fold: the talk stands where it stood.
#[test]
fn a_card_that_folds_further_up_moves_nothing() {
    let mut h = at_ease(100, 24);
    let (talk, task) = long_talk(&h);
    h.tui.refresh();
    h.screen();
    h.press(KeyCode::PageUp);
    let before = talk_rows(&mut h);
    talk.l.decide_offer(task, true).unwrap();
    h.tui.refresh();
    let now = talk_rows(&mut h);
    assert_eq!(now, before[..now.len()]);
    h.press(KeyCode::Home);
    let s = h.screen();
    assert!(
        started_row(&s, "Sort the notes", "setting out").is_some(),
        "{s}"
    );
}

/// As the version before this one left it: nobody answered, and the script is over.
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
    let exec = talk.script(run, "c1");
    let asked = talk.l.park(exec, 1, "Which colour?", None, &[]).unwrap();
    h.tui.refresh();
    let before = h.screen();
    assert!(before.contains("Which colour?"), "{before}");
    talk.l.stop_task(task).unwrap();
    let raw = rusqlite::Connection::open(&h.fx.ledger).unwrap();
    raw.execute(
        "UPDATE executions SET status = 'failed', outcome = '{}' WHERE id = ?1",
        [exec.0],
    )
    .unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(!s.contains("Which colour?"), "{s}");
    h.keys(&format!("/why {asked}"));
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("Pick a colour"), "{s}");
    assert!(!s.contains("waits for your answer"), "{s}");
}

#[test]
fn started_work_without_a_crew_says_why_and_blames_no_closing() {
    let mut h = at_ease(120, 50);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("What needs work?"), "The notes.");
    let task = talk.offer(run, "c1", "Sort the notes");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    talk.l.decide_offer(task, true).unwrap();
    h.sent
        .no_crew
        .borrow_mut()
        .insert(task, "it could not start: no model answers".into());
    h.tui.refresh();
    std::thread::sleep(Duration::from_millis(1100));
    h.tui.refresh();
    let s = h.screen();
    let why = "nothing runs now: it could not start: no model answers";
    assert!(s.contains(why) && s.contains("Continue"), "{s}");
    h.go(View::Deck);
    let s = h.screen();
    assert!(s.contains("cut off") && s.contains(why), "{s}");
    h.go(View::Chat);
    h.sent.no_crew.borrow_mut().clear();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("nobody works on it now"), "{s}");
    assert!(!s.contains("Theseus closed"), "{s}");
}

#[test]
fn a_dream_that_gave_way_is_not_shown_as_working() {
    let mut h = at_ease(120, 50);
    // past the first screen, which has no header
    let talk = Talk::new(&h);
    talk.say("Good night");
    let dream = NewExecution {
        origin: Origin::Dream,
        ..script()
    };
    talk.l.create_execution(&dream).unwrap();
    // somebody keeps the ship
    let keeper = std::fs::File::create(format!("{}.keeper", h.fx.ledger.display())).unwrap();
    keeper.lock().unwrap();
    for (knows, shown) in [(None, true), (Some(true), true), (Some(false), false)] {
        h.sent.dreaming.set(knows);
        h.tui.refresh();
        for view in [View::Chat, View::Deck] {
            h.go(view);
            let s = h.screen();
            assert_eq!(s.contains("1 working"), shown, "{knows:?}\n{s}");
        }
    }
}

#[test]
fn work_that_ended_without_a_report_says_so_with_its_last_words() {
    let mut h = at_ease(120, 50);
    let (talk, task, crew) = under_way(&h);
    talk.turn(crew, "I am lost.");
    talk.end(crew, serde_json::json!({ "reason": "stop" }));
    talk.l.set_task_status(task, TaskStatus::Failed).unwrap();
    h.tui.refresh();
    let how = "it ended without a report. Its last words: “I am lost.”";
    let s = h.screen();
    assert!(
        s.contains("↳ Sort the notes · failed") && s.contains(how),
        "{s}"
    );
    h.keys(&format!("/why {task}"));
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains(&format!("The work failed: {how}")), "{s}");
}

#[test]
fn what_the_bridge_writes_down_for_you_is_no_work() {
    let mut h = at_ease(120, 50);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    let done = serde_json::json!({ "outcome": "done", "completion": { "return": 1 } });
    let run = |code: &str| {
        let by_hand = NewExecution {
            code: code.into(),
            role: "operator".into(),
            ..script()
        };
        let id = l.create_execution(&by_hand).unwrap();
        l.finish(id, theseus_ledger::Status::Done, &done).unwrap();
    };
    let rows = |h: &mut Harness| {
        h.tui.refresh();
        h.screen().matches("A script of its own").count()
    };
    h.go(View::Deck);
    let before = rows(&mut h);
    run("// What became of proposal/3.\nreturn await log.write({});\n");
    assert_eq!(rows(&mut h), before);
    // a script run by hand is shown
    run("return 1;\n");
    assert!(rows(&mut h) > before);
}

#[test]
fn work_that_failed_offers_another_try_and_a_word_about_it() {
    let mut h = at_ease(120, 50);
    let (talk, task, crew) = under_way(&h);
    let report = serde_json::json!({ "status": "failed", "summary": "no notes there" });
    talk.end(
        crew,
        serde_json::json!({ "reason": "concluded", "call": "c", "value": { "report": report } }),
    );
    talk.l.set_task_status(task, TaskStatus::Failed).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("↳ Sort the notes · failed"), "{s}");
    assert!(s.contains("Try again") && s.contains("Talk it over"), "{s}");
    h.press(KeyCode::Right);
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    assert!(h.sent.sent.borrow().is_empty(), "words are only begun");
    let s = h.screen();
    assert!(s.contains(" To Theseus, about “Sort the notes” "), "{s}");
    assert!(
        s.contains("You asked for it yourself") || s.contains("did not work out"),
        "{s}"
    );
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("Talk it over"), "back in the talk");
    // the next try shows where it was asked for, and the first offers no other
    talk.l.try_again(task, false).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(!s.contains("Try again"), "{s}");
    let next = started_row(&s, "Sort the notes", "setting out");
    let failed = (s.lines()).position(|l| l.contains("Sort the notes · failed"));
    assert!(next > failed && failed.is_some(), "{s}");
}

/// Work that a limit ended says which limit, and its button goes on instead of starting over.
#[test]
fn work_that_a_limit_ended_names_it_and_offers_to_go_on() {
    let old = serde_json::json!({ "reason": "budget", "turns": 40 });
    let set = serde_json::json!({ "reason": "budget", "turns": 3,
        "set_by": "the configuration (`run.turns` under [budget])" });
    let spent = serde_json::json!({ "reason": "budget", "turns": 3,
        "spend": { "budget": "run", "measure": "tokens", "limit": 50_000, "spent": 51_200 } });
    for (stop, says) in [
        (old, "by a limit that Theseus had then and has no more"),
        (
            set,
            "it took all 3 turns that the configuration (run.turns under [budget]) allows",
        ),
        (spent, "the run token budget ran out"),
    ] {
        for (width, height) in [(120, 50), (60, 40)] {
            let mut h = at_ease(width, height);
            let (talk, task, crew) = under_way(&h);
            talk.end(crew, stop.clone());
            talk.l.set_task_status(task, TaskStatus::Failed).unwrap();
            h.tui.refresh();
            let s = h.screen();
            let told = words(&s.replace('│', " "));
            assert!(told.contains(says), "{says}:\n{s}");
            // where it started is one line, and what can be done about its end stands whole there
            let line = started_row(&s, "Sort the notes", "failed").unwrap();
            assert!(line < row_of(&s, " Continue "), "{s}");
            assert!(!s.contains("Try again") && !s.contains("40/"), "{s}");
            h.press(KeyCode::Right);
            h.press(KeyCode::Enter);
            let again = Sent::Submit(format!("/again {task}"));
            assert_eq!(h.sent.sent.borrow().as_slice(), [again]);
        }
    }
}

/// A crew's call that wrote `became` to a file which held `was`, as the journal has it.
fn wrote(l: &Ledger, id: ExecutionId, seq: u32, path: &str, was: Option<&str>, became: &str) {
    let key = CallKey {
        name: "fs.write".into(),
        args_hash: String::new(),
    };
    l.commit_intent(id, seq, &key, Grade::Safe).unwrap();
    let left_out = (path == ".env").then_some(LeftOut::Secret);
    let change = NewChange {
        path,
        new: was.is_none(),
        was: was.map(str::as_bytes),
        becomes: became,
        left_out,
    };
    l.record_change(id, seq, &change).unwrap();
    l.commit_done(id, seq, &serde_json::json!({ "ok": null }))
        .unwrap();
}

fn concluded(talk: &Talk, task: TaskId, crew: RunId) {
    let report = serde_json::json!({ "status": "done", "summary": "All sorted" });
    talk.end(
        crew,
        serde_json::json!({ "reason": "concluded", "call": "c", "value": { "report": report } }),
    );
    talk.l.set_task_status(task, TaskStatus::Done).unwrap();
}

#[test]
fn a_result_names_the_files_it_changed_and_opens_their_lines() {
    let mut h = at_ease(120, 60);
    let (talk, task, crew) = under_way(&h);
    let id = talk.script(crew, "s2");
    wrote(
        &talk.l,
        id,
        1,
        "notes/a.md",
        Some("one\ntwo\n"),
        "one\nthree\nfour\n",
    );
    wrote(&talk.l, id, 2, "b.md", None, "hello\n");
    wrote(&talk.l, id, 3, ".env", Some("KEY=1\n"), "KEY=hunter2\n");
    let sh = CallKey {
        name: "sh".into(),
        args_hash: String::new(),
    };
    talk.l.commit_intent(id, 4, &sh, Grade::Once).unwrap();
    let look = Look {
        files: vec!["built.txt".into()],
        gone: vec!["old.md".into()],
        ..Look::default()
    };
    talk.l.record_look(id, 4, &look).unwrap();
    talk.l
        .commit_done(id, 4, &serde_json::json!({ "ok": { "code": 0 } }))
        .unwrap();
    concluded(&talk, task, crew);
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("notes/a.md  +2 -1"), "{s}");
    assert!(s.contains("b.md  +1 -0 · new"), "{s}");
    assert!(s.contains(".env  not shown, it may hold secrets"), "{s}");
    assert!(
        s.contains("2 files changed while its commands ran, by them or by something else: old.md"),
        "{s}"
    );
    assert!(s.contains(" Show changes    Why "), "{s}");

    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("What it changed"), "{s}");
    for line in [
        "- two",
        "+ three",
        "+ four",
        "+ hello",
        "built.txt",
        "old.md (deleted)",
    ] {
        assert!(s.contains(line), "{line}: {s}");
    }
    assert!(
        s.contains("nobody saw who") && !s.contains("hunter2"),
        "{s}"
    );
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("Show changes"));
}

#[test]
fn a_result_that_changed_nothing_says_nothing_of_it() {
    let mut h = at_ease(120, 50);
    let (talk, task, crew) = under_way(&h);
    let id = talk.script(crew, "s2");
    // written, and put back as it was
    wrote(&talk.l, id, 1, "a.md", Some("one\n"), "two\n");
    wrote(&talk.l, id, 2, "a.md", Some("two\n"), "one\n");
    concluded(&talk, task, crew);
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("Sort the notes · done"), "{s}");
    assert!(!s.contains("Show changes") && !s.contains("a.md"), "{s}");
    h.keys(&format!("/changes {task}"));
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("No change to a file is on record for it."),
        "{s}"
    );
}

#[test]
fn a_piece_of_work_is_one_row_and_what_ran_is_in_its_why() {
    let mut h = at_ease(120, 50);
    let (talk, task, crew) = under_way(&h);
    let step = talk.l.resumable().unwrap().pop().unwrap();
    let done = serde_json::json!({ "outcome": "done", "completion": { "return": 1 } });
    let end = theseus_ledger::Status::Done;
    talk.l.finish(step, end, &done).unwrap();
    talk.script(crew, "s2");
    let step = talk.l.resumable().unwrap().pop().unwrap();
    talk.l.finish(step, end, &done).unwrap();
    // begun, and nothing ran for it yet
    let run = talk.answer(talk.say("And the pears"), "I can.");
    let bare = talk.offer(run, "c2", "Count the pears");
    talk.l
        .finish(talk.script(run, "a look at the notes"), end, &done)
        .unwrap();
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    talk.l.decide_offer(bare, true).unwrap();
    talk.l.create_run(&talk.run(bare)).unwrap();
    let _hold = Hold::take(&h.fx.ledger, &bare).unwrap().unwrap();
    let report = serde_json::json!({ "status": "failed", "summary": "no notes there" });
    talk.end(
        crew,
        serde_json::json!({ "reason": "concluded", "call": "c", "value": { "report": report } }),
    );
    talk.l.set_task_status(task, TaskStatus::Failed).unwrap();
    h.tui.refresh();
    h.keys("/open work");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("█ Count the pears"), "{s}");
    let row = |s: &str, title: &str| s.lines().nth(row_of(s, title)).unwrap().to_owned();
    assert!(row(&s, "█ Count the pears").contains("working · "), "{s}");
    assert!(row(&s, "✗ Sort the notes").contains("failed "), "{s}");
    assert!(s.contains("no notes there"), "{s}");
    let under = s.split_once("Your goals, and what").unwrap().1;
    assert_eq!(under.matches("Sort the notes").count(), 1, "{s}");
    // what Theseus runs for its talk and its dreams is no work that somebody gave
    for other in ["Your talk", "Dreams", "exec", "Execution", "task/"] {
        assert!(!under.contains(other), "{other}:\n{s}");
    }
    // the runs and steps of it are in its records
    h.submit(&format!("/why {task}"));
    h.press(KeyCode::End);
    let s = h.screen();
    assert!(s.contains("What ran"), "{s}");
    assert_eq!(s.matches("░ step at").count(), 2, "{s}");
}

#[test]
fn running_work_is_stopped_from_its_row_in_two_steps() {
    let mut h = opened(120, 50);
    let (_talk, task, _) = under_way(&h);
    let _hold = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    h.tui.refresh();
    h.go(View::Deck);
    to_row(&mut h, "Sort the notes");
    let s = h.screen();
    assert!(s.contains(" Stop it ") && s.contains("Enter open"), "{s}");
    // Enter alone opens it and stops nothing, nor does a pick that is let go
    h.press(KeyCode::Enter);
    h.press(KeyCode::Esc);
    h.press(KeyCode::Right);
    assert!(h.screen().contains("Enter do it"), "{}", h.screen());
    h.press(KeyCode::Esc);
    h.press(KeyCode::Enter);
    h.press(KeyCode::Esc);
    assert!(h.sent.sent.borrow().is_empty());
    h.answer(1);
    let sent = h.sent.sent.borrow().clone();
    assert_eq!(sent, [Sent::Submit(format!("/stop {task}"))]);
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
    assert!(h.screen().contains("stopping…"), "it says so at once");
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
fn talking_a_petition_over_does_not_answer_it() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("hello"), "Hello.");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    assert!(h.screen().contains(" Talk it over "));
    for _ in 0..4 {
        h.press(KeyCode::Right);
    }
    h.press(KeyCode::Enter);
    let open = h.fx.ids.open;
    assert!(h.screen().contains(" Talk it over: The pricing"));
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
    let mut h = at_ease(120, 50);
    let talk = Talk::new(&h);
    talk.say("hello");
    h.tui.refresh();
    assert!(!h.screen().contains("What shall we work on"));
    Talk::new(&h);
    h.tui.refresh();
    assert!(h.screen().contains("What shall we work on"));
}

// ── the shell at every size and in every palette ────────────────────────────────

/// Letters no reader could make out, and signs nobody could see, by WCAG: 4.5 for text, 3 for a
/// glyph. The opening scene and solid blocks are pictures.
fn faint(buf: &Buffer) -> Vec<String> {
    let mut out = Vec::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            let c = &buf[(x, y)];
            let ch = c.symbol().chars().next().unwrap_or(' ');
            if ch.is_whitespace() || matches!(ch, '\u{2580}'..='\u{259f}' | '\u{2800}'..='\u{28ff}')
            {
                continue;
            }
            let (Some(fg), Some(bg)) = (seen(c.fg), seen(c.bg)) else {
                panic!("a colour the terminal decides at {x},{y}: {c:?}");
            };
            let least = if ch.is_alphanumeric() { 4.5 } else { 3.0 };
            let got = contrast(fg, bg);
            if got < least {
                out.push(format!("{ch:?} at {x},{y}: {got:.2} < {least}"));
            }
        }
    }
    out
}

#[test]
fn everything_on_every_screen_can_be_read_in_every_palette() {
    for palette in PALETTES {
        for color in [ColorMode::TrueColor, ColorMode::Ansi256] {
            for talked in [false, true] {
                let mut h = opened(100, 30);
                if talked {
                    let talk = Talk::new(&h);
                    let run = talk.answer(talk.say("What needs work?"), "The issues pile up.");
                    talk.offer(run, "c1", "Every open issue has a label");
                    talk.end(run, serde_json::json!({ "reason": "stop" }));
                }
                let mut opts = TuiOptions::new(&h.fx.ledger, &h.fx.world, Box::new(h.sent.clone()));
                opts.motion = false;
                opts.color = Some(color);
                opts.palette = palette;
                h.tui = Tui::new(opts).unwrap();
                let check = |h: &mut Harness, what: &str| {
                    let buf = h.draw();
                    let faint = faint(&buf);
                    let name = palette.name;
                    assert!(
                        faint.is_empty(),
                        "{name} {color:?}, {what}: {faint:#?}\n{}",
                        text(&buf)
                    );
                };
                for view in [View::Chat, View::Deck, View::Log, View::World] {
                    h.go(view);
                    check(&mut h, view.name());
                    for key in [
                        KeyCode::Down,
                        KeyCode::Right,
                        KeyCode::Enter,
                        KeyCode::Down,
                        KeyCode::PageDown,
                        KeyCode::End,
                    ] {
                        h.press(key);
                        check(&mut h, view.name());
                    }
                    h.keys("/");
                    check(&mut h, "the commands");
                    h.press(KeyCode::Esc);
                    h.press(KeyCode::Esc);
                }
            }
        }
    }
}

/// The same for each kind of card, `/help`, `/models` and yolo.
#[test]
fn every_card_and_models_can_be_read_in_every_palette() {
    for palette in PALETTES {
        for color in [ColorMode::TrueColor, ColorMode::Ansi256] {
            let mut h = with_proposals(100, 46);
            let (talk, task, crew) = under_way(&h);
            talk.l.stop_task(task).unwrap();
            talk.end(crew, serde_json::json!({ "reason": "aborted" }));
            talk.l.set_task_status(task, TaskStatus::Blocked).unwrap();
            let run = talk.answer(talk.say("What needs work?"), "The issues pile up.");
            talk.offer(run, "c2", "Every open issue has a label");
            talk.card(run, &[option("/dream off", "Stop dreaming", "Dreams end")]);
            talk.end(run, serde_json::json!({ "reason": "stop" }));
            let asking = talk.l.create_execution(&script()).unwrap();
            let own = ["yes".to_owned(), "no".to_owned()];
            talk.l
                .park(asking, 1, "Shall I throw the old ones away?", None, &own)
                .unwrap();
            let mut opts = TuiOptions::new(&h.fx.ledger, &h.fx.world, Box::new(h.sent.clone()));
            opts.motion = false;
            opts.color = Some(color);
            opts.palette = palette;
            h.tui = Tui::new(opts).unwrap();
            let check = |h: &mut Harness, what: &str| {
                let buf = h.draw();
                let faint = faint(&buf);
                let name = palette.name;
                assert!(
                    faint.is_empty(),
                    "{name} {color:?}, {what}: {faint:#?}\n{}",
                    text(&buf)
                );
            };
            let s = h.screen();
            for card in [
                "Start it",
                "Stop dreaming",
                "Start it again",
                "throw the old",
            ] {
                assert!(s.contains(card), "{card}:\n{s}");
            }
            for mode in [None, Some(Mode::Pilot), Some(Mode::Yolo)] {
                h.sent.mode.set(mode);
                check(&mut h, "the cards");
                for _ in 0..12 {
                    h.press(KeyCode::Left);
                    check(&mut h, "a choice");
                }
                h.press(KeyCode::Esc);
            }
            h.go(View::Deck);
            for _ in 0..6 {
                h.press(KeyCode::Down);
                check(&mut h, "a row of Work");
                h.press(KeyCode::Right);
                check(&mut h, "a row of Work, →");
            }
            h.sent.mode.set(Some(Mode::Auto));
            for key in [KeyCode::BackTab, KeyCode::Left, KeyCode::Right] {
                h.press(key);
                check(&mut h, "the question before yolo");
            }
            h.press(KeyCode::Esc);
            h.sent.mode.set(Some(Mode::Yolo));
            h.keys("/help");
            h.press(KeyCode::Enter);
            check(&mut h, "/help");
            *h.sent.roster.borrow_mut() = Some(roster());
            h.tui.refresh();
            h.keys("/models");
            h.press(KeyCode::Enter);
            check(&mut h, "/models");
            h.press(KeyCode::Enter);
            check(&mut h, "the providers");
            h.press(KeyCode::Down);
            h.press(KeyCode::Enter);
            check(&mut h, "the models");
        }
    }
}

#[test]
fn the_box_is_the_brightest_thing_on_every_view() {
    let mut h = opened(120, 40);
    for view in [View::Deck, View::Log, View::World] {
        h.go(view);
        let buf = h.draw();
        for y in 0..40 {
            let slab = (0..120).filter(|&x| buf[(x, y)].bg == INK).count();
            assert!(slab <= 20, "a bright slab of {slab} on {view:?}, row {y}");
        }
    }
}

/// The column where `needle` first starts.
fn column_of(s: &str, needle: &str) -> usize {
    let line = s.lines().nth(row_of(s, needle)).unwrap();
    UnicodeWidthStr::width(&line[..line.find(needle).unwrap()])
}

#[test]
fn the_header_and_the_footer_stand_in_the_column_of_the_box() {
    for (w, ht) in [(40, 12), (80, 24), (120, 40), (200, 50)] {
        let mut h = harness(w, ht);
        for _ in 0..5 {
            let s = h.screen();
            let left = column_of(&s, "━ Talk to Theseus") - 1;
            assert_eq!(column_of(&s, "Theseus"), left, "{w}×{ht}\n{s}");
            let foot = s.lines().last().unwrap();
            let end = UnicodeWidthStr::width(foot.trim_end());
            assert_eq!(end, usize::from(w) - left, "{w}×{ht}\n{s}");
            assert!(foot.contains("Tab views"), "{w}×{ht}\n{s}");
            assert!(!foot.contains('…'), "keys go whole:\n{s}");
            h.press(KeyCode::Tab);
            if h.tui.view() == View::Chat {
                h.press(KeyCode::Tab);
            }
        }
    }
}

#[test]
fn the_opening_screen_is_whole_at_every_size() {
    for (w, ht) in [(40, 12), (80, 24), (120, 40), (200, 50)] {
        for blank_world in [false, true] {
            let mut h = if blank_world {
                blank(w, ht)
            } else {
                at_ease(w, ht)
            };
            let s = h.screen();
            assert!(!s.contains('…'), "{w}×{ht}:\n{s}");
            assert!(s.contains("What can you do?"), "{w}×{ht}:\n{s}");
            assert!(s.contains("Tab views"), "{w}×{ht}:\n{s}");
        }
    }
}

#[test]
fn the_command_list_scrolls_on_a_small_screen_and_covers_what_is_behind() {
    let mut h = harness(40, 12);
    h.go(View::World);
    h.keys("/");
    let s = h.screen();
    assert!(s.contains("/help"), "{s}");
    let list = row_of(&s, "/help")..row_of(&s, "Talk to Theseus");
    for line in s.lines().take(list.end).skip(list.start) {
        assert!(line.starts_with("  "), "stray letters: {line:?}\n{s}");
    }
    // at every step the command under the cursor is on screen, and says in full what it does
    for name in ["/why", "/models", "/open"] {
        h.press(KeyCode::Down);
        let buf = h.draw();
        assert_eq!(buf[cell_of(&buf, name)].bg, INK, "{}", text(&buf));
    }
    h.press(KeyCode::Esc);
    // and one that a lone `/` leaves out is found by its letters
    for name in ["/read", "/history", "/dispatch", "/proposals"] {
        h.keys(&name[..3]);
        let s = h.screen();
        assert!(s.contains(&format!("    {name}")), "{s}");
        h.press(KeyCode::Esc);
    }
}

#[test]
fn an_empty_view_says_what_will_be_there_and_what_to_say() {
    for (w, ht) in [(40, 12), (80, 24), (200, 50)] {
        let mut h = blank(w, ht);
        std::fs::remove_file(h.fx.world.join("world.md")).unwrap();
        h.tui = again(&h);
        for (view, what) in [
            (View::Deck, "No work yet."),
            (View::Log, "Nothing happened yet."),
            (View::World, "Nothing is written down"),
        ] {
            h.go(view);
            let s = h.screen();
            let words = s.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(words.contains(what), "{s}");
            let example = words.split_once('“').and_then(|(_, r)| r.split_once("”."));
            assert!(example.is_some(), "{s}");
            assert!(!s.contains('│'), "nothing beside it:\n{s}");
        }
    }
}

#[test]
fn the_deck_s_choices_stay_on_screen_when_the_question_does_not_fit() {
    let mut h = harness(40, 12);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    l.answer(h.fx.ids.open, "approve", &serde_json::json!("approve"))
        .unwrap();
    l.park(
        h.fx.ids.asking,
        2,
        "A question of many words. ".repeat(9),
        None,
        &["approve".into(), "reject".into()],
    )
    .unwrap();
    h.tui.refresh();
    h.go(View::Deck);
    // the question is cut, so the pick opens it before it answers
    for word in ["Enter open", "Enter read it first"] {
        let s = h.screen();
        assert!(s.contains(" approve   reject "), "{s}");
        assert!(s.contains(word), "{s}");
        h.press(KeyCode::Right);
    }
}

#[test]
fn a_long_notice_is_shown_whole() {
    let mut h = harness(40, 12);
    h.sent.at_sea.set(2);
    assert!(h.ctrl('c'));
    let s = h.screen();
    let words = s.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains("Ctrl+C again to quit"), "{s}");
    assert!(s.contains("Talk to Theseus"), "{s}");
}

/// The open petition out of the way, `fix` proposes to say more under the Epoch, against the text
/// it has now, and to change the Vision, against an older one.
fn with_proposals(w: u16, ht: u16) -> Harness {
    let mut h = opened(w, ht);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    l.answer(h.fx.ids.open, "approve", &serde_json::json!("approve"))
        .unwrap();
    let read = |id: &str| std::fs::read_to_string(h.fx.world.join(id)).unwrap();
    let goal = read("goals/epoch-maintenance.md");
    let lines: String = (1..40).map(|n| format!("- step {n}\n")).collect();
    let better = goal.replace(
        "Halve the human time it takes to look after the repo.",
        "Halve it by spring.",
    ) + "\n"
        + &lines;
    for (seq, target, text, base, sovereign) in [
        (11, "goals/epoch-maintenance.md", better, goal, false),
        (
            12,
            "world.md",
            read("world.md") + "\nMore.\n",
            "older".into(),
            true,
        ),
    ] {
        l.record_proposal(&NewProposal {
            execution: h.fx.ids.fix,
            seq,
            target: target.into(),
            change: serde_json::json!({ "op": "update", "id": target, "text": text }),
            rationale: "A goal needs a day it is due".into(),
            sovereign,
            author: ProposalAuthor::Crew,
            base: Some(base),
        })
        .unwrap();
    }
    *h.sent.ledger.borrow_mut() = Some(h.fx.ledger.clone());
    h.tui.refresh();
    h
}

#[test]
fn a_proposed_change_is_read_on_the_deck_and_enter_alone_decides_nothing() {
    let mut h = with_proposals(140, 40);
    let s = h.screen();
    assert!(s.contains("2 need you   F3 read it"), "home:\n{s}");
    h.keys("/proposals");
    h.press(KeyCode::Enter);
    assert_eq!(h.tui.view(), View::Deck);
    let s = h.screen();
    assert!(s.contains("Change “Halve the maintenance burden”"), "{s}");
    assert!(s.contains(" Why   Approve   Reject   Say why not… "), "{s}");
    let right = words(&s);
    for has in [
        "goals/epoch-maintenance.md",
        "A goal needs a day it is due",
        "The crew at work on “Triage issues” proposed this",
        "What changes +41 -1",
        "- Halve the human time it takes to look after the repo.",
        "+ Halve it by spring.",
    ] {
        assert!(right.contains(has), "{has}:\n{s}");
    }
    assert!(!right.contains("The project stands"), "{s}");
    // nothing here is red but the flag: what goes is struck out
    let buf = h.draw();
    let gone = buf[cell_of(&buf, "Halve the human time")].clone();
    assert!(gone.modifier.contains(Modifier::CROSSED_OUT));
    assert_ne!(gone.fg, Color::Rgb(0xe8, 0x35, 0x2f));

    for _ in 0..3 {
        h.press(KeyCode::Enter);
    }
    let s = h.screen();
    assert!(s.contains("Why · proposal/1"), "{s}");
    assert!(s.contains("“Triage issues” was begun"), "{s}");
    assert!(s.contains("The records behind it"), "{s}");
    h.press(KeyCode::Esc);
    let sent = h.sent.sent.borrow().clone();
    assert!(sent.is_empty(), "a stray Enter decides nothing: {sent:?}");
    h.press(KeyCode::End);
    assert!(words(&h.screen()).contains("+ - step 39"));
}

/// Whoever only has to say yes or no reads words, and sees all that would be written; ids and the
/// header as it is written are behind Why.
#[test]
fn a_change_is_told_in_words_and_its_header_too() {
    let mut h = opened(120, 60);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    l.answer(h.fx.ids.open, "approve", &serde_json::json!("approve"))
        .unwrap();
    let cup = "---\ntype: Concept\ntitle: Cup\nstatus: draft\nverified: [{by: 'human:roach', at: 2026-01-01}]\ntheseus:\n  relations:\n    - {rel: part_of, to: ../world.md}\n  sudo: true\n---\n\nHer teacup.\n";
    let goal = std::fs::read_to_string(h.fx.world.join("goals/epoch-maintenance.md")).unwrap();
    let settled = goal.replace("theseus:\n", "theseus:\n  due: 2027-03-31\n");
    assert_ne!(settled, goal);
    let changes = [
        ("ontology/cup.md", "create", cup, None),
        (
            "goals/epoch-maintenance.md",
            "update",
            &*settled,
            Some(goal.clone()),
        ),
    ];
    for (seq, (target, op, text, base)) in changes.into_iter().enumerate() {
        l.record_proposal(&NewProposal {
            execution: h.fx.ids.fix,
            seq: 20 + seq as u32,
            target: target.into(),
            change: serde_json::json!({ "op": op, "id": target, "text": text }),
            rationale: "Other cards say it too".into(),
            sovereign: false,
            author: ProposalAuthor::Crew,
            base,
        })
        .unwrap();
    }
    h.tui.refresh();
    h.keys("/proposals");
    h.press(KeyCode::Enter);
    let s = h.screen();
    let page = words(&s);
    for has in [
        "The crew at work on “Triage issues” proposed this",
        "About the page It is a Concept. It is a draft. It is part of “",
        "+ It says that roach, a person, vouched for it at 2026-01-01",
        "+ It also says sudo: true",
    ] {
        assert!(page.contains(has), "{has}:\n{s}");
    }
    for code in ["proposal/", "task/", "type:", "theseus:", "rel:"] {
        assert!(!page.contains(code), "{code}:\n{s}");
    }
    for _ in 0..2 {
        h.press(KeyCode::Enter);
    }
    h.press(KeyCode::Enter);
    let s = h.screen();
    let why = words(&s);
    for has in ["Why · proposal/1", "header type: Concept", "sudo: true"] {
        assert!(why.contains(has), "{has}:\n{s}");
    }
    h.press(KeyCode::Esc);
    h.press(KeyCode::Esc);
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    let s = h.screen();
    let page = words(&s);
    assert!(page.contains("What changes +1 -0"), "{s}");
    assert!(
        page.contains("About the page + It is due on 2027-03-31"),
        "{s}"
    );
}

/// The sovereign picks "Approve", and that is the decision. Nothing is filled in to be sent again.
#[test]
fn approving_is_one_pick_and_what_went_wrong_stays_in_sight() {
    let mut h = with_proposals(140, 40);
    h.keys("/proposals");
    h.press(KeyCode::Enter);
    h.press(KeyCode::Right);
    assert!(
        h.screen().contains("Enter why"),
        "the first decides nothing"
    );
    h.press(KeyCode::Right);
    assert!(h.screen().contains("Enter approve · it is final"));
    assert!(h.sent.sent.borrow().is_empty());
    h.press(KeyCode::Enter);
    let one = ProposalId(1);
    let review = |a: &str| Sent::Review(one, a.into());
    assert_eq!(h.sent.sent.borrow().as_slice(), [review("approve")]);
    let s = h.screen();
    let right = words(&s);
    assert!(
        right.contains("Approved, but not in the World yet: log.md has changes"),
        "{s}"
    );
    assert!(s.contains(" Why   Try again "), "{s}");
    assert!(s.contains("Talk to Theseus"), "the box talks:\n{s}");
    // nothing is picked again: Enter only reads
    h.press(KeyCode::Enter);
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Why · proposal/1"));
    h.press(KeyCode::Esc);

    h.answer(2);
    assert_eq!(h.sent.sent.borrow().last(), Some(&review("try again")));
    let s = h.screen();
    assert!(s.contains("⚑ 1 needs you"), "{s}");
    assert!(s.contains("✓ in the World · "), "{s}");
    assert!(!s.contains("0123456789"), "the hash is behind why:\n{s}");
}

/// An approved change is written by git, whose hooks may take minutes. Meanwhile it needs nobody,
/// cannot be decided again, and does not look like one that failed.
#[test]
fn a_change_that_is_being_written_says_so_and_waits_for_nobody() {
    let mut h = with_proposals(140, 40);
    let one = ProposalId(1);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    l.decide_proposal(one, Verdict::Approved, Decider::Human, None)
        .unwrap();
    let hold = Hold::take(&h.fx.ledger, &one).unwrap().unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("F3 read it"), "{s}");
    assert!(!s.contains("need you"), "one of the two waits:\n{s}");
    h.keys("/proposals proposal/1");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(words(&s).contains("it is being written"), "{s}");
    assert!(!s.contains("Try again") && !s.contains("yet:"), "{s}");
    h.press(KeyCode::Right);

    // it failed, and an Enter that was on its way does not send it again
    drop(hold);
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains(" Why   Try again ") && s.contains("⚑ 2 need you"),
        "{s}"
    );
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Why · proposal/1"));
    assert!(h.sent.sent.borrow().is_empty());
}

#[test]
fn a_change_to_the_vision_says_whose_it_is_and_a_rejection_may_say_why() {
    let mut h = with_proposals(140, 40);
    h.keys("/why proposal/2");
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Why · proposal/2"), "{}", h.screen());
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(s.contains("⚑ Only you decide · Change"), "{s}");
    h.press(KeyCode::Enter);
    let s = h.screen();
    let right = words(&s);
    assert!(right.contains("only you can change it"), "{s}");
    assert!(
        right.contains("The file changed after this was proposed"),
        "{s}"
    );
    // a reason half typed is kept, and decides nothing
    h.answer(4);
    assert!(h.screen().contains("⚑ Why not: Change"), "{}", h.screen());
    h.keys("not");
    h.press(KeyCode::Esc);
    assert!(h.sent.sent.borrow().is_empty());
    h.press(KeyCode::Enter);
    h.keys(" yet");
    h.press(KeyCode::Enter);
    // it is read once more, with nothing picked
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("Reject it, because “not yet”? It is final."),
        "{s}"
    );
    assert!(
        s.contains(" Reject it   Change it   Keep it waiting "),
        "{s}"
    );
    assert!(h.sent.sent.borrow().is_empty(), "{s}");
    h.answer(2);
    assert!(h.screen().contains("› not yet"), "{}", h.screen());
    h.press(KeyCode::Enter);
    h.press(KeyCode::Esc);
    assert!(
        h.screen()
            .contains(" Why   Approve   Reject   Say why not… ")
    );
    assert!(h.sent.sent.borrow().is_empty());
    h.answer(4);
    assert!(h.screen().contains("› not yet"), "the reason is a draft");
    h.press(KeyCode::Enter);
    h.answer(1);
    let two = Sent::Review(ProposalId(2), "reject not yet".into());
    assert_eq!(h.sent.sent.borrow().as_slice(), std::slice::from_ref(&two));
    let s = h.screen();
    assert!(
        s.contains("Needs you 1") && s.contains("✓ rejected · Change"),
        "{s}"
    );
    // and the reason is optional
    h.keys("/proposals proposal/1");
    h.press(KeyCode::Enter);
    h.answer(3);
    let s = h.screen();
    assert!(
        s.contains("Reject it, without a reason? It is final."),
        "{s}"
    );
    assert_eq!(h.sent.sent.borrow().len(), 1, "one press does not reject");
    h.answer(1);
    let one = Sent::Review(ProposalId(1), "reject".into());
    assert_eq!(h.sent.sent.borrow().as_slice(), [two, one]);
    assert!(!h.screen().contains("Needs you"), "{}", h.screen());
    h.keys("/proposals");
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("No changes are waiting for you."));
}

/// The change talked over has the card under the reply, and the arrows go to it; then the first
/// has it again. Read, ↓ reads on; its text comes before its header.
#[test]
fn the_change_that_was_talked_over_is_the_one_on_the_card() {
    let mut h = with_proposals(140, 50);
    let talk = Talk::new(&h);
    let two = Some(Ref::Proposal(ProposalId(2)));
    let said = talk.l.say(talk.id, "What is this?", two).unwrap();
    let run = talk.answer(said, "More of the Vision.");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    let line = s.lines().position(|l| l.contains("F3 read it")).unwrap();
    let cards = s.lines().take(line).collect::<Vec<_>>().join("\n");
    assert!(!cards.contains("⚑  Change “Halve"), "{s}");
    assert!(s.contains("1 more change waits"), "{s}");
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(words(&s).contains("Change “Theseus” world.md"), "{s}");
    assert!(s.contains("↑↓ read") || !s.contains("PgDn"), "{s}");
    h.press(KeyCode::Down);
    let s = h.screen();
    assert!(
        s.contains("The project stands on this") && !s.contains("Change “Theseus”"),
        "it is read on: {s}"
    );
    // back among the cards ↓ and ↑ go from one to the next again
    h.press(KeyCode::Esc);
    h.press(KeyCode::Up);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("Change “Halve") && s.contains("What changes"),
        "{s}"
    );

    let run = talk.answer(talk.say("And now?"), "Two wait.");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    h.go(View::Chat);
    assert!(h.screen().contains("⚑  Change “Halve"), "{}", h.screen());
}

/// An answer that proposed a change has that one on the card, not the first that waits, and the
/// arrows begin there though work it offered earlier and a question wait too.
#[test]
fn the_change_an_answer_proposed_is_on_the_card_and_takes_the_arrows() {
    let mut h = opened(140, 60);
    let talk = Talk::new(&h);
    let propose = |run: RunId, call: &str, id: &str| {
        let e = talk.l.create_call_execution(run, call, &script()).unwrap();
        let text = format!("---\ntype: Goal\ntitle: {id}\n---\n\nWhy.\n");
        let target = format!("goals/{id}.md");
        talk.l
            .record_proposal(&NewProposal {
                execution: e,
                seq: 1,
                target: target.clone(),
                change: serde_json::json!({ "op": "create", "id": target, "text": text }),
                rationale: "You asked for it".into(),
                sovereign: false,
                author: ProposalAuthor::Crew,
                base: None,
            })
            .unwrap();
    };
    let run = talk.answer(talk.say("What needs work?"), "The issues.");
    talk.offer(run, "c1", "Every open issue has a label");
    propose(run, "c2", "pears");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    let run = talk.answer(talk.say("Plums too"), "Here.");
    propose(run, "c1", "plums");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("⚑  Add “plums”"), "{s}");
    assert!(!s.contains("⚑  Add “pears”"), "{s}");
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(words(&s).contains("goals/plums.md"), "{s}");
}

/// All four arrows move in a card once one of them went there; before that ↑ and ↓ scroll the
/// talk, or go from row to row in Work.
#[test]
fn the_arrows_stay_in_the_card_they_went_to() {
    let mut h = harness(120, 40);
    for view in [View::Chat, View::Deck] {
        h.go(view);
        let pick = |h: &mut Harness| {
            let buf = h.draw();
            let at = cell_of(&buf, " Stop the experiment ");
            let first = cell_of(&buf, " Go ahead ");
            (buf[first].bg, buf[at].bg)
        };
        let none = pick(&mut h);
        assert_eq!(none.0, none.1, "nothing is picked at first");
        h.press(KeyCode::Right);
        let one = pick(&mut h);
        assert_ne!(one.0, one.1);
        h.press(KeyCode::Down);
        assert_eq!(pick(&mut h), (one.1, one.0));
        h.press(KeyCode::Up);
        assert_eq!(pick(&mut h), one);
        h.press(KeyCode::Esc);
        assert_eq!(pick(&mut h), none, "Esc leaves the card alone");
        assert_eq!(h.tui.view(), view);
    }
    assert!(h.sent.sent.borrow().is_empty());
}

#[test]
fn what_esc_cleared_comes_back_with_up_and_only_then() {
    let mut h = opened(120, 40);
    h.keys("half a thought");
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(!s.contains("half a thought"), "{s}");
    assert!(s.contains("cleared · ↑ brings it back"), "{s}");
    h.press(KeyCode::Up);
    assert!(h.screen().contains("› half a thought"));
    h.press(KeyCode::Esc);
    h.press(KeyCode::Down);
    h.press(KeyCode::Up);
    assert!(!h.screen().contains("half a thought"));
}

/// One that is decided is shown at the line of the log that tells of it.
#[test]
fn why_of_a_decided_change_opens_its_line_in_the_log() {
    let mut h = with_proposals(140, 40);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    let one = ProposalId(1);
    l.decide_proposal(one, Verdict::Rejected, Decider::Human, Some("too long"))
        .unwrap();
    l.append_log(&NewLogEntry {
        execution: h.fx.ids.fix,
        seq: 20,
        watch: "day".into(),
        kind: "decision".into(),
        text: "The sovereign rejected proposal/1".into(),
        template: None,
        cites: vec![Ref::Proposal(one)],
        signer: "watch operator".into(),
        dream: false,
        corrects: None,
    })
    .unwrap();
    h.keys("/why proposal/1");
    h.press(KeyCode::Enter);
    assert_eq!(h.tui.view(), View::Log);
    let s = h.screen();
    assert!(
        s.contains("rejected by you") && s.contains("too long"),
        "{s}"
    );
    h.keys("/why proposal/9");
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("there is no proposal/9"));
}

/// On a small screen the change is not beside its card, so it cannot be decided there: it is
/// opened first.
#[test]
fn on_a_small_screen_a_change_is_read_before_it_can_be_decided() {
    for (w, ht) in [(40, 12), (60, 16), (80, 24)] {
        let mut h = with_proposals(w, ht);
        h.press(KeyCode::F(3));
        let s = h.screen();
        assert!(s.contains("⚑ Change"), "{w}×{ht}:\n{s}");
        assert!(
            s.contains(" Read it   Why   Talk it over "),
            "{w}×{ht}:\n{s}"
        );
        assert!(!s.contains("Approve"), "{w}×{ht}:\n{s}");
        h.press(KeyCode::Down);
        let s = h.screen();
        assert!(s.contains("⚑ Only you decide"), "{w}×{ht}:\n{s}");
        assert!(s.contains(" Read it   Why "), "{w}×{ht}:\n{s}");
        h.press(KeyCode::Up);
        h.press(KeyCode::Enter);
        let s = h.screen();
        assert!(s.contains("goals/epoch-maintenance.md"), "{w}×{ht}:\n{s}");
        assert!(
            [" Why ", " Approve ", " Reject ", " Say why not… "]
                .iter()
                .all(|c| s.contains(c)),
            "{w}×{ht}:\n{s}"
        );
        h.press(KeyCode::End);
        assert!(
            h.screen().contains("+ - step 39"),
            "{w}×{ht}:\n{}",
            h.screen()
        );
        h.press(KeyCode::Enter);
        assert!(h.screen().contains("Why · proposal/1"), "{}", h.screen());
        assert!(h.sent.sent.borrow().is_empty());
        h.press(KeyCode::Esc);
        h.press(KeyCode::Esc);
        assert!(h.screen().contains("⚑ Change"), "Esc goes back");
        // asked for, it opens at once
        h.keys("/proposals");
        h.press(KeyCode::Enter);
        assert!(h.screen().contains("Approve"), "{}", h.screen());
    }
}

/// Asking about a change is part of the conversation, and leaves the change open.
#[test]
fn talking_a_change_over_does_not_decide_it() {
    let mut h = with_proposals(140, 40);
    h.keys("/proposals");
    h.press(KeyCode::Enter);
    h.press(KeyCode::Esc);
    h.answer(3);
    let s = h.screen();
    assert!(s.contains("Talk it over: Change"), "{s}");
    h.keys("Why by spring?");
    h.press(KeyCode::Enter);
    assert_eq!(h.tui.view(), View::Chat);
    let one = ProposalId(1);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::TalkOver(one, "Why by spring?".into())]
    );
    let l = Ledger::open(&h.fx.ledger).unwrap();
    assert!(l.proposal(one).unwrap().waits());
    let talk = l.open_conversation("Talk", "world.md").unwrap();
    l.say(talk, "Why by spring?", Some(Ref::Proposal(one)))
        .unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("about the change: A goal needs a day it is due"),
        "{s}"
    );
    assert!(s.contains("Read it") && s.contains("Talk it over"), "{s}");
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
    assert!(s.contains("      Status (build)  "), "{s}");
    assert!(s.contains("↓ ") && s.contains("PgUp PgDn scroll"), "{s}");
    let head = s.lines().nth(4).unwrap().to_owned();
    h.press(KeyCode::PageDown);
    let next = h.screen();
    assert_ne!(next, s);
    assert_eq!(next.lines().nth(4).unwrap(), head, "the head stays");
    h.press(KeyCode::End);
    let end = h.screen();
    assert!(end.contains("What it goes with"), "{end}");
    assert!(!end.replace("↑↓", "").contains("↓ "), "{end}");
    h.press(KeyCode::Home);
    assert_eq!(h.screen(), s);
    // letters still go to the box, and → leads to what it goes with
    h.keys("x");
    assert!(h.screen().contains("› x"));
    h.press(KeyCode::Backspace);
    h.press(KeyCode::Right);
    let s = h.screen();
    assert!(s.contains("What it goes with"), "{s}");
    assert!(s.contains("Enter open"), "{s}");
    // Enter opens that one the same way, and Esc comes back to this
    h.press(KeyCode::Enter);
    let other = h.screen();
    assert_ne!(other.lines().nth(4), Some(head.as_str()), "{other}");
    assert!(other.contains("Esc back"), "{other}");
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(s.contains("Enter open") && s.contains(&head), "{s}");
    h.press(KeyCode::Esc);
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("Enter open  ↑↓ move"), "{}", h.screen());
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
    h.submit(&format!("/why {GOAL}"));
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("due       2027-03-31"), "{s}");
    assert!(
        s.contains("measures  hours_saved  3 / 10 h/week  ▓▓▓░░░░░░░"),
        "{s}"
    );
    assert!(s.contains("name: calm, current: some"), "{s}");
    assert!(
        s.contains("– step 1") && s.contains("What it is for"),
        "{s}"
    );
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
        s.contains(&format!(
            "{}  Ariadne  canon: one more hour",
            moment("2026-01-04T02:30:00Z")
        )),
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
    assert!(h.screen().contains("Enter open  ↑↓ move"));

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
            (
                "2026-01-04T12:30:00Z",
                "canon: creation goals/epoch-maintenance.md",
                GOAL,
                &measured(5),
            ),
        ],
    );
    let on = |at: &str| theseus_tui::when::label(&day(at), Lang::En);
    let night = format!("{} · ☾ night", on("2026-01-04T02:30:00Z"));
    let s = h.settled(&night);
    for at in ["2026-01-02T10:00:00Z", "2026-01-04T12:00:00Z"] {
        let watch = format!("{} · ☀ day", on(at));
        assert!(s.contains(&watch), "{watch}: {s}");
    }
    // the logbook's own newest night is still what it opens on
    assert!(s.contains("Rehearsed triageIssues"), "{s}");
    to_row(&mut h, "one more hour");
    let s = h.screen();
    let noon = format!("±{}  World one more hour", clock("2026-01-04T12:00:00Z"));
    assert!(s.contains(&noon), "{s}");
    assert!(
        s.contains("        Halve the maintenance burden  — Ariadne"),
        "{s}"
    );
    assert!(s.contains("  Added “Halve the maintenance burden”"), "{s}");
    assert!(s.contains("Enter open"), "{s}");
    h.ctrl('e');
    assert!(h.screen().contains("not an entry of the logbook"));
    h.press(KeyCode::Enter);
    let s = h.settled("+ The **plan** in `4` steps:");
    assert!(s.contains("what it changed in the World"), "{s}");
    h.press(KeyCode::Esc);
    assert!(h.screen().contains(&noon));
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
    assert_eq!(h.tui.view(), View::Deck);
    assert!(told(&h.screen()).contains("◇ It waits for you to start it"));

    // on the Thread it hangs under the goal it serves, not under the talk
    let hangs = |s: &str| {
        let goal = row_of(s, "  Repo hygiene");
        s.lines().nth(goal + 1).unwrap().to_owned() + s.lines().nth(goal + 2).unwrap()
    };
    h.press(KeyCode::Esc);
    let s = h.screen();
    assert!(hangs(&s).contains("Every open issue"), "{s}");
    h.submit(&format!("/why {task}"));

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
        .park(
            step,
            1,
            "May I relabel old ones?",
            None,
            &["all of them".into(), "only this year".into()],
        )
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
        "◀ It serves “Repo hygiene”, for “Halve the maintenance burden”, for “Theseus”, the purpose of this project",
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

/// Run with `TZ` set to a zone far from UTC to see the days part.
#[test]
fn times_are_the_operators_and_the_logbooks_day_is_said_where_it_differs() {
    let mut h = harness(120, 40);
    if let Some(from) = theseus_tui::when::today_begins(Lang::En) {
        common::spend(&h.fx, &daily(None), 700_000, 0);
        h.tui.refresh();
        assert!(h.screen().contains(&format!("no daily cap  since {from}")));
    }
    h.go(View::Log);
    let l = rusqlite::Connection::open(&h.fx.ledger).unwrap();
    let last: String = l
        .query_row("SELECT max(at) FROM logbook", [], |r| r.get(0))
        .unwrap();
    let s = h.screen();
    assert!(s.contains(&clock(&last)), "{last}: {s}");
    let utc_day = &last[..10];
    assert!(!s.contains("UTC"), "{s}");
    // what is said is the operator's date, and no date stands over nothing
    let label = |day: &str| theseus_tui::when::label(day, Lang::En);
    assert!(s.contains(&label(&day(&last))), "{s}");
    if day(&last) != utc_day {
        let bare = |l: &str| l.contains(&label(utc_day)) && l.contains("day");
        let rows: Vec<&str> = s.lines().collect();
        for pair in rows.windows(2).filter(|p| bare(p[0])) {
            assert!(!pair[1].contains(&label(&day(&last))), "{s}");
        }
    }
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
    assert!(s.contains("What was learned stays.") && !s.contains("/dream off"));
    assert!(
        s.contains(" Stop dreaming ") && s.contains(" Not now "),
        "{s}"
    );
    // neither a stray Enter nor words do it; a question waits too, so the yes is talk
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
    h.press(KeyCode::Right);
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
    // they are stacked, and ↓ goes on where → began
    h.press(KeyCode::Right);
    h.press(KeyCode::Down);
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

/// A question and an action card on one screen: each keeps its own buttons, and a bare "yes" is
/// taken for neither.
#[test]
fn a_question_and_a_card_stand_together_and_an_answer_sent_from_a_card_shows_once() {
    let mut h = opened(120, 50);
    let talk = Talk::new(&h);
    let open = h.fx.ids.open;
    let send = option(&format!("/answer {open} go ahead"), "Send it", "Answer it");
    let run = talk.answer(talk.say("tell them to go ahead"), "Send it if you like.");
    let card = talk.card(run, &[send]);
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    let act = row_of(&s, " Send it    Not now ");
    assert!(act < row_of(&s, " Go ahead    Stop the experiment "), "{s}");
    h.keys("yes");
    h.press(KeyCode::Enter);
    assert_eq!(
        h.sent.sent.borrow().as_slice(),
        [Sent::Submit("yes".into())]
    );

    talk.l.choose_act(card, Some(0)).unwrap();
    talk.l
        .answer(open, "go ahead", &serde_json::json!("go ahead"))
        .unwrap();
    talk.l.act_came(card, &Ok("It goes on.".into())).unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("◆  Answer it"), "{s}");
    assert!(!s.contains("●  go ahead"), "the card says it:\n{s}");
}

/// "좋아" under a card, then Enter: the pick is made with the key, and no words were sent.
#[test]
fn a_yes_lights_the_newest_card_and_enter_picks_it() {
    for (yes, picks) in [
        ("좋아", true),
        ("네 좋아요", true),
        ("좋아, 근데 기한은?", false),
    ] {
        // no question may wait: it could be what the yes is for
        let mut h = opened(120, 50);
        let talk = Talk::new(&h);
        let open = h.fx.ids.open;
        talk.l
            .answer(open, "go ahead", &serde_json::json!("go ahead"))
            .unwrap();
        let run = talk.answer(talk.say("이번 주엔 표에 집중하자"), "목표로 삼을까요?");
        let set = option(
            "/goal Tables | soon",
            "Set the goal",
            "Make “Tables” the goal",
        );
        let card = talk.card(run, &[set]);
        talk.end(run, serde_json::json!({ "reason": "stop" }));
        h.tui.refresh();
        h.screen();
        h.keys(yes);
        h.press(KeyCode::Enter);
        if !picks {
            assert_eq!(h.sent.sent.borrow().as_slice(), [Sent::Submit(yes.into())]);
            continue;
        }
        assert!(
            h.sent.sent.borrow().is_empty(),
            "{yes} decided or said something"
        );
        h.press(KeyCode::Enter); // the second of two that end a line
        assert!(h.sent.sent.borrow().is_empty(), "{yes}, then out of habit");
        h.glance();
        h.press(KeyCode::Enter);
        let sent = [Sent::Choose(card, Some(0))];
        assert_eq!(h.sent.sent.borrow().as_slice(), sent, "{yes}");
    }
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
    h.press(KeyCode::Right);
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
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.sent.borrow().as_slice(), [Sent::Decide(task, true)]);
}

/// The card at the box is about what was said last: once. After that it stays where it was offered,
/// and Work has it, with the same buttons.
#[test]
fn a_card_nobody_picked_does_not_push_itself_to_the_box_again() {
    let mut h = opened(120, 60);
    let talk = Talk::new(&h);
    let stop = || serde_json::json!({ "reason": "stop" });
    let run = talk.answer(talk.say("What needs work?"), "The issues.");
    let task = talk.offer(run, "c1", "Every open issue has a label");
    talk.end(run, stop());
    // not while the next answer is still being given: it may change the work
    let run = talk.answer(talk.say("only the new ones though"), "Hm.");
    h.tui.refresh();
    assert!(!h.screen().contains("its card is below"), "{}", h.screen());
    talk.end(run, stop());
    h.tui.refresh();
    assert!(h.screen().contains("its card is below"), "{}", h.screen());
    let run = talk.answer(talk.say("what is the weather"), "I cannot see it.");
    talk.end(run, stop());
    h.tui.refresh();
    let s = h.screen();
    assert!(!s.contains("its card is below"), "{s}");
    assert!(
        row_of(&s, "serves Repo hygiene") < row_of(&s, "what is the weather"),
        "{s}"
    );
    assert_eq!(s.matches(" Start it    Not yet").count(), 1, "{s}");

    h.go(View::Deck);
    let s = h.down_to(" Start it ");
    let row = s
        .lines()
        .find(|l| l.contains("▒ Every open issue has a label"));
    assert!(row.is_some_and(|r| r.contains("not started")), "{s}");
    assert!(s.contains(" Not yet "), "{s}");
    h.press(KeyCode::Right);
    assert!(h.screen().contains("Enter read it first"), "{}", h.screen());
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.sent.borrow().as_slice(), [], "not from its title");
    assert!(h.screen().contains("Enter do it"), "{}", h.screen());
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.sent.borrow().as_slice(), [Sent::Decide(task, true)]);
}

/// The card whose place another took says so, has no button, and its terms are gone from sight.
#[test]
fn a_replaced_card_says_what_took_its_place() {
    let mut h = opened(120, 60);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("label them"), "Here.");
    let old = talk.offer(run, "c1", "Every open issue has a label");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    let run = talk.answer(talk.say("only the new ones"), "Changed.");
    // the same title, written a little differently
    let new = talk.offer(run, "c2", "every open issue has a label.");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert_eq!(s.matches(" Start it    Not yet").count(), 1, "{s}");
    assert!(
        row_of(&s, "replaced by the card below") < row_of(&s, "only the new ones"),
        "{s}"
    );
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    assert_eq!(h.sent.sent.borrow().as_slice(), [Sent::Decide(new, true)]);
    assert_eq!(talk.l.newer_offer(old).unwrap(), Some(new));
    h.go(View::Deck);
    let s = h.screen();
    assert!(s.contains("▒ every open issue has a label."), "{s}");
    assert!(!s.contains("Every open issue has a label"), "{s}");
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

#[test]
fn the_views_begin_in_the_column_of_the_box() {
    for (w, ht) in [(80, 24), (120, 40), (200, 50)] {
        let mut h = harness(w, ht);
        for view in [View::Deck, View::Log, View::World] {
            h.go(view);
            let s = h.screen();
            let left = column_of(&s, "━ Talk to Theseus") - 1;
            let rule = row_of(&s, "────");
            let body = s.lines().take(row_of(&s, "Talk to Theseus")).skip(rule + 1);
            let first = body.filter_map(|l| l.chars().position(|c| c != ' ')).min();
            assert!(
                first.is_some_and(|x| (left..left + 2).contains(&x)),
                "{view:?} {w}×{ht}: {first:?}, not {left}\n{s}"
            );
        }
        h.submit("/read charter");
        let s = h.screen();
        let left = column_of(&s, "━ Talk to Theseus") - 1;
        assert_eq!(column_of(&s, "The Theseus Charter"), left, "{s}");
    }
}

// ── /models ─────────────────────────────────────────────────────────────────────

const NO_MODEL: &str = "no model is connected yet; /models connects one";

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
        only: None,
        blocked: Some(NO_MODEL.into()),
        unread: None,
    }
}

/// A TUI on its opening screen that knows `roster`.
fn knows(w: u16, h: u16, roster: Roster) -> Harness {
    let mut h = at_ease(w, h);
    *h.sent.roster.borrow_mut() = Some(roster);
    h.tui.refresh();
    h
}

/// The same with a model for `fast` alone, and `/models` open.
fn models(w: u16, h: u16, mut roster: Roster) -> Harness {
    roster.aliases[1].model = Some("gone/g".into());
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
    assert!(!s.contains("deep") && !s.contains("fast"), "{s}");
    let red = RED;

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
    h.press(KeyCode::F(2));
    assert_eq!(h.sent(), [Sent::Cancel(2)]);
    assert_eq!(h.tui.view(), View::Deck);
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

/// A mistake in the file of models is no missing model: the bridge says where it is, offers no
/// choice that could not be kept, and goes on by itself once it is mended.
#[test]
fn a_file_of_models_that_cannot_be_read_is_named_with_its_line() {
    let why = "/home/me/.config/theseus/models.toml, line 9, column 8: `deep` takes text in quotes";
    for blocked in [Some(NO_MODEL.into()), None] {
        for (w, ht) in [(40, 14), (80, 24), (200, 60)] {
            let broken = Roster {
                aliases: roster().aliases,
                blocked: blocked.clone(),
                unread: Some(why.into()),
                ..Roster::default()
            };
            let mut h = knows(w, ht, broken);
            let says = |h: &mut Harness| {
                let s = h.screen();
                // a long path is broken where the line ends
                let run: String = s
                    .chars()
                    .filter(|c| !c.is_whitespace() && *c != '│')
                    .collect();
                let why: String = why.split_whitespace().collect();
                assert!(run.contains(&format!("✗Ican'tread{why}")), "{w}x{ht}:\n{s}");
                assert!(run.contains("Menditthere"), "{w}x{ht}:\n{s}");
                for wrong in [
                    "to connect one",
                    "Connect a model",
                    "connect a model",
                    "Nothing matches",
                ] {
                    assert!(!s.contains(wrong), "{w}x{ht}: {wrong}\n{s}");
                }
            };
            says(&mut h);
            h.keys("/models");
            h.press(KeyCode::Enter);
            says(&mut h);
            for _ in 0..3 {
                h.press(KeyCode::Enter);
            }
            says(&mut h);
            assert!(h.sent.sent.borrow().is_empty(), "nothing is chosen or kept");
            *h.sent.roster.borrow_mut() = Some(roster());
            h.tui.refresh();
            let s = h.screen();
            // there is a choice again: whose model it shall be
            let mended = !s.contains("can't read") && s.contains("Gone ");
            assert!(mended, "{w}x{ht}:\n{s}");
        }
    }
}

/// What waited while the file could not be read goes on by itself once it is mended.
#[test]
fn a_message_that_waited_for_a_mended_file_is_sent() {
    let mut ready = roster();
    ready.blocked = None;
    ready.aliases[0].model = Some("gone/g".into());
    let broken = Roster {
        aliases: roster().aliases,
        blocked: Some("models.toml, line 9".into()),
        unread: Some("models.toml, line 9: `deep` takes text in quotes".into()),
        ..Roster::default()
    };
    let waiting = |broken: &Roster| {
        let mut h = knows(80, 24, broken.clone());
        *h.sent.refuses.borrow_mut() = Some("it cannot be read".into());
        h.keys("Sort the notes");
        h.press(KeyCode::Enter);
        let s = h.screen();
        assert!(s.contains("goes out once the file is mended"), "{s}");
        *h.sent.refuses.borrow_mut() = None;
        h.sent();
        h
    };
    let becomes = |h: &mut Harness, roster: &Roster| {
        *h.sent.roster.borrow_mut() = Some(roster.clone());
        h.tui.refresh();
    };
    let sends = |h: &Harness| h.sent() == [Sent::Submit("Sort the notes".into())];

    let mut h = waiting(&broken);
    becomes(&mut h, &ready);
    assert!(sends(&h), "{}", h.screen());
    assert!(
        !h.screen().contains("Which one gets a model"),
        "{}",
        h.screen()
    );
    // left before that, it stays in the box
    let mut h = waiting(&broken);
    h.press(KeyCode::Esc);
    becomes(&mut h, &ready);
    assert!(h.sent().is_empty());
    assert!(h.screen().contains("› Sort the notes"), "{}", h.screen());
    // mended, and no model in it: it waits for one to be chosen
    let mut h = waiting(&broken);
    becomes(&mut h, &roster());
    assert!(h.sent().is_empty());
    assert!(h.screen().contains("Whose model shall I think with?"));
    h.press(KeyCode::Down); // the first provider is gone
    h.press(KeyCode::Enter);
    *h.sent.roster.borrow_mut() = Some(ready.clone());
    h.press(KeyCode::Enter);
    let sent = h.sent();
    assert_eq!(
        sent.last(),
        Some(&Sent::Submit("Sort the notes".into())),
        "{sent:?}"
    );
}

#[test]
fn without_a_model_the_opening_screen_says_once_what_to_do_next() {
    let says = "I need a model to think with. Press Enter to connect one.";
    for (w, ht) in [(40, 12), (80, 24), (200, 60)] {
        let mut h = knows(w, ht, roster());
        let buf = h.draw();
        let s = text(&buf);
        let words = s.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains("What shall we work on?"), "{w}x{ht}:\n{s}");
        assert!(words.contains(says), "{w}x{ht}:\n{s}");
        for unknown in ["deep", "fast", "✗", "no model"] {
            assert!(!s.contains(unknown), "{w}x{ht}: {unknown}\n{s}");
        }
        assert!(s.contains("Enter connect a model"), "{s}");
        // neither the ship nor the examples are pushed off
        assert!(s.contains("What can you do?"), "{s}");
        // the thread still ends in the corner of the box, however many lines stand between
        if ht > 12 {
            let (x, y) = cell_of(&buf, "┢");
            assert_eq!(buf[(x, y - 1)].symbol(), "│", "{s}");
        }
        h.press(KeyCode::Enter);
        let s = h.screen();
        assert!(
            s.contains("Whose model shall I think with?"),
            "{w}x{ht}:\n{s}"
        );
        h.press(KeyCode::Esc);
        // connected elsewhere, it goes quiet by itself
        let mut ready = roster();
        ready.blocked = None;
        *h.sent.roster.borrow_mut() = Some(ready);
        h.tui.refresh();
        assert!(!h.screen().contains("I need a model"));
    }
    // a question that waits comes first, and the box still says there is no model
    let mut h = opened(80, 24);
    *h.sent.roster.borrow_mut() = Some(roster());
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains(" Go ahead ") && s.contains("No model · Enter connects one"),
        "{s}"
    );
    h.go(View::Log);
    assert!(h.screen().contains("No model · /models connects one"));
    // one that was chosen and cannot be called is something wrong, and says what
    let mut broken = roster();
    broken.aliases[0].model = Some("both/b".into());
    broken.blocked = Some("no model is connected. Both has no key; /models connects one".into());
    let mut h = knows(80, 24, broken);
    let buf = h.draw();
    let s = text(&buf);
    assert!(
        s.contains("✗ no model is connected. Both has no key"),
        "{s}"
    );
    assert_eq!(buf[cell_of(&buf, "✗ no model is")].fg, RED);
}

#[test]
fn the_box_names_the_one_model_the_bridge_was_given() {
    let mut given = roster();
    given.blocked = None;
    given.only = Some(Alias {
        name: String::new(),
        model: Some("cloud/opus-5".into()),
        trouble: None,
    });
    let mut h = knows(80, 24, given.clone());
    let buf = h.draw();
    let s = text(&buf);
    assert!(s.contains(" opus-5 ") && !s.contains("deep"), "{s}");
    assert_ne!(buf[cell_of(&buf, "opus-5")].fg, RED);
    given.blocked = Some("no model is connected. Cloud has no key".into());
    given.only.as_mut().unwrap().trouble = Some("no key".into());
    let mut h = knows(80, 24, given);
    let buf = h.draw();
    assert_eq!(buf[cell_of(&buf, "✗ opus-5 no key")].fg, RED);
}

/// What was said before there was a model is sent once there is one, and only then.
#[test]
fn a_message_that_needs_a_model_is_sent_once_one_is_connected() {
    let connect = |h: &mut Harness| {
        h.press(KeyCode::Down); // the first provider is gone
        h.press(KeyCode::Enter);
        h.press(KeyCode::Enter); // its first model
    };
    let mut h = knows(80, 24, roster());
    *h.sent.refuses.borrow_mut() = Some(NO_MODEL.into());
    h.keys("Sort the notes");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("Whose model shall I think with?"), "{s}");
    assert!(s.contains("Your message waits until you quit"), "{s}");
    h.sent();
    // a model that does not help sends nothing
    connect(&mut h);
    assert!(matches!(h.sent().as_slice(), [Sent::Alias(..)]));
    let s = h.screen();
    assert!(s.contains("┃ › Sort the notes"), "{s}");
    // stepping out sends nothing either, and one Esc is enough
    h.press(KeyCode::Enter);
    h.sent();
    h.press(KeyCode::Esc);
    assert!(h.sent().is_empty());
    let s = h.screen();
    assert!(s.contains("┃ › Sort the notes"), "{s}");
    h.press(KeyCode::Enter);
    h.sent();
    let mut ready = roster();
    ready.blocked = None;
    h.press(KeyCode::Down);
    h.press(KeyCode::Enter);
    *h.sent.refuses.borrow_mut() = None;
    *h.sent.roster.borrow_mut() = Some(ready);
    h.press(KeyCode::Enter);
    let sent = h.sent();
    assert!(
        matches!(sent.as_slice(), [Sent::Alias(..), Sent::Submit(said)] if said == "Sort the notes"),
        "{sent:?}"
    );
    assert!(!h.screen().contains("┃ › Sort the notes"));
}

#[test]
fn models_is_a_command_like_the_others() {
    let mut h = knows(120, 40, roster());
    h.keys("/");
    let s = h.screen();
    assert!(row_of(&s, "/models") < row_of(&s, "Talk to Theseus"), "{s}");
    h.press(KeyCode::Esc);
    h.keys("/mo");
    h.press(KeyCode::Enter); // fills it in
    h.press(KeyCode::Enter);
    assert!(h.screen().contains("Whose model shall I think with?"));
    h.press(KeyCode::Esc);
    h.say("/help all");
    h.press(KeyCode::Home);
    assert!(h.screen().contains("/models     Connect a model"));
    assert!(h.sent().is_empty(), "the bridge never sees it");
}

#[test]
fn a_message_no_model_can_answer_waits_in_the_box_while_one_is_connected() {
    let mut h = knows(80, 24, roster());
    *h.sent.refuses.borrow_mut() = Some(NO_MODEL.into());
    h.keys("Sort the notes");
    // the command may be typed right behind it
    h.keys("/models");
    assert!(h.screen().contains("Connect a model, or choose another"));
    h.press(KeyCode::Tab);
    assert!(h.screen().contains("› Sort the notes/models"));
    h.press(KeyCode::Enter);
    h.sent();
    let s = h.screen();
    assert!(s.contains("Whose model shall I think with?"), "{s}");
    assert!(!s.contains("┃ › Sort the notes"), "{s}");
    // stepping out brings it back, and so does an F-key
    h.press(KeyCode::Esc);
    assert!(h.screen().contains("┃ › Sort the notes"));
    h.keys(" /models");
    h.press(KeyCode::Enter);
    h.press(KeyCode::F(4));
    assert_eq!(h.tui.view(), View::Log);
    assert!(h.screen().contains("┃ › Sort the notes"));
    // half typed, on any view
    h.keys(" by si /models");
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
    assert!(s.contains("Whose model shall I think with?"), "{s}");
    assert!(!s.contains("This is what I understood"), "{s}");
    // its keys are its own: nothing is picked on the card behind it
    h.press(KeyCode::Down);
    h.press(KeyCode::Esc);
    assert_eq!(h.screen(), before);
    assert!(h.sent().is_empty());
    assert_eq!(h.first().stage, Stage::Card);
}

#[test]
fn a_long_reply_opens_at_its_beginning() {
    let mut h = at_ease(80, 20);
    h.say("hello");
    h.say("/help all");
    let s = h.screen();
    assert!(
        s.contains("●  /help all") && s.contains("│  Commands"),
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
    let s = h.screen();
    assert!(
        s.contains("not sent yet. If you quit, 2 pieces of work pause"),
        "{s}"
    );
    // with nothing to lose it quits at once
    h.sent.at_sea.set(0);
    h.press(KeyCode::Esc);
    assert!(!h.ctrl('c'));
}

#[test]
fn a_message_can_have_several_lines() {
    let mut h = at_ease(100, 30);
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
    // back in the box as it was, though a question waits nearer the box
    h.press(KeyCode::Right);
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    assert!(h.sent.sent.borrow().is_empty());
    let s = h.screen();
    assert!(s.contains("› two") && s.contains("      with a tab"), "{s}");
    h.press(KeyCode::Esc);
    // or sent as it was
    h.press(KeyCode::Right);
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
    // that window died. Unlocked and not only closed: a process that another test starts just now
    // has the file open too, until it becomes the program it is for
    lock.unlock().unwrap();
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
    let hold = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(
        started_row(&s, "Sort the notes", "working").is_some(),
        "{s}"
    );
    assert!(!s.contains("Start it"), "{s}");
    // it hangs under its goal, not under the conversation
    h.go(View::Deck);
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
    drop(hold);
    // and whoever opens Theseus later finds it there
    h.tui = again(&h);
    let s = h.screen();
    assert!(started_row(&s, "Sort the notes", "done").is_some(), "{s}");
    assert!(
        s.contains("↳ Sort the notes · done") && s.contains("│  4 sorted"),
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
    let hold = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    h.tui.refresh();
    let s = h.screen();
    assert!(
        started_row(&s, "Plan the count", "<1 min").is_some() && !s.contains("parts"),
        "{s}"
    );
    talk.end(
        crew,
        serde_json::json!({ "reason": "concluded", "call": "c", "value": { "report": { "status": "done", "summary": "two steps" } } }),
    );
    drop(hold);
    h.tui.refresh();
    let s = h.screen();
    assert!(
        s.contains("│  two steps")
            && s.contains("it has 2 parts: 2 for you to start")
            && s.contains("Start its 2 parts"),
        "{s}"
    );
    assert!(!s.contains("working"), "{s}");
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
    // a commit hook was at two of the pages
    let planks = vec![Plank::World, Plank::Voyage];
    store.append(&Event::Tidied { planks }).unwrap();
    store.append(&Event::Launched { task: task.0 }).unwrap();
    let _hold = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    h.tui.refresh();
    let live = h.screen();
    h.tui = again(&h);
    let later = h.screen();
    for s in [live, later] {
        let agreed = row_of(&s, "What we agreed on");
        assert!(row_of(&s, "small salons") < agreed, "{s}");
        let work = started_row(&s, "Build a booking app", "working").unwrap();
        assert!(agreed < work, "{s}");
        let changed = "While I committed world.md and goals/first-goal.md, something";
        assert!(s.contains(changed), "{s}");
        assert!(s.contains("not signed in your name"), "{s}");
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
fn a_command_typed_while_a_question_is_talked_over_is_a_command() {
    let mut h = opened(120, 50);
    let open = h.fx.ids.open;
    let over = " Talk it over: ";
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
    assert!(s.contains(over) && !s.contains("› /dispatch"), "{s}");
    h.keys("/help");
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(s.contains("●  /help") && s.contains(over), "{s}");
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
    assert!(h.screen().contains(over));
    h.keys("/open work");
    h.press(KeyCode::Enter);
    assert_eq!(h.tui.view(), View::Deck);
    assert!(!h.screen().contains(over));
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
    let after = pictures_there(&mut h);
    let of = |inside| ["– ┌────┐", inside, "  │⣿⣿⣿⣿│", "  └────┘", "  A moon"];
    let under = |s: &str| rows_under(s, "Look:", 6)[1..].to_vec();
    assert_eq!(
        under(&before),
        of("  │dra…│").map(|row| row.replace('⣿', " "))
    );
    assert_eq!(under(&after), of("  │⣿⣿⣿⣿│"));
    for s in [&before, &after] {
        assert!(s.contains("Gone · gone.png · no such file"), "{s}");
        assert!(s.contains("Far · https://a.b/c.png · on the web"), "{s}");
    }
    assert_eq!(row_of(&before, "End"), row_of(&after, "End"));
}

/// The screen once no picture on it is still being read.
fn pictures_there(h: &mut Harness) -> String {
    let since = Instant::now();
    loop {
        h.tui.refresh_if_due();
        let s = text_without_links(&h.draw());
        if !s.contains("│dr") {
            return s;
        }
        assert!(since.elapsed() < Duration::from_secs(20), "{s}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `n` rows of the talk, without the thread, from the one below `words` on.
fn rows_under(screen: &str, words: &str, n: usize) -> Vec<String> {
    let rows = screen.lines().skip(row_of(screen, words) + 1).take(n);
    let rows = rows.map(|row| row.trim().strip_prefix('│').unwrap_or_default());
    rows.map(|row| row.strip_prefix("  ").unwrap_or(row).to_owned())
        .collect()
}

/// A white picture of so many pixels, to go with a message.
fn white(number: u32, (width, height): (u32, u32)) -> NewAttachment {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::GrayImage::from_pixel(width, height, image::Luma([255]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let bytes = bytes.into_inner();
    NewAttachment {
        number,
        name: format!("{number}.png"),
        media_type: "image/png".into(),
        width,
        height,
        path: None,
        original: Original {
            hash: theseus_ledger::content_hash(&bytes),
            media_type: "image/png".into(),
            size: bytes.len() as u64,
            width,
            height,
        },
        bytes,
    }
}

#[test]
fn pictures_sent_together_stand_side_by_side_in_frames_that_name_them() {
    let mut h = opened(100, 50);
    let talk = Talk::new(&h);
    let say = |words: &str, pictures: &[NewAttachment]| {
        talk.l
            .say_with(talk.id, words, None, pictures, None, &[])
            .unwrap()
    };
    let sizes = [(160, 40), (50, 60), (40, 20), (10, 20)];
    let four: Vec<_> = (1..).zip(sizes).map(|(n, size)| white(n, size)).collect();
    say("Compare these", &four);
    h.tui.refresh();
    let s = h.screen();
    assert_eq!(
        rows_under(&s, "Compare these", 6),
        [
            "┌ Image 1 ───────┐ ┌ 2 ──┐ ┌ 3 ─┐ ┌ 4 ┐",
            "│drawing…        │ │draw…│ │dra…│ │dr…│",
            "│                │ │     │ └────┘ └───┘",
            "└────────────────┘ │     │",
            "                   └─────┘",
            "",
        ]
    );
    // nothing moves when they are there
    let s = pictures_there(&mut h);
    assert_eq!(
        rows_under(&s, "Compare these", 6),
        [
            "┌ Image 1 ───────┐ ┌ 2 ──┐ ┌ 3 ─┐ ┌ 4 ┐",
            "│⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿│ │⣿⣿⣿⣿⣿│ │⣿⣿⣿⣿│ │⣿⣿ │",
            "│⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿│ │⣿⣿⣿⣿⣿│ └────┘ └───┘",
            "└────────────────┘ │⣿⣿⣿⣿⣿│",
            "                   └─────┘",
            "",
        ]
    );
    // the frame is as dim as the thread, its name too: the box is the brightest thing
    let buf = h.draw();
    let (x, y) = cell_of(&buf, "┌ Image 1");
    for at in [(x, y), (x + 2, y), (x, y + 1)] {
        assert_eq!(buf[at].style(), buf[(x - 3, y)].style());
    }
    // what does not fit beside the others goes on below them
    h.term = Terminal::new(TestBackend::new(40, 40)).unwrap();
    h.draw();
    let s = pictures_there(&mut h);
    assert_eq!(
        rows_under(&s, "Compare these", 9),
        [
            "┌ Image 1 ───────┐ ┌ 2 ──┐",
            "│⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿│ │⣿⣿⣿⣿⣿│",
            "│⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿│ │⣿⣿⣿⣿⣿│",
            "└────────────────┘ │⣿⣿⣿⣿⣿│",
            "                   └─────┘",
            "┌ 3 ─┐ ┌ 4 ┐",
            "│⣿⣿⣿⣿│ │⣿⣿ │",
            "└────┘ └───┘",
            "",
        ]
    );
    // one that cannot be shown says why in its place, and a wide one ends where the words do
    let mut three = [white(1, (1600, 40)), white(2, (50, 60)), white(3, (40, 20))];
    three[1].bytes = b"no picture".to_vec();
    say("And these", &three);
    h.term = Terminal::new(TestBackend::new(100, 50)).unwrap();
    h.tui.refresh();
    h.draw();
    let s = pictures_there(&mut h);
    let wide = |ends: [&str; 3], n| format!("{}{}{}", ends[0], ends[1].repeat(n), ends[2]);
    assert_eq!(
        rows_under(&s, "And these", 9),
        [
            &wide(["┌ Image 1 ", "─", "┐"], 73),
            &wide(["│", "⣿", "│"], 82),
            &wide(["│", "⣿", "│"], 82),
            &wide(["└", "─", "┘"], 82),
            "[Image 2: 2.png] · not a picture that can be drawn here",
            "┌ 3 ─┐",
            "│⣿⣿⣿⣿│",
            "└────┘",
            "",
        ]
    );
}

/// A question is Markdown like an answer. What a change would write is shown letter by letter:
/// nothing that is approved may hide behind how it is drawn.
#[test]
fn a_question_is_drawn_and_a_change_is_shown_as_it_is_written() {
    let mut h = opened(140, 50);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("What needs work?"), "This.");
    let e = talk.l.create_call_execution(run, "c1", &script()).unwrap();
    let body = "See **this** <!-- and that --> [here](https://a.b)\u{202e}.\n\n[c]: https://d.e\n";
    let text = format!("---\ntype: Goal\ntitle: Pears\n---\n\n{body}");
    talk.l
        .record_proposal(&NewProposal {
            execution: e,
            seq: 1,
            target: "goals/pears.md".into(),
            change: serde_json::json!({ "op": "create", "id": "goals/pears.md", "text": text }),
            rationale: "Pears are **ripe**\u{202e}".into(),
            sovereign: false,
            author: ProposalAuthor::Crew,
            base: None,
        })
        .unwrap();
    talk.l
        .park(e, 2, "Drop the `old` ones, **all** of them?", None, &[])
        .unwrap();
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("⚑  Drop the old ones, all of them?"), "{s}");
    assert!(s.contains("│  Pears are ripe"), "{s}");
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    let s = h.screen();
    let pane = words(&s);
    assert!(pane.contains("Pears are ripe⟨U+202E⟩"), "{s}");
    for written in [
        "+ See **this** <!-- and that -->",
        "[here](https://a.b)⟨U+202E⟩.",
        "+ [c]: https://d.e",
    ] {
        assert!(pane.contains(written), "{written}:\n{s}");
    }
}

/// A World's page that says nothing any more is told as broken, and no first goal is asked for.
#[test]
fn a_world_whose_page_says_nothing_is_no_project_without_a_goal() {
    let mut h = blank(80, 24);
    std::fs::write(h.fx.world.join("world.md"), "nothing of the kind\n").unwrap();
    h.tui.refresh();
    // where the page is stands in the sentence, so it breaks anywhere
    let s = h.screen().split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        s.contains("it no longer says what this project is for"),
        "{s}"
    );
    assert!(
        s.contains("bring it back from git") && !s.contains("first goal"),
        "{s}"
    );
}

// ── opened work ─────────────────────────────────────────────────────────────────

/// A call as the engine writes it: what it was asked stands in the journal as a hash.
fn call(l: &Ledger, id: ExecutionId, seq: u32, name: &str, args: &[serde_json::Value]) {
    let key = CallKey {
        name: name.into(),
        args_hash: theseus_ledger::args_hash(args),
    };
    l.commit_intent(id, seq, &key, Grade::Safe).unwrap();
}

fn step(talk: &Talk, crew: RunId, call: &str, code: &str) -> ExecutionId {
    let new = NewExecution {
        code: code.into(),
        ..script()
    };
    talk.l.create_call_execution(crew, call, &new).unwrap()
}

/// Work with a crew whose first steps are done.
fn worked(h: &Harness) -> (Talk, TaskId, RunId) {
    use serde_json::json;
    let (talk, task, crew) = under_way(h);
    talk.turn(crew, "I read the notes first.");
    let code = "for (const f of await fs.list('*.md')) await fs.read(f);\n\
                await sh('make test', { timeout: 9_000 });";
    let id = step(&talk, crew, "s2", code);
    call(&talk.l, id, 1, "fs.list", &[json!("*.md")]);
    let found = json!({ "ok": ["a.md", "b.md"] });
    talk.l.commit_done(id, 1, &found).unwrap();
    for (seq, name) in [(2, "a.md"), (3, "b.md")] {
        call(&talk.l, id, seq, "fs.read", &[json!(name)]);
        talk.l.commit_done(id, seq, &json!({ "ok": "x" })).unwrap();
    }
    let args = [json!("make test"), json!({ "timeout": 9000 })];
    call(&talk.l, id, 4, "sh", &args);
    let came = json!({ "ok": { "code": 2, "stdout": "one\ntwo tests failed\n", "stderr": "", "timedOut": false } });
    talk.l.commit_done(id, 4, &came).unwrap();
    talk.l
        .finish(
            id,
            theseus_ledger::Status::Done,
            &json!({ "completion": { "return": 1 } }),
        )
        .unwrap();
    (talk, task, crew)
}

/// The cursor is on the row of `title`, whatever the header says.
fn on_row(buf: &Buffer, title: &str) -> bool {
    // the panel, right of the column, may name the same work at the same height
    let end = match buf.area.width {
        w if w >= 156 => (w - 88) / 2 + 88,
        w => w,
    };
    let rows = text(buf);
    let mut rows = rows.lines().enumerate().skip(4);
    rows.any(|(y, row)| {
        let raised = |x: u16| buf[(x, y as u16)].bg != buf[(0, 0)].bg;
        let mut at = 0;
        let row = row.chars().take_while(|c| {
            at += unicode_width::UnicodeWidthChar::width(*c).unwrap_or(0);
            at <= usize::from(end)
        });
        let row: String = row.collect();
        // the second half of a wide letter has no look of its own
        row.contains(title) && (0..end).filter(|x| raised(*x)).count() > 20
    })
}

/// The cursor on the row of `title`, from the top of the list.
fn to_row(h: &mut Harness, title: &str) {
    h.press(KeyCode::Home);
    for _ in 0..60 {
        if on_row(&h.draw(), title) {
            return;
        }
        h.press(KeyCode::Down);
    }
    panic!("the cursor never came to {title}:\n{}", h.screen());
}

/// The row of `title` in Work, opened.
fn open_row(h: &mut Harness, title: &str) {
    h.go(View::Deck);
    to_row(h, title);
    h.press(KeyCode::Enter);
}

#[test]
fn work_opens_as_a_session_that_says_what_was_asked_and_done() {
    let mut h = at_ease(100, 40);
    let (_talk, task, _) = worked(&h);
    let _aboard = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    h.tui.refresh();
    open_row(&mut h, "Sort the notes");
    let s = h.screen();
    for said in [
        "You said: “Sort my notes”",
        "You started it",
        "I read the notes first.",
        "▸ looked through the files, read a.md, b.md, ran make test: ended with 2",
        " Stop it ",
        " Why ",
        "working",
    ] {
        assert!(s.contains(said), "{said}: {s}");
    }
    for id in ["task/", "exec/", "run/"] {
        assert!(!s.contains(id), "{id}: {s}");
    }
    assert!(!s.contains("two tests failed"), "{s}");

    // ↑ goes to the step, Enter shows all of it, and folds it again
    h.press(KeyCode::Up);
    h.press(KeyCode::Enter);
    let s = h.screen();
    assert!(
        s.contains("$ make test") && s.contains("two tests failed"),
        "{s}"
    );
    h.press(KeyCode::Enter);
    assert!(!h.screen().contains("two tests failed"));

    // Esc goes back to the same row
    h.press(KeyCode::Esc);
    let buf = h.draw();
    assert!(!text(&buf).contains("I read the notes first."));
    assert!(on_row(&buf, "Sort the notes"), "{}", text(&buf));
}

#[test]
fn opened_work_goes_on_live_and_ends_with_its_result() {
    use serde_json::json;
    let mut h = at_ease(100, 40);
    let (talk, task, crew) = worked(&h);
    let aboard = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    h.tui.refresh();
    open_row(&mut h, "Sort the notes");
    let id = step(&talk, crew, "s3", "await sh('make book')");
    call(&talk.l, id, 1, "sh", &[json!("make book")]);
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("Running make book"), "{s}");

    let came = json!({ "ok": { "code": 0, "stdout": "", "stderr": "", "timedOut": false } });
    talk.l.commit_done(id, 1, &came).unwrap();
    talk.l
        .finish(
            id,
            theseus_ledger::Status::Done,
            &json!({ "completion": { "return": 1 } }),
        )
        .unwrap();
    talk.turn(crew, "The book is built.");
    concluded(&talk, task, crew);
    drop(aboard);
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("ran make book") && !s.contains("Running"), "{s}");
    assert!(
        s.contains("The book is built.") && s.contains("All sorted"),
        "{s}"
    );
    assert!(s.contains("done ") && !s.contains(" Stop it "), "{s}");
}

#[test]
fn a_session_of_thousands_of_steps_reads_older_ones_as_one_scrolls() {
    let mut h = at_ease(100, 30);
    let (talk, _, crew) = under_way(&h);
    for n in 0..3000 {
        talk.turn(crew, &format!("word number {n}."));
    }
    h.tui.refresh();
    open_row(&mut h, "Sort the notes");
    let s = h.screen();
    assert!(
        s.contains("word number 2999.") && !s.contains("word number 1."),
        "{s}"
    );
    let mut seen = 3000;
    for _ in 0..1000 {
        let s = h.screen();
        let on: Vec<u32> = s
            .split("word number ")
            .skip(1)
            .filter_map(|w| w.split('.').next()?.parse().ok())
            .collect();
        // nothing is jumped over
        if let (Some(first), Some(last)) = (on.first(), on.last()) {
            assert!(*last + 1 >= seen, "{last} after {seen}: {s}");
            seen = *first;
        }
        if s.contains("You said: “Sort my notes”") {
            return;
        }
        h.press(KeyCode::PageUp);
    }
    panic!("the beginning never came:\n{}", h.screen());
}

#[test]
fn every_view_says_what_it_holds_and_opens_its_rows_with_enter() {
    for (w, ht) in [(80, 24), (120, 40), (200, 55)] {
        let mut h = opened(w, ht);
        let (talk, _, _) = under_way(&h);
        let run = talk.answer(talk.say("And this"), "Yes.");
        let title =
            "모든 요리법에 미터법 단위를 더하고 장보기 목록과 색인에도 빠짐없이 똑같이 적기";
        talk.offer(run, "k1", title);
        talk.end(run, serde_json::json!({ "reason": "stop" }));
        h.tui.refresh();
        for (view, holds) in [
            (View::Deck, "Your goals, and what Theseus does for each"),
            (View::Log, "What happened, the newest last"),
            (View::World, "What Theseus knows about this project"),
        ] {
            h.go(view);
            h.press(KeyCode::Down);
            if view == View::World {
                // past the heading of the next kind
                h.press(KeyCode::Down);
            }
            let list = h.screen();
            assert!(list.contains(holds), "{w}×{ht}: {list}");
            assert!(list.contains("Enter open"), "{w}×{ht}: {list}");
            // the page is as wide as the header and the box
            let edge = |has: &str| {
                let row = list.lines().nth(row_of(&list, has)).unwrap();
                row.find(|c: char| c != ' ').unwrap()
            };
            assert_eq!(edge("────"), edge("┏━"), "{w}×{ht}: {list}");
            h.press(KeyCode::Enter);
            let page = h.screen();
            assert!(page.contains("Esc back"), "{w}×{ht}: {page}");
            assert!(!page.contains(holds), "{w}×{ht}: {page}");
            h.press(KeyCode::Esc);
            // but for the seconds that work goes on, and for what is no news any more
            let still = |s: &str| {
                s.replace(|c: char| c.is_ascii_digit(), "")
                    .replace('•', " ")
            };
            assert_eq!(still(&h.screen()), still(&list), "the same place");
        }
        // a long title is read whole, and its state stands beside it in words
        h.go(View::Deck);
        to_row(&mut h, "모든 요리법에");
        let s = h.screen();
        assert!(words(&s).contains("똑같이 적기"), "{w}×{ht}: {s}");
        let row = s.lines().nth(row_of(&s, "▒ 모든")).unwrap();
        assert!(row.contains("not started"), "{w}×{ht}: {s}");
        assert!(s.contains(" Start it   Not yet "), "{w}×{ht}: {s}");
        assert!(!s.contains("Your talk"), "{w}×{ht}: {s}");
    }
}

#[test]
fn the_cursor_stays_on_its_row_when_other_work_begins() {
    let mut h = at_ease(120, 40);
    let (talk, ..) = under_way(&h);
    h.tui.refresh();
    h.go(View::Deck);
    assert!(on_row(&h.draw(), "Sort the notes"), "{}", h.screen());
    let run = talk.answer(talk.say("Plums"), "Yes.");
    let other = talk.offer(run, "k1", "Count the plums");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    talk.l.decide_offer(other, true).unwrap();
    let crew = talk.l.create_run(&talk.run(other)).unwrap();
    talk.script(crew, "s1");
    let _aboard = Hold::take(&h.fx.ledger, &other).unwrap().unwrap();
    h.tui.refresh();
    let buf = h.draw();
    let s = text(&buf);
    assert!(
        row_of(&s, "█ Count the plums") < row_of(&s, "▒ Sort the notes"),
        "{s}"
    );
    assert!(on_row(&buf, "Sort the notes"), "{s}");
}

/// What happened is told in the words of then: a rule replaced twice, a goal that was renamed and
/// then dropped, and a page that is gone keep the names they had.
#[test]
fn the_past_is_told_by_the_names_of_then() {
    const RULE: &str = "always/rule-1.md";
    const SHIP: &str = "goals/ship.md";
    let mut h = harness(130, 60);
    let rule = |said: &str| {
        format!("---\ntype: Way\ntitle: {said}\nstatus: stable\ntheseus:\n  said: {said}\n---\n")
    };
    let goal = |title: &str, status: &str| {
        format!(
            "---\ntype: Goal\ntitle: {title}\nstatus: {status}\ntheseus:\n  horizon: voyage\n  relations:\n    - {{rel: serves, to: epoch-maintenance.md}}\n---\n"
        )
    };
    std::fs::create_dir_all(h.fx.world.join("always")).unwrap();
    let day = |hour: u32| format!("2026-02-03T{hour:02}:00:00Z");
    let changes = [
        (RULE, rule("only one emoji"), "creation"),
        (SHIP, goal("Ship it", "stable"), "creation"),
        (RULE, rule("two are fine"), "update"),
        (RULE, rule("none at all"), "update"),
        (SHIP, goal("Sell it", "stable"), "update"),
        (SHIP, goal("Sell it", "deprecated"), "deprecation"),
    ];
    let dates: Vec<_> = (0..6).map(|i| day(8 + i)).collect();
    let subjects: Vec<_> = (changes.iter())
        .map(|(page, _, verb)| format!("canon: {verb} {page}"))
        .collect();
    let all: Vec<_> = (changes.iter().zip(&dates).zip(&subjects))
        .map(|(((page, text, _), date), subject)| {
            (date.as_str(), subject.as_str(), *page, text.as_str())
        })
        .collect();
    keep_in_git(&h, &all);
    let git = |args: &[&str]| {
        let mut git = std::process::Command::new("git");
        let out = git.args(args).current_dir(&h.fx.world).output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    // the crew was told what the work is for while the goal had its first name
    let then = git(&["rev-parse", "HEAD~4"]);
    let talk = Talk::new(&h);
    let run = talk.answer(talk.say("Sell pears"), "I can.");
    let mut work = talk.work("Print the boxes", talk.id, None);
    work.serves = SHIP.into();
    let e = talk.script(run, "c1");
    work.created_by = Some((e, 1));
    let task = talk.l.create_task(&work).unwrap();
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    talk.l.decide_offer(task, true).unwrap();
    let crew = talk.l.create_run(&talk.run(task)).unwrap();
    let held = theseus_ledger::Held {
        commit: Some(then),
        rules: Vec::new(),
    };
    talk.l.hold_to(crew, &held).unwrap();
    std::fs::remove_file(h.fx.world.join(RULE)).unwrap();

    h.go(View::Log);
    h.settled("Feb 3 · ☀ day");
    while !h.screen().contains("Retired") {
        h.press(KeyCode::PageUp);
    }
    let s = h.screen();
    let lines = [
        "Added “only one emoji”",
        "Added “Ship it”",
        "Changed “two are fine”",
        "Changed “none at all”",
        "Changed “Sell it”",
        "Retired “Sell it”",
    ];
    let at: Vec<_> = lines.iter().map(|l| row_of(&s, l)).collect();
    assert!(at.is_sorted(), "{s}");

    h.submit(&format!("/history {RULE}"));
    let s = h.settled("Added “only one emoji”");
    assert!(
        s.contains("Changed “two are fine”") && s.contains("Changed “none at all”"),
        "{s}"
    );
    for _ in 0..2 {
        h.press(KeyCode::Down);
    }
    h.press(KeyCode::Enter);
    let s = h.settled("+ title: only one emoji");
    assert!(s.contains("Added “only one emoji”"), "{s}");
    h.press(KeyCode::Esc);
    h.press(KeyCode::Esc);

    // the work serves what it was given for, and what became of that is said
    h.submit(&format!("/why {task}"));
    let s = h.settled("It serves “Ship it”");
    let story = told(&s);
    assert!(
        story.contains(
            "◀ It serves “Ship it”, for “Halve the maintenance burden”, for “Theseus”, the purpose of this project. It was dropped since"
        ),
        "{story}"
    );
    assert!(!s.contains("serves Goal Sell it"), "{s}");
}

/// The box of opened work is about that work, and what is said and answered stands on its page.
#[test]
fn the_box_of_opened_work_talks_about_it() {
    let mut h = at_ease(100, 44);
    let (talk, task, crew) = worked(&h);
    let _aboard = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    h.tui.refresh();
    open_row(&mut h, "Sort the notes");
    let s = h.screen();
    let to = " To the crew of “Sort the notes” · it hears this after the step it is on ";
    assert!(s.contains(to), "{s}");
    // a title is cut where it no longer fits, and not a letter earlier
    let least = (60..100).find(|w| {
        h.term = Terminal::new(TestBackend::new(*w, 44)).unwrap();
        h.screen().contains(to)
    });
    let s = h.screen();
    assert!(s.contains(&format!("┏━{to}━┓")), "at {least:?}:\n{s}");
    h.term = Terminal::new(TestBackend::new(100, 44)).unwrap();
    // what is typed about it is not carried into the talk, and is there when one comes back
    h.keys("half a thou");
    h.press(KeyCode::F(1));
    let s = h.screen();
    assert!(
        !s.contains("half a thou") && !s.contains("To the crew"),
        "{s}"
    );
    assert!(s.contains("1 draft set aside"), "{s}");
    h.press(KeyCode::F(2));
    let s = h.screen();
    assert!(s.contains(to) && s.contains("half a thou"), "{s}");
    h.press(KeyCode::Esc);
    h.say("Leave out the old ones");
    assert_eq!(
        h.sent(),
        [Sent::About(task, "Leave out the old ones".into())]
    );
    // it ended meanwhile: Theseus answers, with a card
    talk.end(crew, serde_json::json!({ "reason": "stop" }));
    talk.l.set_task_status(task, TaskStatus::Partial).unwrap();
    let about = Some(theseus_ledger::Ref::Task(task));
    let said = talk
        .l
        .say(talk.id, "Leave out the old ones", about)
        .unwrap();
    let run = talk.begin(said);
    h.tui.refresh();
    let s = h.screen();
    let to = " To Theseus, about “Sort the notes” ";
    assert!(s.contains(to), "it stays: {s}");
    assert!(s.contains("●  You: Leave out the old ones"), "{s}");
    talk.turn(run, "I can begin it anew without them.");
    let anew = talk.offer(run, "c7", "Sort the new notes");
    let again = [option(
        &format!("/again {task}"),
        "Have it done again",
        "Try “Sort the notes” again",
    )];
    let card = talk.card(run, &again);
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    for told in [
        "I can begin it anew without them.",
        "◇  “Sort the new notes” · offered",
        "◇  Try “Sort the notes” again",
        " Start “Sort the new notes” ",
        " Have it done again ",
    ] {
        assert!(s.contains(told), "{told}: {s}");
    }
    h.answer(1);
    assert!(h.screen().contains("“Sort the new notes” · you started it"));
    h.answer(1);
    assert_eq!(
        h.sent(),
        [Sent::Decide(anew, true), Sent::Choose(card, Some(0))]
    );
    // the talk has it too, and says what it was about; and the box is the talk's again
    h.press(KeyCode::Esc);
    h.press(KeyCode::F(1));
    let s = h.screen();
    assert!(!s.contains("To Theseus, about"), "{s}");
    assert!(s.contains("about the work: Sort the notes"), "{s}");
}

/// A run hears what waits for it, as the loop has it hear.
fn hears(talk: &Talk, run: RunId) {
    let said = talk.l.append_session_heard(run, &[], None, |words| {
        let text = format!("they say {}", words[0].text);
        serde_json::json!({ "role": "user", "content": [{ "type": "text", "text": text }] })
    });
    assert!(said.unwrap().is_some());
}

/// PassedOn.tla `WhoseIsWhose`: the card, the page of the work and why each keep apart what they
/// said and what Theseus added, and lead back to the message.
#[test]
fn what_is_passed_on_from_the_talk_says_whose_words_are_whose() {
    let mut h = at_ease(100, 60);
    let (talk, task, crew) = worked(&h);
    let _aboard = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    let read = step(&talk, crew, "s3", "return await thread.talk();");
    call(&talk.l, read, 1, "thread.talk", &[]);
    let page = serde_json::json!({ "ok": { "offered": "talk/1", "entries": [] } });
    talk.l.commit_done(read, 1, &page).unwrap();
    let said = talk.say("Two groups are enough");
    let run = talk.answer(said, "Shall I tell its crew?");
    let quote = Quoted {
        words: "Two groups are enough".into(),
        message: said,
        pasted: false,
    };
    let added = "It is done when no note is in both groups.".to_owned();
    let tells = Tells {
        task,
        brief: Brief {
            said: vec![quote],
            added: vec![added],
        },
    };
    let card = talk.card(
        run,
        &[ActOption {
            note: Phrase::default(),
            tells: Some(tells),
            ..option("/tell", "Tell them", "Tell the crew of “Sort the notes”")
        }],
    );
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let in_order = |s: &str, lines: &[&str]| {
        let find = |line: &&str| s.find(*line).unwrap_or_else(|| panic!("{line}\n{s}"));
        assert!(lines.iter().map(find).is_sorted(), "{s}");
    };
    let shown = [
        "◇  Tell the crew of “Sort the notes”",
        "│  you said",
        "│  “Two groups are enough”",
        "│  Theseus also tells the crew",
        "│  • It is done when no note is in both groups.",
        " Tell them ",
        " Not now ",
    ];
    in_order(&h.screen(), &shown);
    h.press(KeyCode::Right);
    h.press(KeyCode::Enter);
    assert_eq!(h.sent().last(), Some(&Sent::Choose(card, Some(0))));

    h.tui.refresh();
    let s = h.screen();
    let shown = [
        "◆  Tell the crew of “Sort the notes”",
        "│  you said",
        "│  “Two groups are enough”",
        "│  Theseus also tells the crew",
        "│  • It is done when no note is in both groups.",
        "│  told",
    ];
    in_order(&s, &shown);
    assert!(!s.contains(" Tell them "), "{s}");

    hears(&talk, crew);
    h.tui.refresh();
    open_row(&mut h, "Sort the notes");
    let shown = [
        "▸ looked up the talk it came from",
        "●  Passed on from the talk",
        "│  you said",
        "│  “Two groups are enough”",
        "│  Theseus also tells the crew",
        "│  • It is done when no note is in both groups.",
        "│  heard at step 2",
    ];
    in_order(&h.screen(), &shown);

    let word = talk.l.told(task).unwrap()[0].word.id;
    h.say(&format!("/why {word}"));
    let s = h.screen();
    assert!(s.contains("You had this passed on to it"), "{s}");
    let shown = [
        "you sent it from a talk",
        &format!("“Two groups are enough” · {said}"),
        "added    It is done when no note is in both groups.",
        &format!("picked on {card}"),
    ];
    in_order(&s, &shown);
}

/// The line of work under way hides no word to its crew: what may be told to it stands whole in the
/// talk until it is picked, and after. It is an offer, so nothing counts it as waiting for an
/// answer. How far the word came stands on the page the line opens.
#[test]
fn the_line_of_work_hides_no_word_to_its_crew() {
    for (w, ht) in [(100, 40), (156, 40)] {
        let mut h = at_ease(w, ht);
        let (talk, task, crew) = worked(&h);
        let aboard = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
        h.tui.refresh();
        h.screen();
        let said = talk.say("Two groups are enough");
        let run = talk.answer(said, "Shall I tell its crew?");
        let words = "Two groups are enough".into();
        let quote = Quoted {
            words,
            message: said,
            pasted: false,
        };
        let brief = Brief {
            said: vec![quote],
            added: Vec::new(),
        };
        let tells = ActOption {
            note: Default::default(),
            tells: Some(Tells { task, brief }),
            ..option("/tell", "Tell them", "Tell the crew of “Sort the notes”")
        };
        talk.card(run, &[tells]);
        talk.end(run, serde_json::json!({ "reason": "stop" }));
        h.tui.refresh();
        let s = h.screen();
        let line = row_of(&s, "↳ Sort the notes · ");
        let card = row_of(&s, "◇  Tell the crew of “Sort the notes”");
        assert!(line < card, "{s}");
        assert!(row_of(&s, "│  “Two groups are enough”") > card);
        assert!(row_of(&s, " Tell them ") > card);
        for asks in ["Waiting for you", "F3 answer", "needs you"] {
            assert!(!s.contains(asks), "{s}");
        }

        h.press(KeyCode::Right);
        h.press(KeyCode::Enter);
        h.tui.refresh();
        let s = h.screen();
        assert!(s.contains("↳ Sort the notes · "), "{s}");
        let card = row_of(&s, "◆  Tell the crew of “Sort the notes”");
        assert!(row_of(&s, "│  “Two groups are enough”") > card);

        // no one has heard it yet, and the page says so
        open_row(&mut h, "Sort the notes");
        let s = h.screen();
        assert!(
            s.contains("sent · it hears this after the step it is on"),
            "{s}"
        );
        h.press(KeyCode::Esc);
        h.press(KeyCode::F(1));

        // it ended before it heard: the word comes back into the talk, under the line
        concluded(&talk, task, crew);
        drop(aboard);
        h.tui.refresh();
        let s = h.screen();
        let line = started_row(&s, "Sort the notes", "done").unwrap();
        let to = "to the crew of “Sort the notes”, which ended before it answered";
        assert!(line < row_of(&s, to), "{s}");
    }
}

/// The question before yolo stands between the line and the box, and beside the panel. Where the
/// two leave the talk too little, what is under way is told in the header.
#[test]
fn what_is_under_way_and_the_question_before_yolo_have_rows_of_their_own() {
    let sizes = [
        (156, 40, "beside"),
        (100, 30, "above"),
        (80, 24, "above"),
        (60, 20, "header"),
        (40, 24, "header"),
    ];
    for (w, ht, place) in sizes {
        let mut h = at_ease(w, ht);
        h.sent.mode.set(Some(Mode::Auto));
        *h.sent.yolo.borrow_mut() = Some(yolo_card());
        let (_talk, task, _) = worked(&h);
        let _aboard = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
        h.tui.refresh();
        let told = "█  Sort the notes · <1 min";
        let said = |s: &str| s.replace(" · Thinking", "");
        let s = said(&h.screen());
        assert_eq!(s.contains(told), w < 156, "{s}");
        h.press(KeyCode::BackTab);
        let s = said(&h.screen());
        let asks = row_of(&s, "◇  Start all work without asking");
        assert!(
            started_row(&s, "Sort the notes", "<1 min").unwrap() < asks,
            "{s}"
        );
        assert!(row_of(&s, "Switch to yolo") < row_of(&s, "Talk to Theseus"));
        let head = row_of(&s, "────");
        match place {
            "beside" => assert!(row_of(&s, "█ Sort the notes   ") < asks, "{s}"),
            "above" => assert_eq!(row_of(&s, told) + 2, asks, "{s}"),
            _ => assert!(row_of(&s, "1 working") < head && !s.contains(told), "{s}"),
        }
        // the panel has it as its heading
        let counts = s.lines().position(|l| l.contains("1 working"));
        assert_eq!(counts.is_some(), place != "above", "{s}");
        assert_eq!(counts.is_some_and(|y| y < head), place == "header", "{s}");
    }
}

/// TalkBehind.tla: the page of a piece of work leads to the place in the talk it came from, and
/// back; also when the talk went on, and when another is open by now.
#[test]
fn the_page_of_work_leads_to_the_talk_it_came_from_and_back() {
    for (w, rows) in [(60, 20), (100, 30)] {
        let mut h = at_ease(w, rows);
        let talk = Talk::new(&h);
        let turn = |said: &str, answer: &str| {
            let run = talk.answer(talk.say(said), answer);
            talk.end(run, serde_json::json!({ "reason": "stop" }));
        };
        for n in 1..=45 {
            turn(&format!("Early thought {n}"), &format!("Early answer {n}"));
        }
        let run = talk.answer(talk.say("Sort my notes by month"), "I offer it.");
        let task = talk.offer(run, "c1", "Sort the notes");
        talk.end(run, serde_json::json!({ "reason": "stop" }));
        for n in 1..=45 {
            turn(&format!("Later thought {n}"), &format!("Later answer {n}"));
        }
        talk.l.decide_offer(task, true).unwrap();
        // another talk by now
        talk.l.open_conversation("Talk", "world.md").unwrap();
        h.tui.refresh();
        open_row(&mut h, "Sort the notes");
        let line = "▸ From the talk · ";
        let s = h.screen();
        assert!(row_of(&s, line) < 8, "{s}");
        assert!(s.contains(": “Sort my notes by month”"), "{s}");
        // ↑ from the first row leads to it, and so does the last →
        for key in [KeyCode::Up, KeyCode::Right] {
            for _ in 0..12 {
                if h.screen().contains("Enter open it") {
                    break;
                }
                h.press(key);
            }
            let s = h.screen();
            assert!(s.contains("Enter open it"), "{key}: {s}");
            h.press(KeyCode::Enter);
            let s = h.screen();
            assert!(s.contains("The talk that “Sort the notes” came"), "{s}");
            let at = row_of(&s, "●  You: Sort my notes by month");
            assert!(at < 8, "{s}");
            assert!(s.contains("◆  Offered here"), "{s}");
            assert!(row_of(&s, "●  You: Later thought 1") > at, "{s}");
            assert!(!s.contains("Early"), "{s}");
            h.press(KeyCode::Esc);
            assert!(h.screen().contains(line), "{}", h.screen());
        }

        // it is read whole, from there to both ends, each thing once and in order
        h.press(KeyCode::Up);
        h.press(KeyCode::Enter);
        let read = |h: &mut Harness, key: KeyCode, end: &str| {
            let mut seen = String::new();
            for _ in 0..400 {
                let s = h.screen();
                seen += &s;
                if s.contains(end) {
                    return seen;
                }
                h.press(key);
            }
            panic!("{end} never came: {}", h.screen());
        };
        let up = read(&mut h, KeyCode::PageUp, "Early thought 1 ");
        assert!((1..=45).all(|n| up.contains(&format!("Early thought {n} "))));
        let down = read(&mut h, KeyCode::PageDown, "Later answer 45");
        assert!((1..=45).all(|n| down.contains(&format!("Later thought {n} "))));
        for (key, end) in [
            (KeyCode::Home, "Early thought 1 "),
            (KeyCode::End, "Later answer 45"),
        ] {
            h.press(KeyCode::Esc);
            h.press(KeyCode::Up);
            h.press(KeyCode::Enter);
            h.press(key);
            assert!(h.screen().contains(end), "{}", h.screen());
        }

        // the same by a line, or by what Theseus offers to look at; Esc goes back to the talk
        h.press(KeyCode::Esc);
        h.press(KeyCode::Esc);
        h.press(KeyCode::F(1));
        h.say(&format!("/talk {task}"));
        assert!(h.screen().contains("◆  Offered here"));
    }
}

/// What was ordered has no talk behind it, and its page promises none.
#[test]
fn work_that_was_ordered_leads_to_no_talk() {
    let mut h = at_ease(100, 30);
    let talk = Talk::new(&h);
    let task = talk.l.order_task(
        talk.id,
        "Count the pears",
        "goals/voyage-hygiene.md",
        "crew",
    );
    let task = task.unwrap();
    h.tui.refresh();
    open_row(&mut h, "Count the pears");
    assert!(!h.screen().contains("From the talk"), "{}", h.screen());
    h.say(&format!("/talk {task}"));
    assert!(
        h.screen().contains("It was not offered in a talk"),
        "{}",
        h.screen()
    );
}

/// Words.tla: how far a word came stands under it, on the page where it was said.
#[test]
fn a_word_to_the_crew_shows_how_far_it_came() {
    let mut h = at_ease(100, 50);
    let (talk, task, crew) = worked(&h);
    let aboard = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
    h.tui.refresh();
    open_row(&mut h, "Sort the notes");
    h.say("음악을 더 차분하게 해줘");
    assert_eq!(
        h.sent(),
        [Sent::About(task, "음악을 더 차분하게 해줘".into())]
    );
    talk.l.say_to(task, "음악을 더 차분하게 해줘", &[]).unwrap();
    h.tui.refresh();
    let under = |s: &str, of: &str| {
        let rows: Vec<String> = s.lines().map(words).collect();
        let row = rows.iter().position(|row| row.contains(of));
        rows[row.unwrap_or_else(|| panic!("no {of}: {s}")) + 1].clone()
    };
    let s = h.screen();
    let state = under(&s, "You: 음악을");
    assert!(
        state.contains("sent · it hears this after the step it is on"),
        "{s}"
    );
    hears(&talk, crew);
    h.tui.refresh();
    let s = h.screen();
    assert!(under(&s, "You: 음악을").contains("heard at step 2"), "{s}");
    talk.turn(crew, "네, 템포를 낮출게요.");
    h.tui.refresh();
    let s = words(&h.screen());
    assert!(s.find("heard at step 2") < s.find("템포를"), "{s}");

    // the last word comes too late: it says so, and Theseus has it
    talk.l.say_to(task, "And add a drum", &[]).unwrap();
    talk.end(
        crew,
        serde_json::json!({ "reason": "ended", "value": { "report": {
            "status": "done", "summary": "It is calmer.", "evidence": [] } } }),
    );
    talk.l.set_task_status(task, TaskStatus::Done).unwrap();
    drop(aboard);
    h.tui.refresh();
    let s = h.screen();
    let state = under(&s, "You: And add a drum");
    assert!(
        state.contains("not heard: it had finished. Theseus answers"),
        "{s}"
    );
    assert_eq!(s.matches("And add a drum").count(), 2, "{s}");
    assert!(s.contains("│  Theseus, to “And add a drum”"), "{s}");
    assert!(s.contains("waits for its answer"), "{s}");
    h.tui.refresh();
    assert_eq!(h.sent(), [Sent::AnswerLeft], "once, and nobody asks for it");
    let passed = talk.l.told(task).unwrap()[1].passed.unwrap();
    let run = talk.answer(passed, "I can offer that as new work.");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    h.tui.refresh();
    let s = h.screen();
    assert!(s.contains("I can offer that as new work."), "{s}");
    assert!(
        s.contains(" To Theseus, about “Sort the notes” "),
        "nobody is at work: {s}"
    );
    h.press(KeyCode::Esc);
    h.press(KeyCode::F(1));
    let s = h.screen();
    let to = "to the crew of “Sort the notes”, which ended before it answered";
    assert!(under(&s, "And add a drum").contains(to), "{s}");
}

/// Its result stands where the work ended: what was said before is above it, what was said since
/// below. Work tried again has a page and a result of its own.
#[test]
fn a_result_stands_between_what_was_said_before_the_end_and_after_it() {
    let later = || std::thread::sleep(std::time::Duration::from_millis(3));
    let ends = |talk: &Talk, run: RunId, status: &str, said: &str| {
        later();
        let report = serde_json::json!({ "status": status, "summary": said });
        let stop = serde_json::json!({ "reason": "concluded", "call": "c", "value": { "report": report } });
        talk.end(run, stop);
        later();
    };
    let talks = |talk: &Talk, task: TaskId, text: &str, answer: &str| {
        let said = talk.l.say(talk.id, text, Some(Ref::Task(task))).unwrap();
        let run = talk.answer(said, answer);
        talk.end(run, serde_json::json!({ "reason": "stop" }));
    };
    let in_order = |s: &str, said: &[&str]| {
        let at: Vec<_> = said.iter().map(|text| s.find(text)).collect();
        assert!(at.iter().all(Option::is_some), "{said:?} {at:?}: {s}");
        assert!(at.is_sorted(), "{said:?} {at:?}: {s}");
    };

    let mut h = at_ease(100, 70);
    let (talk, task, crew) = worked(&h);
    let id = talk.script(crew, "s9");
    wrote(&talk.l, id, 1, "notes/a.md", None, "one\n");
    later();
    talks(&talk, task, "How far is it?", "Half of it is done.");
    h.tui.refresh();
    open_row(&mut h, "Sort the notes");
    let s = h.screen();
    in_order(&s, &["You: How far is it?", "Half of it is done."]);
    assert!(!s.contains("notes/a.md  "), "it goes on: {s}");
    talk.l.say_to(task, "Keep the dates", &[]).unwrap();
    ends(&talk, crew, "failed", "Two notes have no date.");
    talk.l.set_task_status(task, TaskStatus::Failed).unwrap();
    let passed = talk.l.told(task).unwrap()[0].passed.unwrap();
    let run = talk.answer(passed, "Another try will keep them.");
    talk.end(run, serde_json::json!({ "reason": "stop" }));
    talks(&talk, task, "Which two?", "The two oldest ones.");
    h.tui.refresh();
    let first = [
        "Half of it is done.",
        "You: Keep the dates",
        "not heard: it had finished",
        "✗  Two notes have no date.",
        "notes/a.md  ",
        "Theseus, to “Keep the dates”",
        "Another try will keep them.",
        "You: Which two?",
        "The two oldest ones.",
        "Try again",
    ];
    let s = h.screen();
    in_order(&s, &first);
    assert_eq!(s.matches("Two notes have no date.").count(), 1, "{s}");

    let next = talk.l.try_again(task, false).unwrap();
    h.tui.refresh();
    in_order(&h.screen(), &first[..first.len() - 1]);
    // the second try: its first crew could not go on, and the next one ended it
    let run = talk.l.create_run(&talk.run(next)).unwrap();
    talk.turn(run, "I look at the oldest first.");
    let stop = serde_json::json!({ "reason": "error", "message": "HTTP 529: overloaded" });
    talk.end(run, stop);
    later();
    talks(&talk, next, "Still there?", "Another crew takes over.");
    later();
    let run = talk.l.create_run(&talk.run(next)).unwrap();
    talk.turn(run, "I go on from there.");
    ends(&talk, run, "done", "All of them have a date.");
    talk.l.set_task_status(next, TaskStatus::Done).unwrap();
    later();
    talks(&talk, next, "Thank you", "You are welcome.");
    h.tui.refresh();
    h.press(KeyCode::Esc);
    open_row(&mut h, "░ Sort the notes");
    let s = h.screen();
    in_order(
        &s,
        &[
            "I look at the oldest first.",
            "You: Still there?",
            "It began once more",
            "I go on from there.",
            "░  All of them have a date.",
            "You: Thank you",
            "You are welcome.",
        ],
    );
    assert!(!s.contains("Two notes have no date."), "{s}");
}

/// More was said since the end than is read at a time: the result is there once one is back at it.
#[test]
fn a_result_far_above_is_met_on_the_way_back() {
    let mut h = at_ease(100, 30);
    let (talk, task, crew) = under_way(&h);
    talk.turn(crew, "I read the notes first.");
    concluded(&talk, task, crew);
    std::thread::sleep(std::time::Duration::from_millis(3));
    for n in 0..200 {
        let about = Some(Ref::Task(task));
        let said = talk.l.say(talk.id, &format!("question {n}."), about);
        let run = talk.answer(said.unwrap(), "Yes.");
        talk.end(run, serde_json::json!({ "reason": "stop" }));
    }
    h.tui.refresh();
    open_row(&mut h, "Sort the notes");
    let mut seen = Vec::new();
    for _ in 0..200 {
        let s = h.screen();
        for row in s.lines().rev().map(words) {
            let new = row.contains("You: question ") || row.contains("░ All sorted");
            if new && !seen.contains(&row) {
                seen.push(row);
            }
        }
        if s.contains("You said: “Sort my notes”") {
            assert_eq!(seen.len(), 201, "{seen:?}");
            assert!(seen[200].contains("░ All sorted"), "{seen:?}");
            assert!(s.contains("I read the notes first."), "{s}");
            return;
        }
        h.press(KeyCode::PageUp);
    }
    panic!("the beginning never came:\n{}", h.screen());
}

/// A part's page has what was said to the whole, where its crew heard it; and the whole says which
/// part heard it.
#[test]
fn a_word_to_the_whole_stands_on_the_page_of_the_part_that_heard_it() {
    let mut h = at_ease(110, 50);
    let (talk, task, crew) = worked(&h);
    let by = talk.script(crew, "plan");
    let part = talk.work("Sort the old notes", task, Some((by, 1)));
    let part = talk.l.create_task(&part).unwrap();
    talk.l.set_task_status(part, TaskStatus::Active).unwrap();
    let run = talk.l.create_run(&talk.run(part)).unwrap();
    talk.turn(run, "I begin with the oldest.");
    talk.l.say_to(task, "Keep the dates", &[]).unwrap();
    hears(&talk, run);
    h.tui.refresh();
    open_row(&mut h, "Sort the notes");
    let s = h.screen();
    assert!(s.contains("●  You: Keep the dates"), "{s}");
    assert!(s.contains("heard by “Sort the old notes” at step 2"), "{s}");
    while !on_row(&h.draw(), "Part  Sort the old notes") {
        h.press(KeyCode::Up);
    }
    h.press(KeyCode::Enter);
    let s = h.screen();
    let said = "●  You, to all of “Sort the notes”: Keep the dates";
    assert!(s.contains(said) && s.contains("heard at step 2"), "{s}");
}

/// What a person may type while a crew is at work. All of it goes to the crew as it is, but for what
/// is very likely the answer to its question, which comes back to be picked; and nothing decides.
#[test]
fn ten_sentences_typed_into_work_under_way() {
    let sentences = [
        ("make the music calmer", true),
        ("why did you do that?", false),
        ("stop", true),
        ("yes", true),
        ("thanks, that looks good", true),
        ("음악을 더 차분하게 해줘", true),
        ("왜 그렇게 했어?", false),
        ("잠깐, 그 파일은 건드리지 마", true),
        ("does it hear me while it works?", false),
        ("Red", true),
    ];
    for (text, may_answer) in sentences {
        for asks in [false, true] {
            let mut h = at_ease(100, 50);
            let (talk, task, crew) = worked(&h);
            if asks {
                let exec = talk.script(crew, "ask");
                let options = ["Red".to_owned(), "Blue".to_owned()];
                talk.l
                    .park(exec, 1, "Which colour?", None, &options)
                    .unwrap();
            }
            let _aboard = Hold::take(&h.fx.ledger, &task).unwrap().unwrap();
            h.tui.refresh();
            open_row(&mut h, "Sort the notes");
            h.say(text);
            let to_crew = [Sent::About(task, text.into())];
            if !(asks && may_answer) {
                assert_eq!(h.sent(), to_crew, "{text}, {asks}");
                assert!(h.screen().contains("To the crew of"), "{text}");
                continue;
            }
            // it stands on the page, and is sent to nobody
            assert_eq!(h.sent(), [], "{text}");
            let s = words(&h.screen());
            assert!(s.contains(&format!("Your answer: “{text}”")), "{s}");
            assert!(
                s.contains(" Answer with this ") && s.contains(" Just talking "),
                "{s}"
            );
            h.answer(2);
            assert_eq!(h.sent(), to_crew, "{text}: it was talk");
            // the next one is no answer either
            h.say("and leave a note about it");
            assert_eq!(h.sent().len(), 1, "{text}");
            let s = h.screen();
            assert!(s.contains("its question still waits for your pick"), "{s}");
        }
    }
}

/// A goal says by when and by what sign it is reached; one that is over says how it ended, and
/// stands below the others.
#[test]
fn work_says_what_a_goal_aims_for_and_how_it_ended() {
    for (w, ht) in [(80, 40), (140, 50)] {
        let mut h = at_ease(w, ht);
        let goal = |name: &str, title: &str, more: &str| {
            let text = format!(
                "---\ntype: Goal\ntitle: {title}\nstatus: stable\ntheseus:\n  horizon: voyage\n{more}  relations:\n    - {{rel: serves, to: epoch-maintenance.md}}\n---\n\n{title}\n"
            );
            std::fs::write(h.fx.world.join("goals").join(name), text).unwrap();
        };
        let aim = "  due: 2027-01-31\n  measures: [the inbox is empty]\n";
        goal("a-pears.md", "Pears are sold", "  state: done\n");
        goal("b-plums.md", "Plums are sold", "  state: abandoned\n");
        goal("c-notes.md", "The notes are tidy", aim);
        h.tui.refresh();
        h.go(View::Deck);
        h.press(KeyCode::End);
        let s = h.screen();
        for told in [
            "The notes are tidy · nothing was started for it yet",
            "by 2027-01-31 · done when the inbox is empty",
            "Pears are sold · reached",
            "Plums are sold · dropped",
        ] {
            assert!(s.contains(told), "{w}×{ht} {told}: {s}");
        }
        assert!(
            row_of(&s, "The notes are tidy") < row_of(&s, "Pears are sold"),
            "{s}"
        );
        to_row(&mut h, "The notes are tidy");
        h.press(KeyCode::Enter);
        let s = h.screen();
        assert!(s.contains("for the next days · under way"), "{s}");
        // Knowledge says the same of a page that nobody vouched for
        for page in ["a-pears.md", "b-plums.md"] {
            let page = h.fx.world.join("goals").join(page);
            let text = std::fs::read_to_string(&page).unwrap();
            std::fs::write(&page, text.replace("status: stable", "status: draft")).unwrap();
        }
        h.tui.refresh();
        h.go(View::World);
        let mut told = String::new();
        for _ in 0..40 {
            told.push_str(&h.screen());
            h.press(KeyCode::Down);
        }
        for (title, word) in [("Pears are sold", "reached"), ("Plums are sold", "dropped")] {
            let row = told.lines().find(|l| l.contains(title)).unwrap_or_default();
            assert!(row.contains(word) && !row.contains("draft"), "{row}");
        }
    }
}

/// History with the cursor on an entry that cites `n` calls.
fn citing(w: u16, ht: u16, n: u32) -> Harness {
    let mut h = opened(w, ht);
    let l = Ledger::open(&h.fx.ledger).unwrap();
    let dream = h.fx.ids.dream;
    l.append_log(&NewLogEntry {
        execution: dream,
        seq: 2,
        watch: "night".into(),
        kind: "event".into(),
        text: "Replayed what was done.".into(),
        template: None,
        cites: (1..=n).map(|k| Ref::Call(dream, k)).collect(),
        signer: "herald (deep)".into(),
        dream: true,
        corrects: None,
    })
    .unwrap();
    h.tui = again(&h);
    h.go(View::Log);
    h.press(KeyCode::End);
    h.draw();
    h
}

/// The rows from the sentence of that entry to who signed it.
fn cited_rows(h: &mut Harness) -> Vec<String> {
    let s = h.screen();
    let from = s.lines().skip(row_of(&s, "Replayed what was done."));
    let mut out = Vec::new();
    for line in from {
        out.push(line.trim_end().to_owned());
        if line.contains("— herald") {
            return out;
        }
    }
    panic!("nobody signed:\n{s}");
}

/// What stands reversed: the citation Enter opens.
fn chosen(h: &mut Harness) -> String {
    let buf = h.draw();
    let cells = buf.area.positions();
    let cells = cells.filter(|p| buf[*p].bg == Color::Rgb(0xee, 0xf1, 0xf6));
    cells.map(|p| buf[p].symbol().to_owned()).collect()
}

#[test]
fn one_or_two_citations_show_as_they_are() {
    for (w, ht) in [(40, 20), (80, 24), (200, 50)] {
        for n in [1, 2] {
            let mut h = citing(w, ht, n);
            let rows = cited_rows(&mut h).join("\n");
            assert_eq!(rows.matches("[exec/").count(), n as usize, "{rows}");
            assert!(!rows.contains("records"), "{rows}");
            assert!(!h.screen().contains("Ctrl+O"), "nothing to unfold");
            let before = h.screen();
            h.ctrl('o');
            assert_eq!(before, h.screen());
        }
    }
}

#[test]
fn a_few_citations_that_fit_on_the_row_all_show() {
    let mut h = citing(120, 40, 5);
    let rows = cited_rows(&mut h);
    assert_eq!(rows.len(), 2, "{rows:#?}");
    assert_eq!(rows[1].matches("[exec/").count(), 5, "{rows:#?}");
    assert!(!h.screen().contains("Ctrl+O"));
    // and fold where they do not
    let mut h = citing(40, 20, 5);
    let rows = cited_rows(&mut h);
    let on: Vec<_> = rows.iter().filter(|r| r.contains("[exec/")).collect();
    assert_eq!(on.len(), 1, "{rows:#?}");
    assert!(on[0].contains("… 5 records"), "{rows:#?}");
}

#[test]
fn many_citations_take_one_row_until_they_are_unfolded() {
    for (w, ht) in [(40, 12), (40, 24), (60, 20), (80, 24), (120, 40), (240, 70)] {
        let mut h = citing(w, ht, 289);
        let folded = cited_rows(&mut h);
        let on: Vec<_> = folded.iter().filter(|r| r.contains("[exec/")).collect();
        assert_eq!(on.len(), 1, "{w}x{ht}: {folded:#?}");
        assert!(on[0].contains("… 289 records  Ctrl+O"), "{folded:#?}");
        assert!(h.screen().contains("Ctrl+O unfold"), "{}", h.screen());
        let shown = on[0].matches("[exec/").count();

        // → stops at the last that shows
        for _ in 0..shown + 3 {
            h.press(KeyCode::Right);
        }
        let dream = h.fx.ids.dream;
        assert_eq!(chosen(&mut h), format!("[{dream}#{shown}]"));
        assert_eq!(cited_rows(&mut h), folded, "nothing moves");

        h.ctrl('o');
        let open = cited_rows(&mut h);
        assert!(open.len() * 2 <= usize::from(ht), "{w}x{ht}: {open:#?}");
        assert!(open[1].contains(&format!("record {shown} of 289")));
        assert!(h.screen().contains("Ctrl+O fold"), "{}", h.screen());
        assert_eq!(chosen(&mut h), format!("[{dream}#{shown}]"));

        // each of them comes under the cursor, in sight
        for k in shown + 1..=289 {
            h.press(KeyCode::Right);
            assert_eq!(chosen(&mut h), format!("[{dream}#{k}]"), "{w}x{ht}");
        }
        h.press(KeyCode::Right);
        let last = cited_rows(&mut h);
        assert_eq!(last.len(), open.len(), "it keeps its height");
        assert!(last[1].contains("record 289 of 289"), "{last:#?}");
        // and by rows
        h.press(KeyCode::Up);
        assert_ne!(chosen(&mut h), format!("[{dream}#289]"));
        h.press(KeyCode::Down);
        assert_eq!(cited_rows(&mut h).len(), open.len());

        // folded again, the cursor is on one that shows
        h.ctrl('o');
        assert_eq!(cited_rows(&mut h), folded);
        assert_eq!(chosen(&mut h), format!("[{dream}#{shown}]"));
    }
}

#[test]
fn an_unfolded_citation_opens_and_esc_folds_before_it_leaves() {
    let mut h = citing(100, 40, 289);
    let dream = h.fx.ids.dream;
    h.ctrl('o');
    for _ in 0..40 {
        h.press(KeyCode::Right);
    }
    h.press(KeyCode::Enter);
    assert!(
        h.screen().contains(&format!("{dream}#41")),
        "{}",
        h.screen()
    );
    h.press(KeyCode::Esc);
    assert_eq!(chosen(&mut h), format!("[{dream}#41]"), "back where it was");
    h.press(KeyCode::Esc);
    assert_eq!(h.tui.view(), View::Log);
    assert!(cited_rows(&mut h)[1].contains("… 289 records"));
    // another entry begins folded, and so does this one when it is come back to
    h.ctrl('o');
    h.press(KeyCode::Home);
    h.press(KeyCode::End);
    assert!(cited_rows(&mut h)[1].contains("… 289 records"));
    // a window made smaller leaves the cursor on what shows
    for _ in 0..9 {
        h.press(KeyCode::Right);
    }
    h.term = Terminal::new(TestBackend::new(40, 20)).unwrap();
    assert_eq!(chosen(&mut h), format!("[{dream}#1]"));
    h.press(KeyCode::Esc);
    assert_eq!(h.tui.view(), View::Chat);
    // all of them are still on record
    let l = Ledger::open(&h.fx.ledger).unwrap();
    let kept = l.logbook(None).unwrap();
    assert_eq!(kept.last().unwrap().cites.len(), 289);
}
