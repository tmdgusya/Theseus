//! Pictures that go with a message, on the wire (spec/Pictures.tla): which model is sent which
//! bytes, by a server here that keeps every request. No provider is called.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use theseus_crew::talk::{self, Talker};
use theseus_crew::{Order, Setup};
use theseus_host::ledger::*;

type Answer = dyn Fn(&str, usize) -> Option<Value> + Send + Sync;

/// The requests that arrived, each with the host asked.
#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Vec<(String, Value)>>>);

impl Kept {
    fn to(&self, host: &str) -> Vec<Value> {
        let all = self.0.lock().unwrap();
        all.iter()
            .filter(|(h, _)| h == host)
            .map(|(_, b)| b.clone())
            .collect()
    }
}

/// Serves chat completions at `/<host>/chat/completions`. `answer` gives the message to the nth
/// request of a host, from 0: `null` refuses it, `None` leaves it hanging.
fn hosts(answer: Box<Answer>) -> (String, Kept) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let kept = Kept::default();
    let log = kept.clone();
    std::thread::spawn(move || {
        let mut hanging = Vec::new();
        for stream in listener.incoming().flatten() {
            let (host, body) = request(&stream);
            let n = log.to(&host).len();
            log.0.lock().unwrap().push((host.clone(), body));
            match answer(&host, n) {
                Some(said) => reply(&stream, &said),
                None => hanging.push(stream),
            }
        }
    });
    (address, kept)
}

fn request(stream: &TcpStream) -> (String, Value) {
    let mut from = BufReader::new(stream);
    let (mut path, mut length) = (String::new(), 0);
    loop {
        let mut line = String::new();
        from.read_line(&mut line).unwrap();
        let line = line.trim().to_ascii_lowercase();
        if let Some(rest) = line.strip_prefix("post /") {
            path = rest.split('/').next().unwrap().to_owned();
        }
        if let Some(n) = line.strip_prefix("content-length:") {
            length = n.trim().parse().unwrap();
        }
        if line.is_empty() {
            break;
        }
    }
    let mut body = vec![0; length];
    from.read_exact(&mut body).unwrap();
    (path, serde_json::from_slice(&body).unwrap())
}

fn reply(mut stream: &TcpStream, said: &Value) {
    let head = |status: &str, kind: &str| {
        format!("HTTP/1.1 {status}\r\ncontent-type: {kind}\r\nconnection: close\r\n\r\n")
    };
    let _ = if said.is_null() {
        let why = json!({ "error": { "message": "no" } });
        write!(
            stream,
            "{}{why}",
            head("400 Bad Request", "application/json")
        )
    } else {
        let calls = said["tool_calls"].is_array();
        let end = if calls { "tool_calls" } else { "stop" };
        let chunk = |delta: &Value, end: Value| {
            let choice = json!({ "index": 0, "delta": delta, "finish_reason": end });
            format!("data: {}\n\n", json!({ "id": "r", "choices": [choice] }))
        };
        write!(
            stream,
            "{}{}{}data: [DONE]\n\n",
            head("200 OK", "text/event-stream"),
            chunk(said, Value::Null),
            chunk(&json!({}), end.into())
        )
    };
}

fn text(said: &str) -> Value {
    json!({ "content": said })
}

fn script(code: &str) -> Value {
    let arguments = json!({ "code": code }).to_string();
    json!({ "tool_calls": [{ "index": 0, "id": "c1", "type": "function",
        "function": { "name": "run", "arguments": arguments } }] })
}

struct Ship {
    dir: tempfile::TempDir,
    setup: Setup,
    kept: Kept,
}

fn role(name: &str, chain: &str, grant: &str) -> String {
    let (model, fallback) = chain.split_once(", ").unwrap_or((chain, ""));
    format!(
        "---\ntype: Crew Role\ntitle: {name}\ndescription: For the test.\ntheseus:\n  role:\n    model: {model}\n    fallback: [{fallback}]\n    grant: [{grant}]\n    turns: 4\n---\n\nDo it.\n"
    )
}

