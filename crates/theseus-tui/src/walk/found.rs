//! What walks found and was mended, each as the few steps that showed it.

use ratatui::crossterm::event::KeyCode;
use theseus_ledger::{ActOption, Hold, OfferId};

use super::ship::{Crew, moored, roster};
use super::{Call, Dice, Ship, Step, Walker, shown, steps};
use crate::app::{Listed, Tui};

/// A bridge whose answer brought a card with two choices, `Tidy` and `Sweep`, under `lines` lines.
fn with_a_card(lines: usize) -> (Walker<Crew>, OfferId) {
    let dice = &mut Dice::new(1);
    let (mut crew, opts) = moored(dice, false);
    let talk = crew.l.open_conversation("Talk", "world.md").unwrap();
    crew.l.say(talk, "tidy up", None).unwrap();
    let (_, run) = crew.answering().unwrap();
    crew.said(run, &vec!["A line."; lines].join("\n\n"));
    let script = crew.step(dice, run).unwrap();
    let option = |name: &str| ActOption {
        name: "dream.now".into(),
        line: "/dream now".into(),
        button: name.into(),
        says: String::new(),
        note: String::new(),
        look: false,
        keeps: None,
    };
    let card = crew
        .l
        .offer_acts(script, 1, &[option("Tidy"), option("Sweep")]);
    let mut walker = Walker::new(Tui::new(opts).unwrap(), crew);
    walker.tui.refresh();
    walker.draw();
    (walker, card.unwrap())
}

fn walk(walker: &mut Walker<Crew>, text: &str) -> Vec<Call> {
    let before = walker.heard.len();
    for step in steps(text) {
        let Step::Press(k) = step else {
            walker.take(&step).unwrap();
            continue;
        };
        assert!(walker.tui.key(k));
        walker.draw();
    }
    let calls = walker.ship.calls();
    assert_eq!(walker.heard.len(), before);
    calls
}

#[test]
fn enter_shows_a_choice_that_was_scrolled_away_before_it_takes_it() {
    let (mut w, card) = with_a_card(60);
    assert_eq!(walk(&mut w, "press Right\npress PgUp\npress PgUp"), []);
    assert!(!shown(w.frame()).contains("Tidy"), "{}", shown(w.frame()));
    assert!(shown(w.frame()).contains("Enter show it"));
    assert_eq!(walk(&mut w, "press Enter"), []);
    assert!(shown(w.frame()).contains("Tidy"));
    let said = walk(&mut w, "press Enter");
    let took = format!("{card} Some(0)");
    assert_eq!(said, [Call::Decided(took, vec!["Tidy".into()])]);
}

#[test]
fn enter_does_nothing_in_a_window_too_small_to_show_what_it_does() {
    let (mut w, _) = with_a_card(1);
    assert_eq!(walk(&mut w, "press Right\nsize 39x30\npress Enter"), []);
    // nor does it send, and what was typed is still there
    let step = "size 80x24\npress Esc\ntype \"hello\"\nsize 80x11\npress Enter\nsize 80x24";
    assert_eq!(walk(&mut w, step), []);
    assert!(shown(w.frame()).contains("› hello"));
    assert_eq!(
        walk(&mut w, "press Enter"),
        [Call::Heard("hello".to_owned())]
    );
}

#[test]
fn the_footer_names_arrows_only_where_there_is_another_choice() {
    let dice = &mut Dice::new(1);
    let (crew, opts) = moored(dice, false);
    let talk = crew.l.open_conversation("Talk", "world.md").unwrap();
    let sort = crew.l.order_task(talk, "Sort", "goals/voyage.md", "crew");
    // its crew is out, and all there is to pick is to stop it
    let sort = sort.unwrap();
    let ledger = &crew.state.borrow().ledger.clone();
    crew.l.create_run(&crew.orders(sort, "crew")).unwrap();
    let _out = Hold::try_take(ledger, &sort).unwrap().unwrap();
    let mut w = Walker::new(Tui::new(opts).unwrap(), crew);
    w.tui.refresh();
    w.draw();
    walk(&mut w, "press Right");
    assert_eq!(w.tui.choices().len(), 1, "{}", shown(w.frame()));
    let foot = shown(w.frame());
    assert!(
        foot.contains("Enter do it") && !foot.contains("←→"),
        "{foot}"
    );
}

#[test]
fn a_list_of_models_read_again_keeps_its_cursor() {
    let dice = &mut Dice::new(1);
    let (crew, opts) = moored(dice, false);
    crew.state.borrow_mut().roster = Some(roster(&mut Dice::new(1), false));
    let mut w = Walker::new(Tui::new(opts).unwrap(), crew);
    w.tui.refresh();
    w.draw();
    walk(
        &mut w,
        "type \"/models\"\npress Enter\npress Enter\npress Down\npress Down",
    );
    let on = |w: &Walker<Crew>| w.tui.listed().get(w.tui.connect.pick).map(Listed::name);
    let was = on(&w);
    let mut other = roster(&mut Dice::new(1), false);
    other.providers.rotate_right(1);
    w.ship.state.borrow_mut().roster = Some(other);
    w.tui.refresh();
    assert!(was.is_some());
    assert_eq!(on(&w), was);
}

#[test]
fn ctrl_u_in_models_leaves_the_message_behind_it() {
    let dice = &mut Dice::new(1);
    let (crew, opts) = moored(dice, false);
    crew.state.borrow_mut().roster = Some(roster(dice, true));
    crew.state.borrow_mut().blocked = true;
    let mut w = Walker::new(Tui::new(opts).unwrap(), crew);
    w.tui.refresh();
    w.draw();
    walk(&mut w, "type \"hello\"\npress Enter\ntype \"clo\"");
    assert!(w.tui.connect.is_open());
    walk(&mut w, "press Ctrl+\"u\"");
    assert_eq!(w.tui.connect.typed.text, "");
    walk(&mut w, "press Esc");
    assert_eq!(w.tui.console.line.text, "hello");
}

/// A title may hold what turns the text around it; no frame does.
#[test]
fn nothing_reaches_the_terminal_that_it_would_obey() {
    let dice = &mut Dice::new(1);
    let (crew, mut opts) = moored(dice, false);
    opts.project = Some("a\u{2028}b \u{202e}txt.exe".into());
    let mut w = Walker::new(Tui::new(opts).unwrap(), crew);
    w.tui.key(KeyCode::F(2).into());
    w.draw();
    w.check().unwrap();
    assert!(shown(w.frame()).contains("txt.exe"));
}
