//! What walks found and was mended, each as the few steps that showed it.

use ratatui::crossterm::event::KeyCode;
use serde_json::json;
use theseus_ledger::{
    ActOption, Brief, EntryKind, Hold, NewLogEntry, NewTask, OfferId, Orders, ProposalId, Ref,
    TaskStatus,
};

use super::ship::{Crew, moored, roster};
use super::{Call, Dice, Ship, Step, Walker, shown, steps};
use crate::app::{Listed, Prompt, Speaker, Tui, View};
use crate::ui::width;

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
        says: String::new().into(),
        note: String::new().into(),
        look: false,
        keeps: None,
        tells: None,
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
    // its crew is out, and all there is to pick is its page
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
        foot.contains("Enter open") && !foot.contains("←→"),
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

#[test]
fn a_draft_whose_question_is_answered_elsewhere_comes_back() {
    let dice = &mut Dice::new(1);
    let (mut crew, opts) = moored(dice, false);
    let talk = crew.l.open_conversation("Talk", "world.md").unwrap();
    let sort = crew.l.order_task(talk, "Sort", "goals/voyage.md", "crew");
    let run = crew.l.create_run(&crew.orders(sort.unwrap(), "crew"));
    let script = crew.step(dice, run.unwrap()).unwrap();
    let asked = crew.l.park(script, 1, "Keep them?", None, &[]).unwrap();
    let mut w = Walker::new(Tui::new(opts).unwrap(), crew);
    w.tui.refresh();
    w.draw();
    w.tui.ask(Prompt::Answer(asked), None);
    walk(&mut w, "type \"only the new ones\"\npress Esc");
    assert_eq!(w.tui.drafts.len(), 1);
    walk(&mut w, "type \"hm\"");
    w.ship.l.answer(asked, "reject", &"reject".into()).unwrap();
    w.tui.refresh();
    // not into the middle of what is being typed
    assert_eq!(w.tui.console.line.text, "hm");
    walk(&mut w, "press Ctrl+\"u\"");
    w.tui.refresh();
    w.draw();
    assert_eq!(w.tui.console.line.text, "only the new ones");
    assert!(w.tui.drafts.is_empty());
    assert!(shown(w.frame()).contains("your words are back in the box"));
}

#[test]
fn a_choice_that_was_taken_elsewhere_leaves_no_keys_behind() {
    let (mut w, card) = with_a_card(1);
    walk(&mut w, "press Right");
    assert!(shown(w.frame()).contains("Enter do it"));
    w.ship.l.choose_act(card, None).unwrap();
    w.tui.refresh();
    w.draw();
    assert!(w.tui.choices().is_empty());
    let screen = shown(w.frame());
    assert!(!screen.contains("Enter do it") && !screen.contains("Esc leave it"));
}

#[test]
fn esc_leads_out_of_knowledge_where_nothing_is_written() {
    let (crew, opts) = moored(&mut Dice::new(1), true);
    std::fs::remove_file(crew.world.join("world.md")).unwrap();
    let mut w = Walker::new(Tui::new(opts).unwrap(), crew);
    w.tui.refresh();
    walk(&mut w, "press F5");
    assert!(w.tui.world_rows().is_empty());
    assert!(shown(w.frame()).contains("Esc back"));
    walk(&mut w, "press Esc");
    assert!(w.tui.view == View::Chat);
}

#[test]
fn a_notice_that_is_cut_says_so() {
    let (mut w, _) = with_a_card(1);
    for words in [60, 61, 62, 63, 64, 65, 200] {
        w.tui.notice = Some((vec!["word"; words].join(" "), true));
        w.draw();
        let screen = shown(w.frame());
        let last = screen.lines().last().unwrap();
        let whole = screen.matches("word").count() == words;
        assert_ne!(whole, last.ends_with('…'), "{words}: {last}");
    }
}