/// A World whose Theseus answers with `talk`'s chain and whose crew works with `crew`'s. Hosts
/// named `eye…` have a model that takes pictures, `blind` has one that does not.
fn ship(talk: &str, crew: &str, answer: Box<Answer>) -> Ship {
    let (address, kept) = hosts(answer);
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "world/world.md",
        "---\ntype: World\ntitle: Notes\nstatus: stable\ntheseus:\n  vision: Keep the notes tidy.\n---\n\n# Notes\n",
    );
    write(
        "world/crew/theseus.md",
        &role("theseus", talk, "thread.propose"),
    );
    write("world/crew/scout.md", &role("scout", crew, "thread.task"));
    let mut models = String::new();
    for (host, input) in [
        ("eye", "[\"text\", \"image\"]"),
        ("eye2", "[\"text\", \"image\"]"),
        ("blind", "[\"text\"]"),
    ] {
        models += &format!(
            "[providers.{host}]\napi = \"openai-completions\"\nbase_url = \"{address}/{host}\"\napi_key = \"test-key\"\n[providers.{host}.models.m]\nname = \"{host} model\"\ncontext_window = 32000\nmax_output = 4096\ninput = {input}\n"
        );
    }
    write("models.toml", &models);
    let setup = Setup {
        db: dir.path().join("ledger.db"),
        catalog: Some(dir.path().join("models.toml")),
        max_turns: None,
        planks: PlankSet::default(),
        observer: Arc::new(|_| {}),
        harbor: None,
        standing: None,
        reach: None,
        cancel: Default::default(),
        fleet: Default::default(),
        speaks: Default::default(),
    };
    Ship { dir, setup, kept }
}

impl Ship {
    fn world(&self) -> std::path::PathBuf {
        self.dir.path().join("world")
    }

    fn ledger(&self) -> Ledger {
        Ledger::open(&self.setup.db).unwrap()
    }

    fn say(&self, words: &str, pictures: &[NewAttachment], model: Option<&str>) -> MessageId {
        let talk = talk::conversation(&self.setup, &self.world()).unwrap();
        self.ledger()
            .say_with(talk, words, None, pictures, model, &[])
            .unwrap()
    }

    async fn answer(&self) -> std::result::Result<String, String> {
        let l = self.ledger();
        let talk = l.conversation().unwrap().unwrap();
        let talker = Talker::take(&self.setup).unwrap().of("bridge");
        let next = talker.next(&self.setup, &self.world(), talk, None).await;
        let (message, _) = next.map_err(|e| e.to_string())?.expect("a message waits");
        let said = l.talk(talk).unwrap();
        let said = said.iter().find(|m| m.id == message).unwrap();
        talk::answer(&l, said).map_err(|e| e.to_string())
    }

    fn runs(&self) -> Vec<Run> {
        let l = self.ledger();
        l.runs_of(l.conversation().unwrap().unwrap()).unwrap()
    }

    /// Which pictures a run showed, and why it left out the others.
    fn sends(&self, run: RunId) -> Vec<Option<String>> {
        let sends = self.ledger().image_sends(run).unwrap();
        sends
            .into_iter()
            .map(|s| s.left_out.map(|why| why.en().to_owned()))
            .collect()
    }
}

fn picture(number: u32, bytes: &[u8]) -> NewAttachment {
    NewAttachment {
        number,
        name: "error.png".into(),
        media_type: "image/png".into(),
        width: 4,
        height: 2,
        bytes: bytes.to_vec(),
        path: Some("/elsewhere/error.png".into()),
        original: Original {
            hash: content_hash(b"the file"),
            media_type: "image/png".into(),
            size: 8,
            width: 4,
            height: 2,
        },
    }
}

/// The data URLs of the pictures in a request, in order.
fn seen(request: &Value) -> Vec<String> {
    request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["content"].as_array())
        .flatten()
        .filter_map(|b| b["image_url"]["url"].as_str().map(str::to_owned))
        .collect()
}

