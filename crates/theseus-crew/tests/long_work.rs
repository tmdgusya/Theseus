//! Long work on a model with little room, as it goes over the wire: whatever steps a request leaves
//! out, what the sovereign passed on to the crew stays in it, and the talk behind the work can be
//! read once more (spec/PassedOn.tla, spec/TalkBehind.tla). Every request goes to a server here.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use theseus_crew::Setup;
use theseus_crew::talk::{self, Talker};
use theseus_host::ledger::*;

const TASTE: &str = "Both lines should read apart in print";
const LATER: &str = "Leave out the years before 1950";
const SETTLED: &str = "The first year on the axis is 1950.";
const PICKED: &str = "they picked it to be passed on to you";
const LEFT_OUT: &str = "are not shown to you any more";

/// Turns that a run of the crew may take.
const TURNS: usize = 14;
/// The request during which the card is picked.
const PICKS: usize = 3;
/// What the model of the crew can take, in tokens.
const WINDOW: usize = 32_000;

/// The requests that arrived, each with the model asked.
type Kept = Arc<Mutex<Vec<(String, Value)>>>;

/// Serves chat completions: `answer` gives the message to the nth request for a model, from 0.
fn serve(answer: impl Fn(&str, usize) -> Value + Send + 'static) -> (String, Kept) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let kept = Kept::default();
    let log = kept.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let body = request(&stream);
            let model = body["model"].as_str().unwrap().to_owned();
            let n = asked(&log, &model).len();
            log.lock().unwrap().push((model.clone(), body));
            reply(&stream, &answer(&model, n));
        }
    });
    (address, kept)
}

fn asked(kept: &Kept, model: &str) -> Vec<Value> {
    let all = kept.lock().unwrap();
    let of = all.iter().filter(|(m, _)| m == model);
    of.map(|(_, body)| body.clone()).collect()
}

fn request(stream: &TcpStream) -> Value {
    let mut from = BufReader::new(stream);
    let mut length = 0;
    loop {
        let mut line = String::new();
        from.read_line(&mut line).unwrap();
        let line = line.trim().to_ascii_lowercase();
        if let Some(n) = line.strip_prefix("content-length:") {
            length = n.trim().parse().unwrap();
        }
        if line.is_empty() {
            break;
        }
    }
    let mut body = vec![0; length];
    from.read_exact(&mut body).unwrap();
    serde_json::from_slice(&body).unwrap()
}

fn reply(mut stream: &TcpStream, said: &Value) {
    let calls = said["tool_calls"].is_array();
    let end = if calls { "tool_calls" } else { "stop" };
    let chunk = |delta: &Value, end: Value| {
        let choice = json!({ "index": 0, "delta": delta, "finish_reason": end });
        format!("data: {}\n\n", json!({ "id": "r", "choices": [choice] }))
    };
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{}{}data: [DONE]\n\n",
        chunk(said, Value::Null),
        chunk(&json!({}), end.into())
    );
}

fn script(n: usize, said: &str, code: &str) -> Value {
    let arguments = json!({ "code": code }).to_string();
    json!({ "content": said, "tool_calls": [{ "index": 0, "id": format!("c{n}"),
        "type": "function", "function": { "name": "run", "arguments": arguments } }] })
}

/// Theseus: offers the work, and later something for its crew.
fn voice(n: usize) -> Value {
    match n {
        0 => script(
            n,
            "",
            "return await thread.propose({ title: 'Draw the tides', role: 'scout',
                brief: { said: ['Two colours at most'], added: [] } });",
        ),
        1 => json!({ "content": format!("{TASTE}. Pick it and a scout draws them.") }),
        2 => {
            let code = format!(
                "return await bridge.offer({{ do: 'tell', task: 'task/2', said: ['{LATER}'], added: ['{SETTLED}'] }});"
            );
            script(n, "", &code)
        }
        _ => json!({ "content": "Pick it and its crew hears that." }),
    }
}

/// The scout: reads the talk, takes steps that fill the room, and reads it again before a limit
/// ends the run. The next run reads it as well, and reports.
fn crew(n: usize, db: &Path) -> Value {
    const AGAIN: usize = TURNS - 2;
    if n == PICKS {
        let l = Ledger::open(db).unwrap();
        let talk = l.conversation().unwrap().unwrap();
        let card = l.act_offers(talk).unwrap().remove(0);
        assert!(l.pass_on(card.id, 0, &"Told.".into()).unwrap().is_ok());
    }
    let said = match n {
        _ if n == PICKS + 1 => "Understood, from 1950 on.".to_owned(),
        _ => format!("I take step {n}."),
    };
    let code = match n {
        0 | AGAIN | TURNS => "return await thread.talk();",
        _ if n > TURNS => "report({ status: 'done', summary: 'drawn' });",
        _ => "return 'x'.repeat(9000);",
    };
    script(n, &said, code)
}

struct Ship {
    dir: tempfile::TempDir,
    setup: Setup,
    kept: Kept,
}

