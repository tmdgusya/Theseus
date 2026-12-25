//! The line about fonts on the opening screen.

use std::cell::RefCell;
use std::rc::Rc;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use theseus_genesis::STARTER;
use theseus_ledger::{EntryId, PetitionId};
use theseus_tui::{Bridge, Fonts, Reply, Tui, TuiOptions};

#[derive(Clone, Default)]
struct Engine {
    says: Rc<RefCell<Option<Fonts>>>,
    picked: Rc<RefCell<Vec<bool>>>,
    sent: Rc<RefCell<Vec<String>>>,
}

impl Bridge for Engine {
    fn submit(&mut self, line: &str) -> Reply {
        self.sent.borrow_mut().push(line.to_owned());
        Ok(format!("heard: {line}"))
    }
    fn answer_petition(&mut self, _: PetitionId, _: &str) -> Reply {
        Ok(String::new())
    }
    fn request_correction(&mut self, _: EntryId, _: &str) -> Reply {
        Ok(String::new())
    }
    fn fonts(&mut self) -> Option<Fonts> {
        self.says.borrow().clone()
    }
    fn pick_fonts(&mut self, yes: bool) -> Reply {
        self.picked.borrow_mut().push(yes);
        *self.says.borrow_mut() =
            yes.then(|| Fonts::Busy("Fetching the fonts. You can go on.".into()));
        Ok(String::new())
    }
}

struct Screen {
    engine: Engine,
    tui: Tui,
    term: Terminal<TestBackend>,
    _dir: tempfile::TempDir,
}

fn offer() -> Fonts {
    Fonts::Offer {
        text: "Korean and symbols may show as boxes.".into(),
        short: "Boxes?".into(),
        yes: "Get a font".into(),
    }
}

fn open(w: u16, h: u16, says: Option<Fonts>) -> Screen {
    let dir = tempfile::tempdir().unwrap();
    let world = dir.path().join("world");
    std::fs::create_dir(&world).unwrap();
    std::fs::write(world.join("world.md"), STARTER).unwrap();
    let engine = Engine::default();
    *engine.says.borrow_mut() = says;
    let ledger = dir.path().join("none.sqlite");
    let mut opts = TuiOptions::new(ledger, world, Box::new(engine.clone()));
    opts.motion = false;
    Screen {
        engine,
        tui: Tui::new(opts).unwrap(),
        term: Terminal::new(TestBackend::new(w, h)).unwrap(),
        _dir: dir,
    }
}

impl Screen {
    fn press(&mut self, code: KeyCode) {
        assert!(self.tui.key(KeyEvent::new(code, KeyModifiers::NONE)));
    }

    fn says(&mut self, says: Option<Fonts>) {
        *self.engine.says.borrow_mut() = says;
        self.tui.refresh();
    }

    fn shows(&mut self) -> String {
        self.term.draw(|f| self.tui.render(f)).unwrap();
        let buf = self.term.backend().buffer();
        let row = |y| (0..buf.area.width).map(move |x| buf[(x, y)].symbol());
        (0..buf.area.height)
            .map(|y| row(y).collect::<String>().trim_end().to_owned() + "\n")
            .collect()
    }
}

#[test]
fn the_offer_takes_one_row_moves_nothing_and_is_whole_at_every_size() {
    for (w, h) in [(40, 12), (60, 16), (80, 24), (120, 40), (200, 50)] {
        let plain = open(w, h, None).shows();
        let mut s = open(w, h, Some(offer()));
        let shown = s.shows();
        assert!(
            shown.contains(" Get a font ") && shown.contains(" Not now"),
            "{shown}"
        );
        assert!(!shown.contains('…'), "{w}x{h}:\n{shown}");
        let other = |(a, b): &(&str, &str)| a != b;
        let changed: Vec<_> = plain.lines().zip(shown.lines()).filter(other).collect();
        assert_eq!(changed.len(), 1, "{changed:?}");
        assert!(changed[0].0.contains("Build a booking app"), "{changed:?}");
        // it goes, and the example is back
        s.says(None);
        assert_eq!(s.shows(), plain);
    }
}