const ONE: &str = "data:image/png;base64,b25l";
const TWO: &str = "data:image/png;base64,dHdv";

#[tokio::test]
async fn a_fallback_sends_the_same_bytes_and_passes_a_model_that_cannot_see() {
    let s = ship(
        "eye/m, blind/m, eye2/m",
        "eye/m",
        Box::new(|host, n| {
            Some(match (host, n) {
                ("eye", 0) => Value::Null,
                _ => text("A missing key."),
            })
        }),
    );
    let m = s.say(
        "[Image 1: error.png] What is it?",
        &[picture(1, b"one")],
        None,
    );
    assert_eq!(s.answer().await.unwrap(), "A missing key.");
    let (first, second) = (s.kept.to("eye"), s.kept.to("eye2"));
    assert_eq!((first.len(), second.len()), (1, 1));
    assert_eq!(first[0]["messages"], second[0]["messages"]);
    assert_eq!(seen(&first[0]), [ONE]);
    assert!(s.kept.to("blind").is_empty(), "it is not asked at all");
    let runs = s.runs();
    assert_eq!(runs[0].chain, ["eye/m", "eye2/m"]);
    assert_eq!(
        (s.sends(runs[0].id), s.sends(runs[1].id)),
        (vec![None], vec![None])
    );

    // the transcript names the picture, and does not repeat it
    let l = s.ledger();
    let body = l.session(runs[1].id).unwrap()[0].body.to_string();
    assert!(!body.contains("b25l"), "{body}");
    assert!(body.contains(&content_hash(b"one")), "{body}");
    let picture = &l.attachments(m).unwrap()[0];
    assert_eq!(l.sends_of(picture.id).unwrap().len(), 2);

    // it is still there for the next question
    s.say("Where do I get one?", &[], None);
    s.answer().await.unwrap();
    assert_eq!(seen(&s.kept.to("eye")[1]), [ONE]);
}

#[tokio::test]
async fn an_answer_cut_off_by_a_crash_is_asked_for_with_the_same_bytes() {
    let hang = |_: &str, n| (n > 0).then(|| text("ok"));
    let s = ship("eye/m", "eye/m", Box::new(hang));
    s.say("[Image 1: error.png]", &[picture(1, b"one")], None);
    let cut = tokio::time::timeout(Duration::from_secs(2), s.answer()).await;
    assert!(
        cut.is_err(),
        "the process is gone in the middle of a request"
    );
    assert_eq!(s.runs()[0].status, RunStatus::Running);
    assert_eq!(s.answer().await.unwrap(), "ok");
    let asked = s.kept.to("eye");
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0], asked[1]);
    assert_eq!(seen(&asked[1]), [ONE]);
    assert_eq!(s.runs().len(), 1);
}

#[tokio::test]
async fn a_message_with_a_picture_waits_for_a_model_that_sees() {
    let s = ship("blind/m", "blind/m", Box::new(|_, _| Some(text("ok"))));
    let eyes = talk::eyes(&s.setup, &s.world(), None).unwrap();
    assert_eq!((eyes.len(), eyes[0].sees), (1, false));
    s.say("[Image 1: error.png]", &[picture(1, b"one")], None);
    let e = s.answer().await.unwrap_err();
    assert!(e.contains("blind model takes no pictures"), "{e}");
    assert!(s.kept.to("blind").is_empty());
    assert_eq!(s.runs(), []);

    // one picked for the message alone; the next goes to the role's own again
    let s = ship("blind/m", "blind/m", Box::new(|_, _| Some(text("ok"))));
    s.say(
        "[Image 1: error.png]",
        &[picture(1, b"one")],
        Some("eye2/m"),
    );
    s.answer().await.unwrap();
    assert_eq!(seen(&s.kept.to("eye2")[0]), [ONE]);
    s.say("and now?", &[], None);
    s.answer().await.unwrap();
    let asked = &s.kept.to("blind")[0];
    assert!(seen(asked).is_empty());
    let told = "This picture is not shown to you: blind model takes no pictures";
    assert!(asked.to_string().contains(told), "{asked}");
    let run = s.runs().pop().unwrap();
    let why = Some("blind model takes no pictures".to_owned());
    assert_eq!(s.sends(run.id), [why]);
}

