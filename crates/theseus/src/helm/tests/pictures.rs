//! Pictures from the box to the provider and back (spec/Pictures.tla). The provider is a server
//! here.

use theseus_host::ledger::{Attachment, MessageId, said_again};

use super::*;

/// Waits until the provider got `n` requests: what a run is given is on record before it asks.
fn asked(b: &mut Bridged, hits: &Mutex<Vec<String>>, n: usize) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    while lock(hits).len() < n {
        assert!(Instant::now() < deadline, "{}", b.screen());
        b.screen();
    }
    lock(hits)[n - 1].clone()
}

/// One pixel, `shade` its color.
fn gif(shade: u8) -> Vec<u8> {
    let mut out = b"GIF89a\x01\0\x01\0\x80\0\0".to_vec();
    out.extend([shade, shade, shade, 0, 0, 0]);
    out.extend(b",\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;");
    out
}

const MODELS: &str = "context_window = 32000\nmax_output = 4096\n";

/// `blind/mini` answers; `eyes/sharp` takes pictures.
fn models(address: &str, deep: &str) -> String {
    format!(
        "[providers.blind]\nname = \"Night\"\napi = \"openai-completions\"\nbase_url = \"{address}/blind\"\napi_key = \"k\"\n[providers.blind.models.mini]\nname = \"Mole\"\n{MODELS}[providers.eyes]\nname = \"Day\"\napi = \"openai-completions\"\nbase_url = \"{address}/eyes\"\napi_key = \"k\"\n[providers.eyes.models.sharp]\nname = \"Hawk\"\ninput = [\"text\", \"image\"]\n{MODELS}[aliases]\ndeep = \"{deep}\"\n"
    )
}

fn bridge(d: &Path, deep: &str) -> (Bridged, Arc<Mutex<Vec<String>>>) {
    let (address, hits) = provider_server();
    let helm = helm(d, None, Mode::Pilot);
    write(d, "models.toml", &models(&address, deep));
    std::fs::write(d.join("error one.gif"), gif(200)).unwrap();
    std::fs::write(d.join("plain.gif"), gif(20)).unwrap();
    write(d, "notes.png", "no picture at all");
    (Bridged::new(d, helm), hits)
}

fn attached(d: &Path, message: i64) -> Vec<Attachment> {
    ledger(d).attachments(MessageId(message)).unwrap()
}

const PNG: &str = "data:image/png;base64,";

#[test]
fn a_dropped_picture_is_seen_before_it_goes_and_goes_as_it_was() {
    let dir = world(&[]);
    let d = dir.path();
    let (mut b, hits) = bridge(d, "eyes/sharp");
    b.screen();
    let drop = format!("'{}' ", d.join("error one.gif").display());
    b.tui.paste(&drop);
    let screen = b.screen();
    assert!(screen.contains("› [Image 1: error one.gif]"), "{screen}");
    assert!(screen.contains("Backspace takes it out"), "{screen}");
    // out again: the space, then the tag
    b.press(KeyCode::Backspace);
    b.press(KeyCode::Backspace);
    assert!(!b.screen().contains("[Image"));
    // back, with Esc and up in between
    b.tui.paste(&drop);
    b.press(KeyCode::Esc);
    assert!(!b.screen().contains("[Image"));
    b.press(KeyCode::Up);
    assert!(b.screen().contains("error one.gif]"));
    // what is on the disk by now does not matter
    std::fs::write(d.join("error one.gif"), gif(99)).unwrap();
    b.say("What went wrong?");
    let screen = b.until("By date, I would say.");
    assert!(screen.contains("●  [Image"), "{screen}");
    assert!(
        screen.contains("error one.gif] What went wrong?"),
        "{screen}"
    );

    // under it, in a frame, the picture as it was sent: the file has another by now
    std::fs::remove_file(d.join("error one.gif")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let screen = b.screen();
        let mut rows = screen
            .lines()
            .skip_while(|l| !l.contains("What went wrong?"));
        let under = rows
            .nth(2)
            .unwrap()
            .trim_matches(['"', ' ', '│'])
            .to_owned();
        if !under.is_empty() && !under.contains('…') {
            assert_eq!(under.chars().count(), 2, "{screen}");
            break;
        }
        assert!(Instant::now() < deadline, "{screen}");
        thread::sleep(Duration::from_millis(20));
    }

    let hit = lock(&hits).last().unwrap().clone();
    assert!(hit.starts_with("POST /eyes/") && hit.contains(PNG), "{hit}");
    let one = attached(d, 1).remove(0);
    assert_eq!(one.tag(), "[Image 1: error one.gif]");
    assert_eq!(
        one.original.hash,
        theseus_host::ledger::content_hash(&gif(200))
    );
    assert_eq!(
        (&*one.original.media_type, &*one.media_type),
        ("image/gif", "image/png")
    );
    assert!(one.path.unwrap().ends_with("/error one.gif"));

    b.say("/why picture/1");
    let screen = b.until("sha256");
    assert!(screen.contains("sent to"), "{screen}");
    assert!(screen.contains("eyes/sharp"), "{screen}");
    b.press(KeyCode::F(1));

    // the next message shows it again
    b.say("And now?");
    assert!(asked(&mut b, &hits, 2).contains(PNG));
    // which is paid for again, so it is said
    b.until("[Image 1: error one.gif], sent earlier, goes along again");
}