#[test]
fn it_is_picked_with_the_arrows_and_enter_and_never_by_the_way() {
    let mut s = open(80, 24, Some(offer()));
    // → goes to the first example, as in every list of choices
    s.press(KeyCode::Right);
    assert!(s.shows().contains("› What can you do?"));
    s.press(KeyCode::Esc);
    s.press(KeyCode::Enter);
    assert_eq!(
        *s.engine.picked.borrow(),
        [false; 0],
        "the cursor was not on it"
    );
    for _ in 0..4 {
        s.press(KeyCode::Down);
    }
    assert!(s.shows().contains("› Korean and symbols"));
    assert!(s.shows().contains("←→ choose"));
    s.press(KeyCode::Right);
    s.press(KeyCode::Enter);
    assert_eq!(*s.engine.picked.borrow(), [false]);
    assert!(!s.shows().contains("Not now"));

    let mut s = open(80, 24, Some(offer()));
    s.press(KeyCode::Down);
    s.press(KeyCode::Down);
    s.press(KeyCode::Down);
    s.press(KeyCode::Right);
    s.press(KeyCode::Left);
    s.press(KeyCode::Enter);
    assert_eq!(*s.engine.picked.borrow(), [true]);
    let shown = s.shows();
    assert!(shown.contains("Fetching the fonts."), "{shown}");
    // what is under way cannot be picked
    for _ in 0..5 {
        s.press(KeyCode::Down);
    }
    assert!(s.shows().contains("› Make this easier to use"));
    s.says(Some(Fonts::Over(Ok("Fonts: added.".into()))));
    let shown = s.shows();
    assert!(shown.contains("Fonts: added.") && shown.contains("What shall we work on"));
}

#[test]
fn it_does_not_get_in_the_way_of_the_first_message() {
    let mut s = open(80, 24, Some(offer()));
    s.press(KeyCode::Down);
    s.press(KeyCode::Down);
    s.press(KeyCode::Down);
    s.press(KeyCode::Char('g'));
    assert!(
        !s.shows().contains("Not now"),
        "it gives way to what is typed"
    );
    s.press(KeyCode::Char('o'));
    s.press(KeyCode::Enter);
    // before there is a goal, what is typed comes back once and is sent by a pick
    assert!(s.shows().contains("Is this your first goal?"));
    s.press(KeyCode::Down);
    s.press(KeyCode::Enter);
    assert_eq!(*s.engine.sent.borrow(), ["/genesis go"]);
    assert_eq!(*s.engine.picked.borrow(), [false; 0]);

    // what comes of it is told in the talk, once
    let mut s = open(80, 24, Some(Fonts::Busy("Fetching the fonts.".into())));
    s.press(KeyCode::Char('h'));
    s.press(KeyCode::Enter);
    assert!(!s.shows().contains("Fetching"));
    s.says(Some(Fonts::Over(Err(
        "The fonts are not ready: the disk is full.".into(),
    ))));
    s.tui.refresh();
    assert_eq!(s.shows().matches("the disk is full").count(), 1);
}

/// The random walk picked a "Not now" that a narrow terminal had cut off.
#[test]
fn what_can_be_picked_is_never_cut_off() {
    let long = Fonts::Offer {
        text: "Korean and symbols may show as boxes.".into(),
        short: "Some letters have no font".into(),
        yes: "Get a font".into(),
    };
    let shown = open(40, 12, Some(long)).shows();
    assert!(shown.contains("…  Get a font   Not now"), "{shown}");
}

#[test]
fn it_never_takes_the_row_under_the_cursor() {
    let mut s = open(80, 24, None);
    for _ in 0..3 {
        s.press(KeyCode::Down);
    }
    s.says(Some(offer()));
    assert!(s.shows().contains("› Build a booking app"));
    s.press(KeyCode::Up);
    s.tui.refresh();
    assert!(s.shows().contains("Not now"));
}

#[test]
fn a_long_reason_is_told_whole_on_a_narrow_screen() {
    let why = "The fonts are not ready: raw.example.com could not be reached. /fonts install tries again.";
    let mut s = open(40, 24, Some(Fonts::Over(Err(why.into()))));
    let shown = s.shows();
    let words = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains(why), "{shown}");
}

const CHANGE: &str = "1. Make the font “Theseus Korean for X”.\n2. Add the file ~/.config/y:\n     <string>X</string>\n/fonts undo takes it all back.";

#[test]
fn a_card_in_the_talk_shows_the_whole_change_and_is_picked_like_any_other() {
    let card = Fonts::Card {
        text: "This brings Korean letters closer together. Set it?".into(),
        more: CHANGE.into(),
        yes: "Set it for me".into(),
    };
    for (w, h) in [(40, 24), (80, 24), (120, 40)] {
        for (keys, picked) in [
            (&[KeyCode::Left][..], true),
            (&[KeyCode::Left, KeyCode::Right][..], false),
        ] {
            let mut s = open(w, h, Some(card.clone()));
            let shown = s.shows();
            assert!(
                shown.contains(" Set it for me") && shown.contains("Not now"),
                "{shown}"
            );
            assert!(shown.contains("     <string>X</string>"), "{shown}");
            // Enter alone decides nothing, nor does typing
            s.press(KeyCode::Enter);
            s.press(KeyCode::Char('y'));
            s.press(KeyCode::Esc);
            assert_eq!(*s.engine.picked.borrow(), [false; 0]);
            for key in keys {
                s.press(*key);
            }
            s.press(KeyCode::Enter);
            assert_eq!(*s.engine.picked.borrow(), [picked]);
            assert!(!s.shows().contains("Set it for me"));
        }
    }
}
