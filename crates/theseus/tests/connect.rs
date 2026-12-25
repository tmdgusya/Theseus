//! `theseus models`, `model`, `login` and `logout` end to end: the real binary with a home of its
//! own and an empty environment, and servers on this machine for providers.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{Value, json};
use theseus_host::ledger::{Ledger, NewTask, TaskStatus};

const OPUS: &str = "anthropic/claude-opus-5-5";

struct Home {
    dir: tempfile::TempDir,
    env: Vec<(&'static str, &'static str)>,
}

impl Home {
    fn new(env: &[(&'static str, &'static str)]) -> Home {
        Home {
            dir: tempfile::tempdir().unwrap(),
            env: env.to_vec(),
        }
    }

    fn config(&self, name: &str) -> PathBuf {
        self.dir.path().join("config/theseus").join(name)
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.config(name)).unwrap_or_default()
    }

    fn write_models(&self, text: &str) {
        std::fs::create_dir_all(self.config("")).unwrap();
        std::fs::write(self.config("models.toml"), text).unwrap();
    }

    fn run(&self, args: &[&str], stdin: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_theseus"))
            .env_remove("THESEUS_UNDER")
            .args(args)
            .current_dir(self.dir.path())
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.dir.path())
            .env("XDG_CONFIG_HOME", self.dir.path().join("config"))
            .envs(self.env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // One that never reads its stdin may be gone already.
        let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
        child.wait_with_output().unwrap()
    }

    fn ok(&self, args: &[&str], stdin: &str) -> String {
        let out = self.run(args, stdin);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "theseus {args:?}: {stderr}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn fails(&self, args: &[&str], stdin: &str) -> String {
        let out = self.run(args, stdin);
        assert!(!out.status.success(), "theseus {args:?} did not fail");
        String::from_utf8(out.stderr).unwrap()
    }
}

