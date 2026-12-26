//! The language of the bridge, set by talking and by a command, with the real engine behind it.

use super::*;

fn offers(name: &str) -> Value {
    json!({ "text": "Pick it and I do.", "run": [format!("return await bridge.offer({{ do: '{name}' }});")] })
}

/// What the footer says while nothing is picked.
fn footer(lang: Lang) -> String {
    format!("Enter {}", lang.keys.send)
}

fn bridged(d: &Path) -> Bridged {
    let mut opts = TuiOptions::new(
        d.join("ledger.db"),
        d.join("world"),
        Box::new(helm(d, None, Mode::Pilot)),
    );
    opts.motion = false;
    opts.splash = false;
    opts.poll = Duration::from_millis(20);
    Bridged {
        tui: Tui::new(opts).unwrap(),
        term: Terminal::new(TestBackend::new(100, 30)).unwrap(),
        seen: String::new(),
    }
}

/// Talking is enough: a card offers it, only the pick does it, and every button after it is in
/// that language. The card stays readable in both.
#[test]
fn the_language_is_changed_by_talking_and_only_with_a_pick() {
    let (en, ko) = (Lang::En, Lang::Ko);
    let dir = world(&[("theseus", &plays("voice.json"))]);
    let d = dir.path();
    let said = json!({ "text": "It is on the card." });
    turns(d, "voice.json", json!([offers("language.ko"), said]));
    let mut b = bridged(d);
    b.say("Please show me the buttons in Korean");
    b.until(en.can.language_ko_button);
    b.until("It is on the card.");
    assert!(!b.screen().contains(&footer(ko)), "only offered");
    b.press(KeyCode::Right);
    b.screen();
    b.press(KeyCode::Enter);
    let now = b.until(&footer(ko));
    assert!(!now.contains(en.keys.views), "{now}");
    let button = card(&ledger(d)).options[0].button.clone();
    for lang in Lang::ALL {
        assert_eq!(button.is(lang), lang.can.language_ko_button);
    }

    // a command does the same, and an explicit choice does not follow what is written
    b.say("/language en");
    b.until(&footer(en));
    b.say("이제 한국어로 말해 볼게요");
    b.until(&footer(en));
    b.say("다시 한 번 한국어로 말해 볼게요");
    b.gone(&footer(ko));
    b.say("/language auto");
    b.until(&footer(ko));
}

/// Without a choice the bridge speaks as they write, from the first sentence on, and speaks so
/// again when it is opened anew.
#[test]
fn the_bridge_speaks_as_they_write_and_still_does_when_it_is_opened_again() {
    let (en, ko) = (Lang::En, Lang::Ko);
    let dir = world(&[("theseus", &plays("voice.json"))]);
    let d = dir.path();
    let said = json!({ "text": "Understood." });
    turns(d, "voice.json", json!([said, said, said, said, said, said]));
    let mut b = bridged(d);
    b.until(&footer(en));
    b.say("노트를 날짜별로 정리해 주세요");
    b.until(&footer(ko));
    // what is pasted, named or nodded changes nothing
    for line in ["ok", "src/main.rs", "error: could not compile the crate"] {
        b.until(&footer(ko));
        b.say(line);
        b.screen();
        b.gone(&footer(en));
    }
    drop(b);
    bridged(d).until(&footer(ko));

    // one message in another language is no change of mind, two are
    let mut b = bridged(d);
    b.say("Thanks, and now tell me what is left to do");
    b.until(&footer(ko));
    b.say("Please say it in one line for the others");
    b.until(&footer(en));
}

/// The bridge says in the language of its reader what a role does; in English that is what the
/// role's own page says, so neither may change without the other.
#[test]
fn what_a_role_does_is_told_as_its_page_says_it() {
    let crew = Crew::builtin();
    for role in crew.roles() {
        assert_eq!(role.does(Lang::En), role.summary, "{}", role.name);
        let korean = role.does(Lang::Ko);
        assert!(korean != role.summary, "{} is not translated", role.name);
    }
}