/// A picture goes with the three messages after its own, which the talk says once, and then no
/// more: each time it goes it is paid for.
#[tokio::test]
async fn a_picture_goes_along_for_three_more_messages() {
    let s = ship("eye/m", "eye/m", Box::new(|_, _| Some(text("ok"))));
    s.say("[Image 1: error.png]", &[picture(1, b"one")], None);
    s.answer().await.unwrap();
    for _ in 0..4 {
        s.say("and?", &[], None);
        s.answer().await.unwrap();
    }
    let asked = s.kept.to("eye");
    let counts: Vec<_> = asked.iter().map(|r| seen(r).len()).collect();
    assert_eq!(counts, [1, 1, 1, 1, 0]);
    let conn = rusqlite::Connection::open(&s.setup.db).unwrap();
    let runs = s.runs();
    let again = |i: usize| newly_sent_again(&conn, runs[i].id).unwrap().len();
    assert_eq!([0, 1, 2, 3, 4].map(again), [0, 1, 0, 0, 0]);
    let gone = |i: usize| newly_left_out(&conn, runs[i].id).unwrap();
    assert_eq!([0, 1, 2, 3, 4].map(|i| gone(i).len()), [0, 0, 0, 0, 1]);
    let why = "a picture goes only with the 3 messages after its own";
    assert_eq!(gone(4)[0].1.en(), why);
    assert!(asked[4].to_string().contains(why));
}

/// Three pictures with each message: eight go with a request at most.
#[tokio::test]
async fn only_as_many_pictures_go_along_as_a_request_carries() {
    let s = ship("eye/m", "eye/m", Box::new(|_, _| Some(text("ok"))));
    for _ in 0..4 {
        let three = [picture(1, b"one"), picture(2, b"two"), picture(3, b"one")];
        s.say("[Image 1: error.png] and two more", &three, None);
        s.answer().await.unwrap();
    }
    let asked = s.kept.to("eye");
    let counts: Vec<_> = asked.iter().map(|r| seen(r).len()).collect();
    assert_eq!(counts, [3, 6, 6, 6]);
    assert_eq!(
        seen(&asked[3])[3..],
        [ONE, TWO, ONE],
        "its own are always there"
    );
    let last = s.sends(s.runs()[3].id);
    let why = last[0].as_deref().unwrap();
    assert_eq!(why, "only the latest pictures are sent again");
    assert!(asked[3].to_string().contains(why));
}

fn proposes(host: &str, n: usize) -> Option<Value> {
    Some(match (host, n) {
        ("eye", 0) => script("return await thread.propose({ title: 'Fix it', role: 'scout' });"),
        ("eye", 1) => text("A crew can fix it."),
        _ => script("report({ status: 'done', summary: 'fixed' });"),
    })
}

/// A Task offered in answer to a picture, on a bridge in yolo; the order that this is.
async fn offered(crew: &str) -> (Ship, TaskId, ModeChangeId) {
    let s = ship("eye/m", crew, Box::new(proposes));
    let yolo = NewModeChange {
        session: None,
        was: None,
        mode: Mode::Yolo,
        how: "the test".into(),
        at: "2026-12-25T00:00:00.000Z".into(),
    };
    let l = s.ledger();
    let order = l.record_mode_in(Some("bridge"), &yolo).unwrap();
    s.say("[Image 1: error.png] Fix this", &[picture(1, b"one")], None);
    s.answer().await.unwrap();
    let task = s.ledger().tasks(TaskStatus::Proposed).unwrap()[0].id;
    let along = s.ledger().pictures_offered(task).unwrap();
    assert_eq!(along.len(), 1, "the card can say so");
    (s, task, order)
}