#[test]
fn the_path_of_a_picture_in_a_sentence_is_not_sent_unseen() {
    let dir = world(&[]);
    let d = dir.path();
    let (mut b, hits) = bridge(d, "eyes/sharp");
    b.screen();
    b.say(&format!("Look at {}", d.join("plain.gif").display()));
    let screen = b.screen();
    assert!(screen.contains("[Image 1: plain.gif]"), "{screen}");
    assert!(screen.contains("Enter sends"), "{screen}");
    assert!(lock(&hits).is_empty());
    // taken out, it stays words
    b.press(KeyCode::Backspace);
    b.press(KeyCode::Backspace);
    b.press(KeyCode::Enter);
    b.until("By date, I would say.");
    assert!(!lock(&hits)[0].contains(PNG));
    assert_eq!(attached(d, 1), []);

    // a file that only is called one is a word, and a command takes no picture
    b.say(&format!("Read {}", d.join("notes.png").display()));
    asked(&mut b, &hits, 2);
    assert_eq!(attached(d, 2), []);
    "/task look at "
        .chars()
        .for_each(|c| b.press(KeyCode::Char(c)));
    b.tui.paste(&d.join("plain.gif").display().to_string());
    let screen = b.screen();
    assert!(!screen.contains("[Image"), "{screen}");
}

#[test]
fn a_model_that_takes_no_pictures_is_said_before_anything_is_sent() {
    let dir = world(&[]);
    let d = dir.path();
    let (mut b, hits) = bridge(d, "blind/mini");
    b.screen();
    b.tui.paste(&d.join("plain.gif").display().to_string());
    let screen = b.screen();
    assert!(screen.contains("Mole takes no pictures"), "{screen}");
    b.say("What is this?");
    let screen = b.until("Ask Hawk (Day), this once");
    assert!(screen.contains("Nothing was sent."), "{screen}");
    assert!(screen.contains("Send it without the picture"), "{screen}");
    assert!(lock(&hits).is_empty());
    assert!(!d.join("ledger.db").exists(), "nothing is on record");

    // changed, and here again
    b.press(KeyCode::Right);
    b.press(KeyCode::Right);
    b.press(KeyCode::Right);
    b.press(KeyCode::Enter);
    let screen = b.screen();
    assert!(
        screen.contains("› [Image 1: plain.gif] What is this?"),
        "{screen}"
    );
    b.press(KeyCode::Enter);
    b.until("Ask Hawk (Day), this once");
    b.press(KeyCode::Right);
    b.press(KeyCode::Enter);
    b.until("By date, I would say.");
    let hit = lock(&hits)[0].clone();
    assert!(hit.starts_with("POST /eyes/") && hit.contains(PNG), "{hit}");

    // the next goes to the usual model, which is not shown the picture, and that is said
    b.say("Thanks. And then?");
    let screen = b.until("not shown again");
    assert!(screen.contains("Mole takes no pictures"), "{screen}");
    let hit = asked(&mut b, &hits, 2);
    assert!(
        hit.starts_with("POST /blind/") && !hit.contains(PNG),
        "{hit}"
    );

    // without the picture, the words go as they are
    b.until("And then?");
    b.tui.paste(&d.join("plain.gif").display().to_string());
    b.say("Never mind");
    b.until("Send it without the picture");
    b.press(KeyCode::Right);
    b.press(KeyCode::Right);
    b.press(KeyCode::Enter);
    let deadline = Instant::now() + Duration::from_secs(30);
    while ledger(d)
        .waiting_message(ledger(d).conversation().unwrap().unwrap())
        .unwrap()
        .is_some()
        || lock(&hits).len() < 3
    {
        assert!(Instant::now() < deadline);
        b.screen();
    }
    let l = ledger(d);
    let talk = l.talk(l.conversation().unwrap().unwrap()).unwrap();
    assert_eq!(talk.last().unwrap().text.as_deref(), Some("Never mind"));
    assert_eq!(l.attachments(talk.last().unwrap().id).unwrap(), []);
}

#[test]
fn a_message_sent_again_has_the_same_pictures() {
    let dir = world(&[]);
    let d = dir.path();
    let canned = turns(d, "flaky.json", json!([{ "end": "error" }]));
    let helm = helm(d, Some(canned), Mode::Pilot);
    std::fs::write(d.join("plain.gif"), gif(20)).unwrap();
    let mut b = Bridged::new(d, helm);
    b.screen();
    b.tui.paste(&d.join("plain.gif").display().to_string());
    b.say("What is this?");
    b.until("Send it again");
    std::fs::remove_file(d.join("plain.gif")).unwrap();
    turns(d, "flaky.json", json!([{ "text": "A gray dot." }]));
    b.press(KeyCode::Right);
    b.press(KeyCode::Enter);
    b.until("A gray dot.");
    let conn = rusqlite::Connection::open(d.join("ledger.db")).unwrap();
    let first = said_again(&conn, MessageId(1)).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(said_again(&conn, MessageId(2)).unwrap(), first);
}

#[test]
fn asked_after_a_picture_that_never_was_it_says_so() {
    let dir = blank();
    let d = dir.path();
    let mut helm = helm(d, None, Mode::Pilot);
    std::fs::remove_file(d.join("ledger.db")).unwrap_or(());
    let mut ask = || helm.trace("picture/1").unwrap().unwrap_err();
    assert_eq!(
        ask().en(),
        "nothing was said here yet, so there is no picture/1 here"
    );
    assert!(!d.join("ledger.db").exists(), "asking keeps nothing");
    ledger(d);
    assert_eq!(ask().en(), "there is no picture/1 here");
}
