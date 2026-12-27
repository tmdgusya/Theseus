//! How smooth the bridge is: the real `theseus` in a terminal of its own, with a project, a talk
//! and a ledger made up for it, played a few seconds in one situation after the other.
//!
//!     cargo build --release && cargo run --release -p theseus-tui --example smooth -- target/release/theseus
//!
//! More words name the situations to play (`talk-3000`, `streaming`, ...); none plays all. `--size 80x24`,
//! `--secs 4`, `--room <folder>` (where the ledger lies: a folder on a disk makes its commits as slow
//! as they are), `--slow <bytes>` (a terminal that takes only so many bytes a second), `--keep`.
//! Nothing of yours is read or written, and the model is a server in here.
//!
//! The binary tells what each turn of its loop took (`THESEUS_FRAMES`, `src/meter.rs`); keys are timed
//! from here, from the moment they are written to the terminal until the frame that shows them is
//! written back. A "whole turn" is all that the thread does which takes keys, from waking until it waits
//! again. While the engine works for one key the turns go on, and the next keys wait for it: letters
//! are on screen by then, the rest shows in the time from key to frame. Times are in milliseconds: the middle, 95,
//! 99 of a hundred, and the worst.

mod proc;

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, thread};

use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Winsize, tcsetwinsize};
use rustix::time::{ClockId, clock_gettime};
use serde_json::json;
use theseus_ledger::{
    Attempt, CallKey, EntryKind, ExecutionId, Grade, Hold, Ledger, NewAttachment, NewExecution,
    NewLogEntry, NewRun, NewTask, Origin, Original, PlankSet, Ref, RunId, Status, TaskId,
    TaskStatus, image_tag,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const ANSWER: &str = "## What the issues say\n\nThe **thirty** open issues fall into three groups, and `triage` sees only the first:\n\n\
- reports without a version, which nobody can repeat\n- the export that stops at 4,096 rows\n  - also from the command line\n- 한글 파일 이름이 깨진다는 보고 *(세 건)*\n\n\
| Group | Issues | Oldest |\n|---|---:|---|\n| no version | 14 | 2026-03-02 |\n| export | 9 | 2026-05-17 |\n| 한글 이름 | 7 | 2026-06-01 |\n\n\
```rust\nfn rows(limit: usize) -> usize {\n    limit.min(4_096) // the export stops here\n}\n```\n\n\
> \"It worked before the update\" says the oldest one, and the log agrees with it.\n\n\
할 일은 세 가지입니다. 먼저 버전을 묻는 양식을 넣고, 그 다음 내보내기의 한도를 없애고, 마지막으로 파일 이름을 고칩니다. \
See [the guide](https://example.invalid/guide) for how the first is done.";

fn now() -> u64 {
    let t = clock_gettime(ClockId::Monotonic);
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

// ── what there is to show ───────────────────────────────────────────────────────

fn execution(role: &str) -> NewExecution {
    NewExecution {
        run_id: None,
        code: "const issues = await sh('gh issue list');".into(),
        origin: Origin::Waking,
        plank_set: PlankSet::default(),
        role: role.into(),
        model: Some("demo/scripted".into()),
    }
}

fn run(task: TaskId, role: &str) -> NewRun {
    NewRun {
        task,
        origin: Origin::Waking,
        role: role.into(),
        model: "demo/scripted".into(),
        plank_set: PlankSet::default(),
        world: None,
    }
}

fn call(l: &Ledger, e: ExecutionId, seq: u32, name: &str) -> Result<()> {
    let key = CallKey {
        name: name.into(),
        args_hash: theseus_ledger::content_hash(name.as_bytes()),
    };
    l.commit_intent(e, seq, &key, Grade::Safe)?;
    l.commit_done(e, seq, &json!("ok"))?;
    Ok(())
}

fn entry(l: &Ledger, e: ExecutionId, seq: u32, n: usize) -> Result<()> {
    call(l, e, seq, "log.write")?;
    l.append_log(&NewLogEntry {
        execution: e,
        seq,
        watch: if n / 40 % 2 == 0 { "day" } else { "night" }.into(),
        kind: "event".into(),
        text: format!("Read issue {n} and set its label; two others say the same.").into(),
        template: None,
        cites: vec![Ref::Exec(e)],
        signer: "scout (scripted)".into(),
        dream: false,
        corrects: None,
    })?;
    Ok(())
}

fn picture() -> Result<NewAttachment> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/answer-dark.png");
    let bytes = fs::read(&path)?;
    let side =
        |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let (width, height) = (side(16), side(20));
    Ok(NewAttachment {
        number: 1,
        name: "answer-dark.png".into(),
        media_type: "image/png".into(),
        width,
        height,
        original: Original {
            hash: theseus_ledger::content_hash(&bytes),
            media_type: "image/png".into(),
            size: bytes.len() as u64,
            width,
            height,
        },
        bytes,
        path: None,
    })
}

/// Work offered in the answer that `reply` gives, started and done.
fn offer(l: &Ledger, talk: TaskId, reply: RunId, n: usize) -> Result<()> {
    let by = l.create_call_execution(reply, "offer", &execution("theseus"))?;
    let task = l.create_task(&NewTask {
        title: format!("Ask for the version in issues of week {n}"),
        serves: "goals/hygiene.md".into(),
        status: TaskStatus::Proposed,
        parent: Some(talk),
        created_by: Some((by, 1)),
    })?;
    l.finish(by, Status::Done, &json!({"completion": {"return": null}}))?;
    l.decide_offer(task, true)?;
    let r = l.create_run(&run(task, "scout"))?;
    for k in 0..3 {
        let e = l.create_call_execution(r, &format!("o{k}"), &execution("scout"))?;
        l.finish(e, Status::Done, &json!({"completion": {"return": k}}))?;
    }
    let summary = "Asked in all of them. **Two** answered already.";
    let stop =
        json!({"reason": "report", "value": {"report": {"status": "done", "summary": summary}}});
    l.append_session(r, &[(EntryKind::End, stop)])?;
    l.set_task_status(task, TaskStatus::Done)?;
    Ok(())
}

/// A ledger with a talk of `messages`, and `executions` that work ran, four to a Task.
fn fill(at: &Path, messages: usize, executions: usize) -> Result<()> {
    let l = Ledger::open(at)?;
    for n in 0..executions / 4 {
        let task = l.create_task(&NewTask {
            title: format!("Label the issues of week {n}"),
            serves: "goals/hygiene.md".into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })?;
        let r = l.create_run(&run(task, "scout"))?;
        for k in 0..4 {
            let e = l.create_call_execution(r, &format!("c{k}"), &execution("scout"))?;
            entry(&l, e, 1, n * 4 + k)?;
            l.finish(
                e,
                Status::Done,
                &json!({"completion": {"return": {"labels": k}}}),
            )?;
        }
        let stop = json!({"reason": "report", "value": {"report": {"status": "done", "summary": "Labels set."}}});
        l.append_session(r, &[(EntryKind::End, stop)])?;
        l.set_task_status(task, TaskStatus::Done)?;
    }
    if messages > 0 {
        let talk = l.open_conversation("Talk", "world.md")?;
        let picture = picture()?;
        for n in 0..messages {
            let mut said =
                format!("What do the issues of week {n} say? 그리고 다음에는 무엇을 할까요?");
            let shows = (messages - n) % 25 == 2;
            if shows {
                said.push_str(&format!(" {}", image_tag(1, &picture.name)));
            }
            let along = match shows {
                true => std::slice::from_ref(&picture),
                false => &[],
            };
            let message = l.say_with(talk, &said, None, along, None, &[])?;
            let r = l.create_reply(message, &run(talk, "theseus"), &Attempt::default())?;
            let sent: Vec<_> = l
                .attachments(message)?
                .iter()
                .map(|a| (a.id, None))
                .collect();
            l.record_image_sends(r, &sent)?;
            if (messages - n) % 6 == 4 {
                offer(&l, talk, r, n)?;
            }
            let text = format!("Week {n}.\n\n{ANSWER}");
            let body = json!({
                "role": "assistant", "content": [{"type": "text", "text": text}], "stop_reason": "stop",
                "model": {"provider": "demo", "api": "openai-completions", "id": "scripted"},
                "usage": {"input": 0, "output": 0, "cache_read": 0, "cache_write": 0, "cost":
                    {"input": 0.0, "output": 0.0, "cache_read": 0.0, "cache_write": 0.0, "total": 0.0}},
            });
            l.append_session(
                r,
                &[
                    (EntryKind::Message, body),
                    (EntryKind::End, json!({"reason": "stop", "turns": 1})),
                ],
            )?;
        }
    }
    Ok(())
}

/// A Task under way, its run, and what holds it.
type Crew = (TaskId, RunId, Hold);

/// Crews at work: each has a Task it holds, and writes what it does to the ledger.
struct Crews {
    over: Arc<AtomicBool>,
    threads: Vec<thread::JoinHandle<()>>,
}

impl Crews {
    /// `n` of them, each of which has taken `steps` steps already.
    fn begin(db: &Path, n: usize, steps: usize) -> Result<Vec<Crew>> {
        let l = Ledger::open(db)?;
        (0..n)
            .map(|n| {
                let task = l.create_task(&NewTask {
                    title: format!("Tidy the export, part {n}"),
                    serves: "goals/hygiene.md".into(),
                    status: TaskStatus::Active,
                    parent: None,
                    created_by: None,
                })?;
                let hold =
                    Hold::take(db, &task)?.map_err(|who| format!("{task} is held by {who}"))?;
                let run = l.create_run(&run(task, "shipwright"))?;
                for k in 0..steps {
                    let e =
                        l.create_call_execution(run, &format!("s{k}"), &execution("shipwright"))?;
                    call(&l, e, 1, "sh")?;
                    entry(&l, e, 2, k)?;
                    l.finish(e, Status::Done, &json!({"completion": {"return": k}}))?;
                }
                Ok((task, run, hold))
            })
            .collect()
    }

    fn work(db: &Path, crews: Vec<Crew>, waits: bool) -> Crews {
        let over = Arc::new(AtomicBool::new(false));
        let threads = crews.into_iter().map(|(_, run, hold)| {
            let (db, over) = (db.to_owned(), over.clone());
            thread::spawn(move || {
                let _hold = hold;
                let l = Ledger::open(&db).expect("the ledger opens");
                let mut n = 0;
                if waits {
                    let long = || -> Result<()> {
                        let e = l.create_call_execution(run, "long", &execution("shipwright"))?;
                        let name = "sh".into();
                        let args_hash = theseus_ledger::content_hash(b"sh");
                        l.commit_intent(e, 1, &CallKey { name, args_hash }, Grade::Safe)?;
                        Ok(())
                    };
                    if let Err(e) = long() {
                        eprintln!("a crew could not write: {e}");
                    }
                }
                while waits && !over.load(Relaxed) {
                    thread::sleep(Duration::from_millis(50));
                }
                while !over.load(Relaxed) {
                    n += 1;
                    let step = || -> Result<()> {
                        let e = l.create_call_execution(
                            run,
                            &format!("w{n}"),
                            &execution("shipwright"),
                        )?;
                        for seq in 1..=5 {
                            call(&l, e, seq, "sh")?;
                            thread::sleep(Duration::from_millis(25));
                        }
                        entry(&l, e, 6, n)?;
                        l.finish(e, Status::Done, &json!({"completion": {"return": n}}))?;
                        Ok(())
                    };
                    if let Err(e) = step() {
                        eprintln!("a crew could not write: {e}");
                    }
                }
            })
        });
        Crews {
            threads: threads.collect(),
            over,
        }
    }

    fn end(self) {
        self.over.store(true, Relaxed);
        for t in self.threads {
            let _ = t.join();
        }
    }
}

/// What the model did.
#[derive(Default)]
struct Model {
    asked: Vec<u64>,
    /// When it had sent how many bytes of its answer.
    sent: Vec<(u64, usize)>,
}

static MODEL: Mutex<Model> = Mutex::new(Model {
    asked: Vec::new(),
    sent: Vec::new(),
});

/// Asks for an answer of which much is there already.
const AT_LENGTH: &str = "Go on at length";

/// A model that says `ANSWER` over and over, in lumps, as providers send it.
fn model() -> Result<u16> {
    fn answer(mut to: TcpStream) -> std::io::Result<()> {
        let mut heard = Vec::new();
        let mut some = [0; 65536];
        loop {
            let n = to.read(&mut some)?;
            heard.extend(&some[..n]);
            let text = String::from_utf8_lossy(&heard);
            let Some((head, body)) = text.split_once("\r\n\r\n") else {
                continue;
            };
            let long = head.lines().find_map(|l| {
                let (name, value) = l.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse().ok())?
            });
            if n == 0 || body.len() >= long.unwrap_or(0) {
                break;
            }
        }
        // the talk so far is in it too, and what was said last is at its end
        let asked = String::from_utf8_lossy(&heard);
        let at_length = asked[asked.floor_char_boundary(asked.len().saturating_sub(4000))..]
            .contains(AT_LENGTH);
        let note = |bytes: usize| {
            let mut model = MODEL.lock().expect("nobody broke");
            model.sent.push((now(), bytes));
        };
        MODEL.lock().expect("nobody broke").asked.push(now());
        to.write_all(
            b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
        )?;
        let mut bytes = 0;
        let mut say = |to: &mut TcpStream, text: &str| {
            let delta = json!({"id": "x", "choices": [{"index": 0, "delta": {"content": text}, "finish_reason": null}]});
            write!(to, "data: {delta}\n\n")?;
            bytes += text.len();
            note(bytes);
            to.flush()
        };
        if at_length {
            for _ in 0..200_000 / ANSWER.len() {
                say(&mut to, &format!("{ANSWER}\n\n"))?;
            }
        }
        let text = [ANSWER; 12].join("\n\n");
        let chars: Vec<char> = text.chars().collect();
        // four words or so at a time, now sooner, now later
        for (n, some) in chars.chunks(24).enumerate() {
            say(&mut to, &some.iter().collect::<String>())?;
            thread::sleep(Duration::from_millis([20, 5, 60, 10, 90, 15][n % 6]));
        }
        let end = json!({"id": "x", "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 10, "completion_tokens": 10}});
        write!(to, "data: {end}\n\ndata: [DONE]\n\n")
    }
    let listens = TcpListener::bind("127.0.0.1:0")?;
    let port = listens.local_addr()?.port();
    thread::spawn(move || {
        for to in listens.incoming().flatten() {
            thread::spawn(move || answer(to));
        }
    });
    Ok(port)
}

// ── the terminal ────────────────────────────────────────────────────────────────

struct Stage {
    room: PathBuf,
    db: PathBuf,
    child: Child,
    to: File,
    pty: Arc<OwnedFd>,
    bytes: Arc<AtomicU64>,
    /// When each key was pressed, and the first Enter.
    pressed: Vec<u64>,
    entered: Option<u64>,
    size: (u16, u16),
}

fn size((cols, rows): (u16, u16)) -> Winsize {
    Winsize {
        ws_col: cols,
        ws_row: rows,
        ws_xpixel: cols * 10,
        ws_ypixel: rows * 20,
    }
}

/// What a terminal that draws nothing itself answers to what it is asked.
fn replies(heard: &[u8], pictures: bool) -> Vec<u8> {
    let asked = |what: &[u8]| heard.windows(what.len()).any(|w| w == what);
    let mut out = Vec::new();
    let mut say = |what: &[u8], reply: &[u8]| {
        if asked(what) {
            out.extend(reply);
        }
    };
    say(
        b"\x1b_Gi=31",
        if pictures {
            b"\x1b_Gi=31;OK\x1b\\"
        } else {
            b"\x1b_Gi=31;no\x1b\\"
        },
    );
    say(b"\x1b[c", b"\x1b[?62;22c");
    say(b"\x1b[16t", b"\x1b[6;20;10t");
    say(b"\x1b[?2026$p", b"\x1b[?2026;2$y");
    say(b"\x1b[5n", b"\x1b[0n");
    out
}

struct Play {
    messages: usize,
    executions: usize,
    crews: usize,
    /// How many steps each crew has taken before.
    steps: usize,
    pictures: bool,
    /// The crews wait for one long command: nothing but the light over their names moves.
    waits: bool,
    act: fn(&mut Stage, Duration) -> Result<()>,
}

struct Options {
    binary: PathBuf,
    size: (u16, u16),
    secs: Duration,
    room: PathBuf,
    slow: Option<u64>,
    keep: bool,
}

fn git(at: &Path, home: &Path, args: &[&str]) -> Result<()> {
    let done = Command::new("git")
        .args([
            "-c",
            "user.name=You",
            "-c",
            "user.email=you@example.invalid",
        ])
        .args(args)
        .current_dir(at)
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdout(Stdio::null())
        .status()?;
    done.success()
        .then_some(())
        .ok_or_else(|| "git failed".into())
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let (e, to) = (e?.path(), to.to_owned());
        let to = to.join(e.file_name().unwrap_or_default());
        match e.is_dir() {
            true => copy(&e, &to)?,
            false => fs::copy(&e, &to).map(drop)?,
        }
    }
    Ok(())
}

/// Where the binary tells of its turns: not on the disk of `room`, where a write may wait and hold
/// up what it tells of.
fn frames(room: &Path) -> PathBuf {
    let memory = Path::new("/dev/shm");
    let at = match memory.is_dir() {
        true => memory.to_owned(),
        false => env::temp_dir(),
    };
    at.join(format!(
        "{}.frames",
        room.file_name().unwrap_or_default().to_string_lossy()
    ))
}

impl Stage {
    fn open(o: &Options, name: &str, play: &Play, port: u16) -> Result<(Stage, Vec<Crew>)> {
        let room = o
            .room
            .join(format!("theseus-smooth-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&room);
        let (home, project) = (room.join("home"), room.join("project"));
        for dir in ["home", "data", "config/theseus", "ship", "project/.theseus"] {
            fs::create_dir_all(room.join(dir))?;
        }
        fs::write(
            room.join("config/theseus/models.toml"),
            format!(
                "[providers.demo]\napi = \"openai-completions\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\napi_key_env = \"DEMO_KEY\"\n\
             [providers.demo.models.scripted]\ncontext_window = 9000000\nmax_output = 10000\npricing = {{ input = 0.0, output = 0.0 }}\n\
             [aliases]\ndeep = \"demo/scripted\"\nfast = \"demo/scripted\"\n"
            ),
        )?;
        if play.messages + play.executions > 0 {
            copy(
                &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../world"),
                &project.join("world"),
            )?;
            fs::create_dir_all(project.join("world/goals"))?;
            fs::write(
                project.join("world/goals/hygiene.md"),
                "---\ntype: Goal\ntitle: Repo hygiene\nstatus: stable\ntheseus:\n  horizon: epoch\n  relations:\n    - {rel: serves, to: ../world.md}\n---\n\n# Repo hygiene\n",
            )?;
        }
        fs::write(project.join(".gitignore"), ".theseus/\n")?;
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images"),
            &project.join("docs/images"),
        )?;
        git(&project, &home, &["init", "-q"])?;
        git(&project, &home, &["add", "."])?;
        git(&project, &home, &["commit", "-qm", "Begin"])?;
        let db = project.join(".theseus/ledger.sqlite");
        if play.messages + play.executions > 0 {
            // written where a commit costs nothing, and kept for the next time
            let kept = env::temp_dir().join(format!(
                "theseus-smooth-{}-{}.db",
                play.messages, play.executions
            ));
            if !kept.exists() {
                let making = kept.with_extension("making");
                for more in ["", "-wal", "-shm"] {
                    let _ = fs::remove_file(format!("{}{more}", making.display()));
                }
                fill(&making, play.messages, play.executions)?;
                fs::rename(&making, &kept)?;
            }
            fs::copy(&kept, &db)?;
        }
        let held = match play.crews {
            0 => Vec::new(),
            n => Crews::begin(&db, n, play.steps)?,
        };

        let pty = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
        grantpt(&pty)?;
        unlockpt(&pty)?;
        tcsetwinsize(&pty, size(o.size))?;
        let name = ptsname(&pty, Vec::new())?.into_string()?;
        let side = || OpenOptions::new().read(true).write(true).open(&name);
        let child = Command::new("setsid")
            .arg("--ctty")
            .arg(o.binary.canonicalize()?)
            .arg("tui")
            .current_dir(&project)
            .env_clear()
            .env("PATH", env::var_os("PATH").unwrap_or_default())
            .env("HOME", &home)
            .env("XDG_DATA_HOME", room.join("data"))
            .env("XDG_CONFIG_HOME", room.join("config"))
            .env("THESEUS_HOME", room.join("ship"))
            .env("THESEUS_FRAMES", frames(&room))
            .env("DEMO_KEY", "none")
            .env("LANG", "C.UTF-8")
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .stdin(side()?)
            .stdout(side()?)
            .stderr(File::create(room.join("stderr"))?)
            .spawn()?;
        let pty = Arc::new(pty);
        let to = File::from(pty.try_clone()?);
        let bytes = Arc::new(AtomicU64::new(0));
        let (mut from, mut back, count) = (to.try_clone()?, to.try_clone()?, bytes.clone());
        let (slow, pictures) = (o.slow, play.pictures);
        thread::spawn(move || {
            let mut some = vec![0; 1 << 16];
            let most = slow.map_or(some.len(), |s| (s as usize / 100).clamp(1, 1 << 16));
            while let Ok(n @ 1..) = from.read(&mut some[..most]) {
                let before = count.fetch_add(n as u64, Relaxed);
                if before < 1 << 16 {
                    let _ = back.write_all(&replies(&some[..n], pictures));
                }
                if slow.is_some() {
                    thread::sleep(Duration::from_millis(10));
                }
            }
        });
        let stage = Stage {
            room,
            db,
            child,
            to,
            pty,
            bytes,
            pressed: Vec::new(),
            entered: None,
            size: o.size,
        };
        Ok((stage, held))
    }

    /// Writes one key, or one paste, and notes when.
    fn press(&mut self, key: &str) -> Result<()> {
        self.pressed.push(now());
        if key == "\r" {
            self.entered.get_or_insert(now());
        }
        self.to.write_all(key.as_bytes())?;
        Ok(())
    }

    /// Holds down `keys` one after the other, at `rate` a second.
    fn hold(&mut self, keys: &[&str], rate: u32, most: Duration) -> Result<()> {
        let until = Instant::now() + most;
        for key in keys.iter().cycle() {
            if Instant::now() >= until {
                break;
            }
            self.press(key)?;
            thread::sleep(Duration::from_secs(1) / rate);
        }
        Ok(())
    }

    fn resize(&mut self, size_: (u16, u16)) -> Result<()> {
        tcsetwinsize(&*self.pty, size(size_))?;
        Ok(())
    }
}

const UP: &str = "\x1b[A";
const DOWN: &str = "\x1b[B";
const PAGE_UP: &str = "\x1b[5~";
const PAGE_DOWN: &str = "\x1b[6~";
const WORDS: [&str; 24] = [
    "W", "h", "a", "t", " ", "i", "s", " ", "n", "e", "x", "t", " ", "다", "음", "은", " ", "무",
    "엇", "?", " ", "\x7f", "\x7f", " ",
];

fn rest(_: &mut Stage, most: Duration) -> Result<()> {
    thread::sleep(most);
    Ok(())
}

fn typing(s: &mut Stage, most: Duration) -> Result<()> {
    s.hold(&WORDS, 25, most)?;
    s.press("\x15")
}

fn pasting(s: &mut Stage, most: Duration) -> Result<()> {
    let page = format!(
        "\x1b[200~{}\x1b[201~",
        [ANSWER; 4].join("\n").replace('\n', "\r")
    );
    let until = Instant::now() + most;
    while Instant::now() < until {
        s.press(&page)?;
        s.hold(&["a", "b", "c"], 25, Duration::from_millis(400))?;
        s.press("\x15")?;
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn scrolling(s: &mut Stage, most: Duration) -> Result<()> {
    s.hold(&[UP], 40, most / 3)?;
    s.hold(&[DOWN], 40, most / 6)?;
    s.hold(&[PAGE_UP], 30, most / 4)?;
    s.hold(&[PAGE_DOWN], 30, most / 4)
}

fn views(s: &mut Stage, most: Duration) -> Result<()> {
    s.hold(
        &[
            "\x1bOR", DOWN, "\r", DOWN, "\x1b", "\x1bOS", UP, UP, "\r", DOWN, "\x1b", "\x1b[15~",
            DOWN, "\r", DOWN, "\x1b", "\x1bOP",
        ],
        12,
        most,
    )
}

/// Opens the page of a crew at work, reads in it, and goes back, again and again.
fn reading(s: &mut Stage, most: Duration) -> Result<()> {
    s.hold(&["\x1bOR", DOWN], 12, Duration::from_millis(160))?;
    let until = Instant::now() + most;
    while Instant::now() < until {
        s.press("\r")?;
        thread::sleep(Duration::from_millis(400));
        s.hold(&[PAGE_UP], 25, Duration::from_millis(1000))?;
        s.press("\x1b")?;
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn resizing(s: &mut Stage, most: Duration) -> Result<()> {
    let (w, h) = s.size;
    let until = Instant::now() + most;
    for n in 0.. {
        if Instant::now() >= until {
            break;
        }
        s.resize((w - n % 20, h - n % 7))?;
        thread::sleep(Duration::from_millis(33));
    }
    s.resize((w, h))
}

fn streaming(s: &mut Stage, most: Duration) -> Result<()> {
    streams(s, "Go on", most)
}

fn long_answer(s: &mut Stage, most: Duration) -> Result<()> {
    streams(s, AT_LENGTH, most)
}

fn streams(s: &mut Stage, words: &str, most: Duration) -> Result<()> {
    s.press(words)?;
    s.pressed.truncate(s.pressed.len() - 1);
    for _ in words.chars() {
        s.pressed.push(now());
    }
    s.press("\r")?;
    // the first words come when the model has them, which is told of by itself
    let asked = Instant::now();
    let silent = || MODEL.lock().map_or(true, |m| m.sent.is_empty());
    while silent() && asked.elapsed() < Duration::from_secs(20) {
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(most / 3);
    s.hold(&WORDS, 12, most / 3)?;
    s.press("\x15")?;
    s.hold(&[UP, UP, UP, DOWN, DOWN, DOWN], 25, most / 3)?;
    // Esc on the empty box stops it
    s.press("\x1b")?;
    thread::sleep(Duration::from_millis(300));
    Ok(())
}

/// Sends one message after the other; all but the first wait for their answer.
fn asking(s: &mut Stage, most: Duration) -> Result<()> {
    let until = Instant::now() + most;
    while Instant::now() < until {
        s.hold(&["a", "n", "d", "?"], 25, Duration::from_millis(155))?;
        s.press("\r")?;
        thread::sleep(Duration::from_millis(300));
    }
    s.press("\x1b")?;
    thread::sleep(Duration::from_millis(300));
    Ok(())
}

fn plays() -> Vec<(&'static str, Play)> {
    let play = |messages, executions, crews, act: fn(&mut Stage, Duration) -> Result<()>| Play {
        messages,
        executions,
        crews,
        steps: 0,
        pictures: false,
        waits: false,
        act,
    };
    vec![
        ("home", play(0, 0, 0, rest)),
        ("home-typing", play(0, 0, 0, typing)),
        ("rest", play(300, 400, 0, rest)),
        ("rest-crews", play(300, 400, 4, rest)),
        (
            "glimmer",
            Play {
                waits: true,
                ..play(3000, 8000, 4, rest)
            },
        ),
        ("talk-30", play(30, 400, 0, scrolling)),
        ("talk-300", play(300, 400, 0, scrolling)),
        ("talk-3000", play(3000, 400, 0, scrolling)),
        ("typing", play(3000, 400, 0, typing)),
        ("pasting", play(3000, 400, 0, pasting)),
        ("ledger-8000", play(300, 8000, 0, scrolling)),
        ("views-8000", play(300, 8000, 0, views)),
        ("crews", play(3000, 8000, 4, scrolling)),
        ("crews-typing", play(3000, 8000, 4, typing)),
        ("ten", play(3000, 8000, 10, scrolling)),
        ("ten-typing", play(3000, 8000, 10, typing)),
        ("streaming", play(300, 400, 0, streaming)),
        ("streaming-crews", play(3000, 8000, 4, streaming)),
        ("streaming-long", play(300, 400, 0, long_answer)),
        ("asking", play(300, 400, 0, asking)),
        ("asking-crews", play(3000, 8000, 4, asking)),
        (
            "work",
            Play {
                steps: 500,
                ..play(300, 8000, 4, reading)
            },
        ),
        ("resizing", play(3000, 400, 0, resizing)),
        (
            "pictures",
            Play {
                pictures: true,
                ..play(300, 400, 0, scrolling)
            },
        ),
    ]
}

// ── what came of it ─────────────────────────────────────────────────────────────

/// The middle, 95 and 99 of a hundred, and the worst, of nanoseconds as milliseconds.
fn spread(mut all: Vec<u64>) -> String {
    all.sort_unstable();
    let at = |p: f64| match all.len() {
        0 => 0.0,
        n => all[((n as f64 * p) as usize).min(n - 1)] as f64 / 1e6,
    };
    format!(
        "{:6.2} {:6.2} {:6.2} {:7.2}",
        at(0.5),
        at(0.95),
        at(0.99),
        at(1.0)
    )
}

/// How the answer came to the screen: how evenly, and how long after the model had sent it.
/// `frames` are when each frame that changed something was shown, and how much of it was there.
fn told(frames: &[(u64, u64)], enter: Option<u64>) {
    let Model { asked, sent } = std::mem::take(&mut *MODEL.lock().expect("nobody broke"));
    let Some((first, _)) = sent.first() else {
        return;
    };
    let (mut apart, mut letters, mut behind) = (Vec::new(), Vec::new(), Vec::new());
    let mut last: Option<(u64, u64)> = None;
    for (at, said) in frames {
        match last {
            Some((_, before)) if *said == before => continue,
            Some((then, before)) if *said > before && before > 0 => {
                apart.push(at - then);
                letters.push((said - before) * 1_000_000);
            }
            _ => {}
        }
        last = (*said > 0).then_some((*at, *said));
    }
    for (sent, bytes) in &sent {
        let mut after = frames.iter().filter(|(at, _)| at >= sent);
        // while somebody reads further up nothing of it is in view
        let seen = after.find(|(_, said)| *said == 0 || *said >= *bytes as u64);
        if let Some((at, 1..)) = seen {
            behind.push(at - sent);
        }
    }
    println!("  {:<14} {}", "words apart", spread(apart));
    println!("  {:<14} {}   (bytes)", "words a step", spread(letters));
    println!("  {:<14} {}", "words behind", spread(behind));
    let ms = |from: Option<u64>, to: Option<u64>| {
        let took = from.zip(to).map(|(from, to)| to.saturating_sub(from));
        took.map_or("?".into(), |t| format!("{} ms", t / 1_000_000))
    };
    let words = frames.iter().find(|(_, said)| *said > 0).map(|(at, _)| *at);
    println!(
        "  the model was asked {} after Enter; its first words were on screen {} after it sent them",
        ms(enter, asked.first().copied()),
        ms(Some(*first), words)
    );
}

fn play(o: &Options, name: &str, play: &Play, port: u16) -> Result<()> {
    let (mut s, held) = Stage::open(o, name, play, port)?;
    // on a busy disk it takes a while to open
    let opens = Instant::now();
    while s.bytes.load(Relaxed) < 2000 && opens.elapsed() < Duration::from_secs(30) {
        thread::sleep(Duration::from_millis(20));
    }
    let crews = Crews::work(&s.db, held, play.waits);
    thread::sleep(Duration::from_millis(2000));
    *MODEL.lock().expect("nobody broke") = Model::default();
    let pid = s.child.id();
    let threads = proc::threads(pid)?;
    let (from, bytes, begun) = (now(), s.bytes.load(Relaxed), Instant::now());
    let done = (play.act)(&mut s, o.secs);
    thread::sleep(Duration::from_millis(300));
    let (to, took) = (now(), begun.elapsed());
    let threads = proc::between(&threads, &proc::threads(pid)?);
    let memory = proc::memory(pid)?;
    let ms = took.as_secs_f64() * 1000.0;
    let cpu = threads.iter().map(|t| t.cpu).sum::<f64>() / ms * 100.0;
    let bytes = s.bytes.load(Relaxed) - bytes;
    for _ in 0..3 {
        let _ = s.to.write_all(b"\x03");
        thread::sleep(Duration::from_millis(100));
    }
    crews.end();
    thread::sleep(Duration::from_millis(300));
    let _ = s.child.kill();
    let _ = s.child.wait();
    done?;

    let lines_of = fs::read_to_string(frames(&s.room))?;
    fs::remove_file(frames(&s.room))?;
    let mut lines = lines_of.lines();
    let names: Vec<&str> = lines.next().unwrap_or_default().split(' ').collect();
    let turns: Vec<Vec<u64>> = lines
        .map(|l| l.split(' ').filter_map(|n| n.parse().ok()).collect())
        .filter(|t: &Vec<u64>| t.len() == names.len())
        .collect();
    let col = |name: &str| names.iter().position(|n| *n == name).expect("a column");
    let (begin, end, keys, shown, wrote) = (
        col("begin"),
        col("end"),
        col("keys"),
        col("shown"),
        col("bytes"),
    );
    let there: Vec<&Vec<u64>> = turns
        .iter()
        .filter(|t| t[begin] >= from && t[end] <= to)
        .collect();
    let frames: Vec<&&Vec<u64>> = there.iter().filter(|t| t[wrote] > 0).collect();
    let of = |name: &str| spread(frames.iter().map(|t| t[col(name)]).collect());

    // the nth key pressed is the nth key taken
    let mut takes = Vec::new();
    for (i, t) in turns.iter().enumerate().filter(|(_, t)| t[begin] >= from) {
        takes.extend(std::iter::repeat_n(i, t[keys] as usize));
    }
    let seen: Vec<u64> = s
        .pressed
        .iter()
        .zip(&takes)
        .filter_map(|(pressed, i)| {
            let frame = turns[*i..].iter().find(|t| t[shown] > 0)?;
            Some(frame[shown].saturating_sub(*pressed))
        })
        .collect();

    let load = fs::read_to_string("/proc/loadavg")?;
    println!(
        "\n{name} · {}x{} · {} messages, {} executions, {} crews · load {}",
        o.size.0,
        o.size.1,
        play.messages,
        play.executions,
        play.crews,
        load.split(' ').next().unwrap_or("?")
    );
    let rate = frames.len() as f64 / took.as_secs_f64();
    let apart = frames
        .windows(2)
        .map(|f| f[1][shown] - f[0][shown])
        .collect();
    println!(
        "  frames {:5} ({rate:.0}/s) · {} KB · CPU {cpu:.1}%",
        frames.len(),
        bytes / 1024
    );
    println!("  threads {}", proc::busiest(&threads, ms));
    println!("  memory {memory}");
    if names.contains(&"light") {
        let only = frames.iter().filter(|t| t[col("light")] > 0).count();
        println!("  only the light moved in {only} of the frames");
    }
    println!("  {:<14}    p50    p95    p99   worst", "ms");
    if !seen.is_empty() {
        println!(
            "  {:<14} {}   ({} of {} keys)",
            "key to frame",
            spread(seen.clone()),
            seen.len(),
            s.pressed.len()
        );
    }
    println!(
        "  {:<14} {}",
        "whole turn",
        spread(there.iter().map(|t| t[end] - t[begin]).collect())
    );
    println!(
        "  {:<14} {}",
        "of which CPU",
        spread(there.iter().map(|t| t[col("cpu")]).collect())
    );
    for name in ["handle", "refresh", "layout", "diff", "write"] {
        println!("    {name:<12} {}", of(name));
    }
    println!("  {:<14} {}", "frames apart", spread(apart));
    if names.contains(&"said") {
        let said = col("said");
        let frames: Vec<_> = frames.iter().map(|t| (t[shown], t[said])).collect();
        told(&frames, s.entered);
    }
    println!(
        "  {:<14} {}   (KB)",
        "frame size",
        spread(frames.iter().map(|t| t[wrote] * 1000).collect())
    );
    if o.keep {
        println!("  {}", s.room.display());
    } else {
        fs::remove_dir_all(&s.room)?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut o = Options {
        binary: PathBuf::new(),
        size: (120, 40),
        secs: Duration::from_secs(4),
        room: env::temp_dir(),
        slow: None,
        keep: false,
    };
    let mut names = Vec::new();
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} wants a value"));
        match arg.as_str() {
            "--size" => {
                let size = value()?;
                let (w, h) = size.split_once('x').ok_or("--size 120x40")?;
                o.size = (w.parse()?, h.parse()?);
            }
            "--secs" => o.secs = Duration::from_secs_f64(value()?.parse()?),
            "--room" => o.room = value()?.into(),
            "--slow" => o.slow = Some(value()?.parse()?),
            "--keep" => o.keep = true,
            _ if o.binary.as_os_str().is_empty() => o.binary = arg.into(),
            _ => names.push(arg),
        }
    }
    if !o.binary.exists() {
        return Err("name the binary first, such as target/release/theseus".into());
    }
    let port = model()?;
    for (name, p) in plays() {
        if names.is_empty() || names.iter().any(|n| n == name) {
            play(&o, name, &p, port)?;
        }
    }
    Ok(())
}