/// Serves what `answer` makes of each request's path and body. Returns its address.
fn server(answer: impl Fn(&str, &str) -> Value + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.unwrap();
            let (mut text, mut chunk) = (String::new(), [0; 4096]);
            loop {
                let n = socket.read(&mut chunk).unwrap();
                text.push_str(&String::from_utf8_lossy(&chunk[..n]));
                let length = text.lines().find_map(|line| {
                    let (name, value) = line.split_once(": ")?;
                    let length = name.eq_ignore_ascii_case("content-length");
                    length.then(|| value.trim().parse::<usize>().unwrap())
                });
                let body = text.split_once("\r\n\r\n").map(|(_, body)| body.len());
                if n == 0 || body.is_some_and(|got| got >= length.unwrap_or(0)) {
                    break;
                }
            }
            let path = text.split(' ').nth(1).unwrap_or_default().to_owned();
            let body = text.split_once("\r\n\r\n").map_or("", |(_, body)| body);
            let reply = answer(&path, body).to_string();
            let _ = write!(
                socket,
                "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    address
}

#[test]
fn models_are_listed_filtered_and_say_whether_they_can_be_called() {
    let home = Home::new(&[("ANTHROPIC_API_KEY", "k")]);
    assert_eq!(home.ok(&["models"], "").lines().count(), 1752);
    let opus = home.ok(&["models", "OPUS 5", "--provider", "anthropic"], "");
    assert!(
        opus.lines()
            .any(|l| l.starts_with(OPUS) && l.ends_with("ready · ANTHROPIC_API_KEY")),
        "{opus}"
    );
    assert!(opus.lines().all(|l| l.contains("opus")), "{opus}");
    let openai = home.ok(&["models", "--provider", "openai"], "");
    assert!(openai.lines().all(|l| l.ends_with("no key")), "{openai}");
    // Ready: the provider with a key, and those that need none.
    let ready: Value =
        serde_json::from_str(&home.ok(&["models", "--ready", "--json"], "")).unwrap();
    let ready = ready.as_array().unwrap();
    assert!(ready.iter().any(|m| m["model"] == OPUS));
    assert!(
        ready.iter().all(|m| m["ready"] == true
            && ["anthropic", "ollama"].contains(&m["provider"].as_str().unwrap())),
        "{ready:?}"
    );
    assert!(
        home.fails(&["models", "no such model"], "")
            .contains("no model matches")
    );
    assert!(
        home.fails(&["models", "--provider", "nobody"], "")
            .contains("there is no provider `nobody`; `theseus login` lists them")
    );
}

#[test]
fn a_key_from_stdin_connects_a_provider_and_the_first_model_is_fast_too() {
    let home = Home::new(&[]);
    let before = home.ok(&["model"], "");
    assert!(before.contains("deep   no model"), "{before}");
    assert!(
        before.contains(
            "`deep` names no model yet; `theseus login` connects a provider and `theseus model deep <provider/id>` names its model"
        ),
        "{before}"
    );
    let refused = home.fails(&["model", "deep", OPUS], "");
    assert_eq!(
        refused,
        "theseus: Anthropic has no key; `theseus login anthropic` connects it\n"
    );

    let said = home.ok(&["login", "anthropic", "--key"], "sk-secret\n");
    assert!(said.starts_with("Anthropic is connected\n"), "{said}");
    assert!(!said.contains("sk-secret"));
    assert!(home.read("auth.json").contains("sk-secret"));
    let said = home.ok(&["model", "deep", OPUS], "");
    assert_eq!(
        said,
        format!("deep is {OPUS}\nfast had none and is it too\n")
    );
    let mode = std::fs::metadata(home.config("models.toml")).unwrap();
    assert_eq!(mode.permissions().mode() & 0o777, 0o600);
    let after = home.ok(&["model"], "");
    assert_eq!(
        after,
        format!("deep   {OPUS}  ready · stored key\nfast   {OPUS}  ready · stored key\n")
    );

    assert_eq!(
        home.ok(&["logout", "anthropic"], ""),
        "forgot what was stored for Anthropic\n"
    );
    assert!(!home.read("auth.json").contains("sk-secret"));
    let after = home.ok(&["model"], "");
    assert!(
        after.contains(&format!(
            "`deep` is {OPUS}, and Anthropic has no key; `theseus login anthropic` connects it"
        )),
        "{after}"
    );
    // Connecting a model lays down no ship.
    let left: Vec<_> = std::fs::read_dir(home.dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["config"]);
}

#[test]
fn a_provider_that_needs_a_setting_is_asked_for_it_before_the_key() {
    let home = Home::new(&[]);
    let id = "cloudflare-workers-ai";
    let refused = home.fails(&["login", id], "");
    assert!(refused.contains("needs CLOUDFLARE_ACCOUNT_ID"), "{refused}");
    assert!(
        home.fails(&["login", id], "acc-1\n")
            .contains("no key was given")
    );
    home.ok(&["login", id], "acc-1\nsk-1\n");
    let stored: Value = serde_json::from_str(&home.read("auth.json")).unwrap();
    assert_eq!(
        stored[id],
        json!({"type": "key", "key": "sk-1", "vars": {"CLOUDFLARE_ACCOUNT_ID": "acc-1"}})
    );
    assert!(
        home.fails(&["login", "ollama"], "")
            .contains("needs no key")
    );
    let codex = home.fails(&["login", "openai-codex", "--key"], "k\n");
    assert!(codex.contains("takes no key, only its sign-in"), "{codex}");
}

/// The Radius gateway issues its own tokens, so its sign-in can be pointed at this machine.
#[test]
fn a_sign_in_shows_its_page_and_code_and_ends_ready() {
    let home = Home::new(&[]);
    let address = server(|path, body| match path {
        "/v1/oauth/device" => json!({
            "device_code": "d1", "user_code": "ABCD-1234", "interval": 1, "expires_in": 60,
            "verification_uri": "http://127.0.0.1/enter",
        }),
        "/v1/oauth/token" if body.contains("device_code=d1") => {
            json!({"access_token": "a1", "refresh_token": "r1", "expires_in": 3600})
        }
        _ => json!({"error": "unexpected"}),
    });
    home.write_models(&format!(
        "[providers.radius]\nbase_url = \"{address}/v1\"\n"
    ));
    // The second way: a code on another device.
    let said = home.ok(&["login", "radius"], "2\n");
    assert!(
        said.contains("Open http://127.0.0.1/enter on any device and enter the code ABCD-1234"),
        "{said}"
    );
    assert!(said.contains("Radius is connected"), "{said}");
    let ready = home.ok(&["models", "--provider", "radius"], "");
    assert!(
        ready.lines().all(|l| l.ends_with("ready · signed in")),
        "{ready}"
    );
    // Without an answer there is no sign-in.
    home.ok(&["logout", "radius"], "");
    home.fails(&["login", "radius"], "");
    assert!(!home.read("auth.json").contains("a1"));
}

#[test]
fn a_catalog_given_is_the_one_written() {
    let home = Home::new(&[("ANTHROPIC_API_KEY", "k")]);
    home.ok(
        &["model", "fast", OPUS, "--catalog", "mine/models.toml"],
        "",
    );
    let written = std::fs::read_to_string(home.dir.path().join("mine/models.toml")).unwrap();
    assert_eq!(written, format!("[aliases]\nfast = \"{OPUS}\"\n"));
    assert!(!home.config("models.toml").exists());
    let shown = home.ok(&["model", "--catalog", "mine/models.toml"], "");
    assert!(shown.contains(&format!("fast   {OPUS}  ready")), "{shown}");
}

#[test]
fn a_run_without_a_model_or_a_key_names_the_commands_that_help() {
    let home = Home::new(&[]);
    let refused = home.fails(&["run", "Sort the notes"], "");
    assert!(
        refused.contains("unknown model or alias `deep`"),
        "{refused}"
    );
    for command in ["`theseus login`", "`theseus model deep <provider/id>`"] {
        assert!(refused.contains(command), "{refused}");
    }
    home.write_models(&format!("[aliases]\ndeep = \"{OPUS}\"\n"));
    let out = home.run(&["run", "Sort the notes"], "");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success());
    assert!(said.contains("ANTHROPIC_API_KEY"), "{said}");
    assert!(
        said.contains("`theseus login anthropic` connects it"),
        "{said}"
    );
}