#[tokio::test]
async fn work_that_comes_of_a_message_is_given_its_picture() {
    let (s, task, _) = offered("blind/m, eye2/m").await;
    let world = s.world();
    talk::start_offer(&s.setup, &world, task, None).unwrap();
    talk::sail_offer(&s.setup, &world, task, None)
        .await
        .unwrap();
    // a crew works without it where its model cannot see, and is told
    let asked = &s.kept.to("blind")[0];
    assert!(seen(asked).is_empty());
    assert!(asked.to_string().contains("not shown to you: blind model"));
    let run = s.ledger().runs_of(task).unwrap()[0].id;
    assert!(s.sends(run)[0].is_some());

    let (s, task, _) = offered("eye2/m").await;
    let world = s.world();
    talk::start_offer(&s.setup, &world, task, None).unwrap();
    talk::sail_offer(&s.setup, &world, task, None)
        .await
        .unwrap();
    let asked = &s.kept.to("eye2")[0];
    assert_eq!(seen(asked), [ONE]);
    let led = "The person sent the pictures above with the message that led to this Task.";
    assert!(asked.to_string().contains(led), "{asked}");
    // work ordered on its own has none
    let order = Order {
        goal: "Look around".into(),
        serves: None,
        role: "scout".into(),
        model: None,
    };
    let task = talk::order(&s.setup, &world, &order).unwrap();
    talk::sail_offer(&s.setup, &world, task, None)
        .await
        .unwrap();
    assert_eq!(seen(&s.kept.to("eye2")[1]), Vec::<String>::new());
}

/// Work asked for after a picture of something else: its crew is shown the picture, and told that it
/// came with an earlier message, not with the one that led to its work.
#[tokio::test]
async fn an_older_picture_is_not_said_to_have_come_with_the_work() {
    let script = |host: &str, n: usize| match (host, n) {
        ("eye", 0) => Some(text("An error.")),
        ("eye", n) => proposes(host, n - 1),
        _ => proposes(host, n),
    };
    let s = ship("eye/m", "eye2/m", Box::new(script));
    s.say(
        "[Image 1: error.png] What is this?",
        &[picture(1, b"one")],
        None,
    );
    s.answer().await.unwrap();
    s.say("and fix the links", &[], None);
    s.answer().await.unwrap();
    let task = s.ledger().tasks(TaskStatus::Proposed).unwrap()[0].id;
    let world = s.world();
    talk::start_offer(&s.setup, &world, task, None).unwrap();
    talk::sail_offer(&s.setup, &world, task, None)
        .await
        .unwrap();
    let asked = &s.kept.to("eye2")[0];
    assert_eq!(seen(asked), [ONE]);
    let asked = asked.to_string();
    assert!(
        !asked.contains("with the message that led to this Task."),
        "{asked}"
    );
    assert!(asked.contains("earlier in the talk"), "{asked}");
    assert!(asked.contains("What is this?"), "{asked}");
}

/// A role's file in the project names the provider its crew runs on. Work that starts by itself
/// must not carry a picture to one that the sovereign did not send it to.
#[tokio::test]
async fn what_starts_by_itself_takes_no_picture_to_a_new_provider() {
    for (crew, goes) in [("eye2/m", false), ("eye/m", true)] {
        let (s, task, order) = offered(crew).await;
        let (l, world) = (s.ledger(), s.world());
        talk::start_by_order(&s.setup, &world, task, None, order).unwrap();
        talk::sail_offer(&s.setup, &world, task, None)
            .await
            .unwrap();
        let asked = s.kept.to(crew.split('/').next().unwrap()).pop().unwrap();
        assert_eq!(!seen(&asked).is_empty(), goes, "{crew}: {asked}");
        let run = l.runs_of(task).unwrap()[0].id;
        assert_eq!(s.sends(run)[0].is_none(), goes);
    }
}