impl Ship {
    fn new() -> Ship {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.db");
        let (address, kept) = serve({
            let db = db.clone();
            move |model, n| match model {
                "voice" => voice(n),
                _ => crew(n, &db),
            }
        });
        let write = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "world/world.md",
            "---\ntype: World\ntitle: Tides\nstatus: stable\ntheseus:\n  vision: Show the tides.\n---\n\n# Tides\n",
        );
        let role = |model: &str, grant: &str| {
            format!(
                "---\ntype: Crew Role\ntheseus:\n  role:\n    model: here/{model}\n    fallback: []\n    grant: [{grant}]\n    turns: {TURNS}\n---\n"
            )
        };
        write(
            "world/crew/theseus.md",
            &role("voice", "thread.propose, bridge.offer"),
        );
        write("world/crew/scout.md", &role("crew", "thread.task"));
        let mut models = format!(
            "[providers.here]\napi = \"openai-completions\"\nbase_url = \"{address}\"\napi_key = \"test-key\"\n"
        );
        for (id, window) in [("voice", 1_000_000), ("crew", WINDOW)] {
            models += &format!(
                "[providers.here.models.{id}]\nname = \"{id}\"\ncontext_window = {window}\nmax_output = 4096\ninput = [\"text\"]\n"
            );
        }
        write("models.toml", &models);
        let setup = Setup {
            db,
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

    fn world(&self) -> PathBuf {
        self.dir.path().join("world")
    }

    fn ledger(&self) -> Ledger {
        Ledger::open(&self.setup.db).unwrap()
    }

    async fn say(&self, words: &str) {
        let talk = talk::conversation(&self.setup, &self.world()).unwrap();
        self.ledger().say(talk, words, None).unwrap();
        let talker = Talker::take(&self.setup).unwrap().of("bridge");
        let next = talker.next(&self.setup, &self.world(), talk, None).await;
        next.unwrap().expect("a message waits");
    }

    async fn sail(&self, task: TaskId) {
        let sailed = talk::sail_offer(&self.setup, &self.world(), task, None).await;
        sailed.unwrap();
    }
}

/// The text of the messages of `role` in a request, in order.
fn texts(request: &Value, role: &str) -> Vec<String> {
    let all = request["messages"].as_array().unwrap().iter();
    all.filter(|m| m["role"] == role)
        .map(|m| match &m["content"] {
            Value::String(text) => text.clone(),
            parts => {
                let parts = parts.as_array().unwrap().iter();
                let texts = parts.filter_map(|p| p["text"].as_str());
                texts.collect::<Vec<_>>().join("\n")
            }
        })
        .collect()
}

#[tokio::test]
async fn no_step_that_is_left_out_takes_a_word_with_it() {
    let s = Ship::new();
    s.say("Draw the tides for me. Two colours at most").await;
    let task = s.ledger().tasks(TaskStatus::Proposed).unwrap()[0].id;
    talk::start_offer(&s.setup, &s.world(), task, None).unwrap();
    s.say(LATER).await;
    s.sail(task).await;
    let l = s.ledger();
    assert!(l.cut_short(task).unwrap().is_some(), "its turns ran out");
    let again = talk::try_again(&s.setup, &s.world(), task, None, false).unwrap();
    s.sail(again).await;
    assert_eq!(l.task(again).unwrap().status, TaskStatus::Done);

    let requests = asked(&s.kept, "crew");
    assert_eq!(requests.len(), TURNS + 2);
    let (mut short, mut moved) = (0, 0);
    for (n, request) in requests.iter().enumerate() {
        let said = texts(request, "user").join("\n");
        assert!(said.contains("Your Task is task/2"), "{n}: {said}");
        assert!(request.to_string().len() / 3 < WINDOW, "{n}: it fits");
        let told = said.matches(PICKED).count();
        assert_eq!(told, usize::from(n > PICKS), "{n}: {said}");
        let left_out = said.find(LEFT_OUT);
        short += usize::from(left_out.is_some());
        if n <= PICKS {
            continue;
        }
        // whole, with whose words are whose, and before the note once the step it came after is
        // left out
        let word = &said[said.find(PICKED).unwrap()..];
        let theirs = word.find(&format!("they said: \"{LATER}\"")).unwrap();
        let added = format!("Theseus added, on the card they picked: {SETTLED}");
        assert!(theirs < word.find(&added).unwrap(), "{n}: {word}");
        if let Some(note) = left_out {
            let before = said[..note].rsplit(' ').nth(1).unwrap();
            let gone: usize = said[..note].rsplit(' ').nth(2).unwrap().parse().unwrap();
            assert_eq!(before, "steps");
            // it is heard after the step of the request it was picked in, the first being 0
            let among = gone > PICKS + 1;
            assert_eq!(said.find(PICKED).unwrap() < note, among, "{n}: {said}");
            moved += usize::from(among);
        }
    }
    assert!(short > TURNS / 3, "{short} requests left steps out");
    assert!(moved > 0);

    // the page it read first is gone with its step, and it reads the same once more
    let page = |n: usize| {
        texts(&requests[n], "tool")
            .iter()
            .any(|t| t.contains(TASTE))
    };
    assert!(page(1) && !page(TURNS - 2) && page(TURNS - 1));
    assert!(page(TURNS + 1), "also when the work goes on after a limit");
    let next = texts(&requests[TURNS], "user").join("\n");
    for part in [
        "It goes on with the work of task/2",
        "passed on from their talk with Theseus (word/1)",
        "read it with thread.talk()",
        LEFT_OUT,
    ] {
        assert!(next.contains(part), "{part}: {next}");
    }
    assert!(next.contains("Understood, from 1950 on."), "{next}");
}