#[test]
fn talking_and_starting_an_offer_without_a_model_name_the_same_commands_and_record_nothing() {
    let home = Home::new(&[]);
    let say = ["say", "hello"];
    let refused = home.fails(&say, "");
    assert_eq!(
        refused,
        "theseus: no model is connected. `deep` names no model yet; `theseus login` connects a provider and `theseus model deep <provider/id>` names its model (/models on the bridge does both)\n"
    );
    home.write_models(&format!(
        "[aliases]\ndeep = \"{OPUS}\"\nfast = \"{OPUS}\"\n"
    ));
    let why = format!(
        "`deep` is {OPUS}, and Anthropic has no key; `theseus login anthropic` connects it\n"
    );
    assert_eq!(
        home.fails(&say, ""),
        format!("theseus: no model is connected. {why}")
    );
    let db = home.dir.path().join("ledger.db");
    let l = Ledger::open(&db).unwrap();
    let talk = l.open_conversation("Talk", "world.md").unwrap();
    let offer = l
        .create_task(&NewTask {
            title: "Tidy".into(),
            serves: "world.md".into(),
            status: TaskStatus::Proposed,
            parent: Some(talk),
            created_by: None,
        })
        .unwrap();
    std::fs::create_dir(home.dir.path().join("w")).unwrap();
    let world = "---\ntype: World\ntitle: W\nstatus: stable\n---\n\n# W\n";
    std::fs::write(home.dir.path().join("w/world.md"), world).unwrap();
    let ship = ["--db", "ledger.db", "--world", "w"];
    let task = offer.to_string();
    let start = [&["start", &*task][..], &ship].concat();
    assert_eq!(home.fails(&start, ""), format!("theseus: {why}"));
    assert_eq!(
        home.fails(&[&say[..], &ship].concat(), ""),
        format!("theseus: no model is connected. {why}")
    );
    assert!(l.talk(talk).unwrap().is_empty());
    assert_eq!(l.task(offer).unwrap().status, TaskStatus::Proposed);
}