#[test]
fn what_ctrl_u_clears_comes_back_like_what_esc_clears() {
    let (mut w, _) = with_a_card(1);
    walk(&mut w, "type \"half a thought\"\npress Ctrl+\"u\"");
    assert_eq!(w.tui.console.line.text, "");
    walk(&mut w, "press Up");
    assert_eq!(w.tui.console.line.text, "half a thought");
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

/// An entry of History longer than the window ended below it, with its citations.
#[test]
fn a_long_entry_of_history_is_read_to_its_end() {
    let dice = &mut Dice::new(1);
    let (crew, opts) = moored(dice, false);
    let script = crew.script(dice, false);
    let e = crew.l.create_execution(&script).unwrap();
    let lines: Vec<String> = (1..=30).map(|n| format!("Row {n}.")).collect();
    let entry = NewLogEntry {
        execution: e,
        seq: 1,
        watch: "day".into(),
        kind: "event".into(),
        text: lines.join("\n\n").into(),
        template: None,
        cites: vec![Ref::Exec(e); 9],
        signer: "Herald (deep)".into(),
        dream: false,
        corrects: None,
    };
    crew.l.append_log(&entry).unwrap();
    let mut w = Walker::new(Tui::new(opts).unwrap(), crew);
    w.tui.refresh();
    walk(&mut w, "press F4");
    let mut seen = shown(w.frame());
    assert!(seen.contains("Row 1.") && !seen.contains("[exec/"));
    walk(&mut w, "press Right");
    assert!(shown(w.frame()).contains("[exec/"));
    for _ in 0..30 {
        walk(&mut w, "press Up");
        seen.push_str(&shown(w.frame()));
    }
    for _ in 0..30 {
        walk(&mut w, "press Down");
        seen.push_str(&shown(w.frame()));
    }
    for line in &lines {
        assert!(seen.contains(line), "{line}");
    }
    // each of its citations is there once they are unfolded
    walk(&mut w, "press Ctrl+\"o\"");
    let screen = shown(w.frame());
    assert_eq!(screen.matches("[exec/").count(), 9, "{screen}");
}

#[test]
fn a_draft_that_was_waiting_comes_back_with_the_next_key_that_leaves_the_box_free() {
    let (mut w, _) = with_a_card(1);
    w.tui
        .drafts
        .insert(Prompt::DiscussChange(ProposalId(77)), "my doubts".into());
    walk(&mut w, "type \"x\"\npress Esc");
    assert_eq!(w.tui.console.line.text, "", "the x comes first");
    walk(&mut w, "press Up");
    assert_eq!(w.tui.console.line.text, "x");
    walk(&mut w, "press Esc\npress F3");
    assert_eq!(w.tui.console.line.text, "my doubts");
}

#[test]
fn choices_that_do_not_fit_beside_each_other_go_on_the_next_row() {
    let dice = &mut Dice::new(1);
    let (crew, opts) = moored(dice, false);
    let talk = crew.l.open_conversation("Talk", "world.md").unwrap();
    crew.l.say(talk, "sort them", None).unwrap();
    let sort = crew
        .l
        .order_task(talk, "Sort", "goals/voyage.md", "crew")
        .unwrap();
    assert!(crew.l.stop_task(sort).unwrap());
    crew.l.set_task_status(sort, TaskStatus::Failed).unwrap();
    let mut w = Walker::new(Tui::new(opts).unwrap(), crew);
    w.tui.refresh();
    walk(&mut w, "size 41x40\npress Left");
    assert!(w.tui.choices().len() > 2);
    for _ in 0..w.tui.choices().len() {
        assert!(!w.marks(w.frame()).is_empty(), "{}", shown(w.frame()));
        walk(&mut w, "press Right");
    }
}

/// Half-wide kana carry their marks beside them, in a cell of their own.
#[test]
fn every_letter_has_the_room_it_takes() {
    let (mut w, _) = with_a_card(1);
    let (ka, mark) = (
        char::from_u32(0xff76).unwrap(),
        char::from_u32(0xff9e).unwrap(),
    );
    let kana = format!("{ka}{mark}");
    walk(&mut w, &format!("size 60x20\ntype {:?}", kana.repeat(60)));
    let all = shown(w.frame());
    assert_eq!(all.matches(mark).count(), 60, "{all}");
    // and what is left out of the frame takes none
    assert_eq!(width("a\u{7}\u{ac00}\u{9b}\r\n"), 3);
}

#[test]
fn a_window_made_smaller_while_the_ship_sails_off_is_drawn() {
    let (crew, mut opts) = moored(&mut Dice::new(1), false);
    opts.motion = true;
    let mut w = Walker::new(Tui::new(opts).unwrap(), crew);
    w.tui.refresh();
    for small in ["144x29", "60x12", "1x1"] {
        w.tui.cast_off = None;
        w.tui.console.asides.clear();
        walk(&mut w, "size 131x90");
        w.tui.cast_off = Some(std::time::Instant::now());
        w.tui.aside(Speaker::You, "hello".into());
        walk(&mut w, &format!("size {small}"));
    }
}

/// The page of work in a window of few rows: what a pick takes is read there with Enter alone, and
/// then it counts. Its title and its buttons once left no row for the words, and Enter showed
/// nothing for ever.
#[test]
fn what_a_pick_takes_can_be_read_on_a_page_of_few_rows() {
    let long = |what: &str, n: usize| -> String {
        let words = (0..n).map(|i| format!("{what}{i}"));
        words.collect::<Vec<_>>().join(" ")
    };
    for (w, h) in [(40, 12), (40, 13), (60, 12), (100, 12), (160, 12), (40, 16)] {
        for asks in [false, true] {
            let dice = &mut Dice::new(1);
            let (mut crew, opts) = moored(dice, false);
            let talk = crew.l.open_conversation("Talk", "world.md").unwrap();
            crew.l.say(talk, "tidy up", None).unwrap();
            let (_, run) = crew.answering().unwrap();
            let script = crew.step(dice, run).unwrap();
            let new = NewTask {
                title: "Tidy up the notes and what lies beside them, one after the other".into(),
                serves: "goals/voyage.md".into(),
                status: TaskStatus::Proposed,
                parent: Some(talk),
                created_by: Some((script, 1)),
            };
            let brief = Brief {
                said: Vec::new(),
                added: vec![long("word", 40)],
            };
            let orders = Orders {
                brief,
                ..Orders::default()
            };
            let work = crew.l.create_task_with(&new, &orders).unwrap();
            let stop = json!({ "reason": "stop" });
            crew.l
                .append_session(run, &[(EntryKind::End, stop)])
                .unwrap();
            let options: Vec<String> = (0..6).map(|n| format!("{n} {}", long("so", 9))).collect();
            if asks {
                crew.l.decide_offer(work, true).unwrap();
                let run = crew.l.create_run(&crew.orders(work, "crew")).unwrap();
                let step = crew.step(dice, run).unwrap();
                let question = long("which", 30);
                crew.l.park(step, 1, &question, None, &options).unwrap();
            }
            let mut walker = Walker::new(Tui::new(opts).unwrap(), crew);
            walker.tui.refresh();
            walker.draw();
            let go = format!("size {w}x{h}\npress F2\npress Enter\npress Right");
            assert_eq!(walk(&mut walker, &go), []);
            // the last of them is as good as the first
            for _ in 0..if asks { 5 } else { 0 } {
                walk(&mut walker, "press Right");
            }
            let of = |w: &Walker<Crew>| format!("{h} rows, asks {asks}\n{}", shown(w.frame()));
            // the way back to the talk stands in the head, and is there while the keys are on it
            let on_it = |w: &Walker<Crew>| shown(w.frame()).contains("Enter open it");
            let there = (0..12)
                .take_while(|_| !on_it(&walker) && walk(&mut walker, "press Right").is_empty());
            let there = there.count();
            assert!(on_it(&walker), "{}", of(&walker));
            assert!(
                shown(walker.frame()).contains("▸ From the talk"),
                "{}",
                of(&walker)
            );
            for _ in 0..there {
                walk(&mut walker, "press Left");
            }
            let before = walker.heard.len();
            for n in 0.. {
                assert!(n < 200, "Enter leads nowhere: {}", of(&walker));
                let found = walker.take(&steps("press Enter")[0]);
                assert!(matches!(found, Ok(true)), "{found:?}: {}", of(&walker));
                if walker.heard.len() > before {
                    break;
                }
            }
            let took = match asks {
                true => options[5].clone(),
                false => format!("{work} true"),
            };
            assert_eq!(walker.heard[before..], [took], "{}", of(&walker));
        }
    }
}
