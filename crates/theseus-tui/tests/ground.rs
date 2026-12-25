//! What gives way under an open bridge, and what becomes of the words typed meanwhile.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use theseus_ledger::{EntryId, PetitionId};
use theseus_tui::{Bridge, Reply, Trouble, Tui, TuiOptions};

const WORLD: &str = "---
type: World
title: Pears
status: stable
theseus:
  vision: Keep the pears in order.
---
";

#[derive(Clone, Default)]
struct Engine {
    trouble: Rc<RefCell<Option<Trouble>>>,
    /// Trouble that is found only once something was refused.
    hidden: Rc<RefCell<Option<Trouble>>>,
    sent: Rc<RefCell<Vec<String>>>,
}

impl Bridge for Engine {
    fn submit(&mut self, line: &str) -> Reply {
        if self.hidden.borrow().is_some() {
            return Err("ledger: it is read-only".into());
        }
        self.sent.borrow_mut().push(line.to_owned());
        Ok(String::new())
    }
    fn answer_petition(&mut self, _: PetitionId, _: &str) -> Reply {
        Ok(String::new())
    }
    fn request_correction(&mut self, _: EntryId, _: &str) -> Reply {
        Ok(String::new())
    }
    fn ground(&mut self, doubt: bool) -> Option<Trouble> {
        let mut trouble = self.trouble.borrow_mut();
        if doubt || trouble.is_some() && self.hidden.borrow().is_some() {
            trouble.clone_from(&self.hidden.borrow());
        }
        trouble.clone()
    }
}

struct Screen {
    engine: Engine,
    tui: Tui,
    term: Terminal<TestBackend>,
    _dir: tempfile::TempDir,
}

fn open() -> Screen {
    let dir = tempfile::tempdir().unwrap();
    let world = dir.path().join("world");
    std::fs::create_dir(&world).unwrap();
    std::fs::write(world.join("world.md"), WORLD).unwrap();
    let engine = Engine::default();
    let ledger = dir.path().join("none.sqlite");
    let mut opts = TuiOptions::new(ledger, world, Box::new(engine.clone()));
    opts.motion = false;
    Screen {
        engine,
        tui: Tui::new(opts).unwrap(),
        term: Terminal::new(TestBackend::new(100, 34)).unwrap(),
        _dir: dir,
    }
}

impl Screen {
    fn say(&mut self, line: &str) {
        for c in line.chars() {
            self.press(KeyCode::Char(c));
        }
        self.press(KeyCode::Enter);
    }
    fn press(&mut self, code: KeyCode) {
        assert!(self.tui.key(KeyEvent::new(code, KeyModifiers::NONE)));
    }
    fn shows(&mut self) -> String {
        self.term.draw(|f| self.tui.render(f)).unwrap();
        let b = self.term.backend().buffer();
        let row = |y| (0..b.area.width).map(|x| b[(x, y)].symbol()).collect();
        let rows: Vec<String> = (0..b.area.height).map(row).collect();
        rows.join("\n")
    }
    fn sent(&self) -> Vec<String> {
        self.engine.sent.borrow().clone()
    }
}

#[test]
fn words_wait_for_the_folder_and_go_out_once_it_is_back() {
    let mut s = open();
    *s.engine.trouble.borrow_mut() = Some(Trouble::Folder(PathBuf::from("/a/pears")));
    s.tui.refresh();
    let told = s.shows();
    for part in [
        "folder is gone: /a/pears",
        "only on the screen",
        "Put it back",
    ] {
        assert!(told.contains(part), "{part}:\n{told}");
    }
    s.say("sort them");
    let told = s.shows();
    assert!(told.contains("Your words wait in the box"), "{told}");
    assert!(told.contains("› sort them"), "{told}");
    assert_eq!(s.sent(), Vec::<String>::new());

    *s.engine.trouble.borrow_mut() = None;
    s.tui.refresh();
    s.tui.refresh();
    assert_eq!(s.sent(), ["sort them"], "once");
    let told = s.shows();
    assert!(
        !told.contains("folder is gone") && !told.contains("wait in"),
        "{told}"
    );
}

#[test]
fn words_that_were_changed_while_they_waited_are_not_sent_by_themselves() {
    let mut s = open();
    *s.engine.trouble.borrow_mut() = Some(Trouble::Full(PathBuf::from("/a")));
    s.tui.refresh();
    s.say("sort them");
    s.press(KeyCode::Char('!'));
    *s.engine.trouble.borrow_mut() = None;
    s.tui.refresh();
    assert_eq!(s.sent(), Vec::<String>::new());
    assert!(s.shows().contains("› sort them!"));
}

#[test]
fn a_refusal_that_the_ground_explains_is_told_once_and_in_plain_words() {
    let mut s = open();
    *s.engine.hidden.borrow_mut() = Some(Trouble::ReadOnly(PathBuf::from("/a/.theseus")));
    s.tui.refresh();
    s.say("sort them");
    let told = s.shows();
    assert!(told.contains("I may not write in /a/.theseus"), "{told}");
    assert!(
        told.contains("until now is kept. Nothing new is."),
        "{told}"
    );
    assert!(!told.contains("ledger:"), "{told}");
    assert!(told.contains("› sort them"), "{told}");
    *s.engine.hidden.borrow_mut() = None;
    *s.engine.trouble.borrow_mut() = None;
    s.tui.refresh();
    assert_eq!(s.sent(), ["sort them"]);
}

#[test]
fn the_talk_goes_on_without_git() {
    let mut s = open();
    *s.engine.trouble.borrow_mut() = Some(Trouble::GitGone(PathBuf::from("/a/.git")));
    s.tui.refresh();
    s.say("sort them");
    assert_eq!(s.sent(), ["sort them"]);
    assert!(s.shows().contains("Our talk goes on and is kept."));
}