/// A key that landed in the wrong place of a settings file is in nothing that any command says of
/// the mistake, nor in what it leaves behind.
#[test]
fn a_settings_file_with_a_mistake_is_named_and_never_quoted() {
    const KEYS: [&str; 2] = ["sk-misplaced", "1234567890"];
    let models = [
        "[providers.x]\napi_key = 1234567890\n",
        "[providers.x]\nsk-misplaced = \"k\"\n",
        "[providers.x]\napi_key = sk-misplaced\n",
        "[providers.sk-misplaced]\nname = \"X\"\n",
        "[providers.x]\nheaders = \"Bearer sk-misplaced\"\n",
        "[providers.x.models.m]\ninput = [\"sk-misplaced\"]\n",
        "[providers.x.models.m]\nthinking = [\"sk-misplaced\"]\n",
        "[aliases]\ndeep = \"sk-misplaced\"\n",
        "[aliases]\nsk-misplaced = 1234567890\n",
        "sk-misplaced\n",
    ];
    let config = [
        "[budget]\ndaily = \"sk-misplaced\"\n",
        "[budget]\nsk-misplaced = 1\n",
        "[budget]\ndaily = { cost = \"sk-misplaced\" }\n",
        "[dreaming]\ntime = \"sk-misplaced\"\n",
        "[dreaming]\nexecutions = \"sk-misplaced\"\n",
        "[bridge]\nautonomy = \"sk-misplaced\"\n",
        "[bridge]\nautonomy = 1234567890\n",
        "[bridge]\nsk-misplaced = 1234567890\n",
        "[dreaming]\nmodel = \"sk-misplaced\"\n",
        "sk-misplaced\n",
    ];
    let auth = [
        r#"{"anthropic": {"key": 1234567890}}"#,
        r#"{"anthropic": "sk-misplaced"}"#,
        r#"{"anthropic": {"sk-misplaced": "x"}}"#,
        r#"["sk-misplaced"]"#,
        r#"{"anthropic": {"type": "sk-misplaced", "key": "sk-misplaced"}}"#,
        "sk-misplaced",
    ];
    let files = (models.iter().map(|t| ("models.toml", *t)))
        .chain(config.iter().map(|t| ("config.toml", *t)))
        .chain(auth.iter().map(|t| ("auth.json", *t)));
    for (file, text) in files {
        let home = Home::new(&[]);
        home.write_models(&format!(
            "[aliases]\ndeep = \"{OPUS}\"\nfast = \"{OPUS}\"\n"
        ));
        std::fs::write(home.config(file), text).unwrap();
        let project = home.dir.path();
        std::fs::create_dir(project.join("world")).unwrap();
        let world = "---\ntype: World\ntitle: W\nstatus: stable\n---\n\n# W\n";
        std::fs::write(project.join("world/world.md"), world).unwrap();
        let mut named = false;
        for args in [
            &["models", "opus"][..],
            &["model", "fast", OPUS],
            &["say", "hi"],
            &["run", "world.md"],
            &["dream", "now"],
            &["budget"],
            &["tui"],
        ] {
            let out = home.run(args, "");
            let said = [out.stdout, out.stderr].concat();
            let said = String::from_utf8_lossy(&said);
            named |= said.contains(&format!("{file}, line ")) || said.contains(" (line ");
            for key in KEYS {
                assert!(!said.contains(key), "{args:?} on {text}\n{said}");
            }
        }
        // a model's name is well-formed there, whatever it is
        assert!(
            named || text.contains("model ="),
            "no command says where: {text}"
        );
        assert_eq!(home.read(file), text, "the file is as it was");
        for left in left_in(project) {
            if left.starts_with(home.config("")) {
                continue;
            }
            let bytes = std::fs::read(&left).unwrap();
            for key in KEYS {
                let held = bytes.windows(key.len()).any(|w| w == key.as_bytes());
                assert!(!held, "{key} is in {}: {text}", left.display());
            }
        }
    }
}

/// Every file under `dir`.
fn left_in(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        match path.is_dir() {
            true => out.extend(left_in(&path)),
            false => out.push(path),
        }
    }
    out
}

/// A key goes to the store and to its provider, never to what a run leaves behind.
#[test]
fn a_stored_key_is_in_no_event_and_no_ledger() {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let paths = seen.clone();
    let address = server(move |path, _| {
        paths.lock().unwrap().push(path.to_owned());
        json!({"error": {"message": "you sent sk-secret-9 and that is wrong"}})
    });
    let home = Home::new(&[]);
    home.write_models(&format!(
        "[providers.p]\napi = \"openai-completions\"\nbase_url = \"{address}\"\napi_key_env = \"P_KEY\"\n[providers.p.models.m]\ncontext_window = 1000\nmax_output = 100\n"
    ));
    home.ok(&["login", "p"], "sk-secret-9\n");
    home.ok(&["model", "deep", "p/m"], "");
    let args = [
        "run",
        "Sort",
        "--events",
        "events.jsonl",
        "--db",
        "ledger.db",
        "--world",
        "w",
    ];
    std::fs::create_dir(home.dir.path().join("w")).unwrap();
    let world =
        "---\ntype: World\ntitle: W\nstatus: stable\ntheseus:\n  vision: Tidy.\n---\n\n# W\n";
    std::fs::write(home.dir.path().join("w/world.md"), world).unwrap();
    let out = home.run(&args, "");
    assert_eq!(*seen.lock().unwrap(), ["/chat/completions"]);
    assert!(!String::from_utf8_lossy(&out.stdout).contains("sk-secret-9"));
    assert!(!String::from_utf8_lossy(&out.stderr).contains("sk-secret-9"));
    for file in std::fs::read_dir(home.dir.path()).unwrap() {
        let path = file.unwrap().path();
        if path.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            let found = bytes.windows(11).any(|w| w == b"sk-secret-9");
            assert!(!found, "{}", path.display());
        }
    }
}
