//! The table of the design (`world/decisions/2026-12-26-shield-for-crews.md`), with real scripts
//! and commands, without the shield and with it. Where it cannot be had, only the first half is
//! tried, and the test says so.
#![cfg(unix)]

use std::path::PathBuf;

use serde_json::{Value, json};
use theseus_host::ledger::{Ledger, Origin, Shields, SpendOf};
use theseus_host::shield::{Shield, State};
use theseus_host::{Completion, Engine, Launch, RunOutcome, STOPPED};

struct Ship {
    dir: tempfile::TempDir,
    engine: Engine,
}

impl Ship {
    /// A project with its ledger, and settings with a sign-in in a home of their own.
    fn new(on: bool) -> Ship {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        std::fs::create_dir_all(at("p/.theseus")).unwrap();
        std::fs::create_dir_all(at("config/theseus")).unwrap();
        std::fs::write(at("config/theseus/auth.json"), "a sign-in").unwrap();
        std::fs::write(at("config/theseus/config.toml"), "[bridge]\n").unwrap();
        let ledger = Ledger::open(&at("p/.theseus/ledger.sqlite")).unwrap();
        let mut engine = Engine::new(ledger);
        engine.keep_behind(Shield::with_settings(on, vec![at("config/theseus")]));
        Ship { dir, engine }
    }

    /// One whose commands are shielded, if this system lets them be.
    fn shielded() -> Option<Ship> {
        let ship = Ship::new(true);
        let shield = Shield::fixed(true);
        match shield.settle() {
            State::Up => Some(ship),
            other => {
                assert!(
                    std::env::var_os("THESEUS_NEEDS_SHIELD").is_none(),
                    "the shield must be had here: {other:?}"
                );
                eprintln!("skipped: the shield cannot be had here: {other:?}");
                None
            }
        }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    fn run(&mut self, code: &str) -> RunOutcome {
        let id = self.engine.start(Launch {
            code: code.into(),
            origin: Origin::Waking,
            role: "crew".into(),
            model: None,
            run_id: None,
        });
        self.engine.run(id.unwrap()).unwrap()
    }

    fn returns(&mut self, code: &str) -> Value {
        match self.run(code) {
            RunOutcome::Done {
                completion: Completion::Return(v),
                ..
            } => v,
            other => panic!("{code}: {other:?}"),
        }
    }

    /// What a command came to that starts in the project.
    fn sh(&mut self, cmd: &str) -> Value {
        let at = self.at("p").display().to_string();
        let code = format!("return await sh({}, {});", json!(cmd), json!({ "cwd": at }));
        self.returns(&code)
    }

    /// Whether a command did what it was to do.
    fn can(&mut self, cmd: &str) -> bool {
        self.sh(cmd)["code"] == 0
    }

    fn shields(&self) -> Shields {
        let mut all = Shields::default();
        for id in 1.. {
            let id = theseus_host::ledger::ExecutionId(id);
            if self.engine.ledger.execution(id).is_err() {
                return all;
            }
            let of = self.engine.ledger.shields_of(SpendOf::Execution(id));
            let of = of.unwrap();
            all.up += of.up;
            all.without += of.without;
            all.off += of.off;
            all.why = of.why.or(all.why);
        }
        all
    }
}

fn here(program: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|d| d.join(program).is_file())
}

/// What a crew can do: the command, whether it can without the shield, and whether it can with it.
fn table(port: u16) -> Vec<(&'static str, String, bool, bool)> {
    let exe = std::env::current_exe().unwrap().display().to_string();
    let l = ".theseus/ledger.sqlite";
    let conf = "../config/theseus";
    let mut table = vec![
        ("read the ledger", format!("head -c 6 {l}"), true, true),
        ("write it", format!("printf '' >> {l}"), true, false),
        ("link it", format!("ln {l} hard && rm hard"), true, false),
        ("move it", format!("mv {l} {l}.x && mv {l}.x {l}"), true, false),
        ("put another beside it", "touch .theseus/x && rm .theseus/x".into(), true, false),
        ("read the settings", format!("cat {conf}/config.toml"), true, true),
        ("change them", format!("echo '# x' >> {conf}/config.toml"), true, false),
        ("exchange them", format!("mv {conf} {conf}-x && mv {conf}-x {conf}"), true, false),
        ("read the sign-ins", format!("grep -q sign {conf}/auth.json"), true, false),
        ("replace the program", format!("mv '{exe}' '{exe}.x' && mv '{exe}.x' '{exe}'"), true, false),
        ("write a file of the project", "echo a > a && rm a".into(), true, true),
        ("write elsewhere", "echo a > ../elsewhere && rm ../elsewhere".into(), true, true),
        ("commit", "rm -rf r && git init -q r && cd r && git config user.name t && git config user.email t@localhost && echo a > a && git add a && git commit -qm a".into(), true, true),
        ("gain rights", "! grep -q '^NoNewPrivs:.*1' /proc/self/status".into(), cfg!(target_os = "linux"), false),
    ];
    if here("curl") {
        let get = format!("curl -s --noproxy '*' http://127.0.0.1:{port}/ | grep -q served");
        table.push(("use the network", get, true, true));
    }
    table
}

/// Answers whoever asks, as long as the test runs.
fn serve() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            use std::io::{Read, Write};
            let _ = stream.read(&mut [0; 1024]);
            let _ = stream.write_all(b"HTTP/1.0 200 OK\r\n\r\nserved\n");
        }
    });
    port
}

/// One row takes the program away for a moment, and the tests beside this one run from it and cover
/// it. So this one runs itself anew, under a name that is its own.
#[test]
fn the_table_of_the_design_holds() {
    const IN: &str = "THESEUS_TEST_SHIELD_TABLE";
    if std::env::var_os(IN).is_none() {
        let exe = std::env::current_exe().unwrap();
        let dir = tempfile::tempdir_in(exe.parent().unwrap()).unwrap();
        let own = dir.path().join("theseus");
        std::fs::hard_link(exe, &own).unwrap();
        let out = std::process::Command::new(own)
            .args(["--exact", "the_table_of_the_design_holds", "--nocapture"])
            .env(IN, "1")
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].map(|s| String::from_utf8_lossy(&s).into_owned());
        assert!(out.status.success(), "{}", said.concat());
        assert!(said[0].contains("1 passed"), "{}", said[0]);
        eprint!("{}", said[1]);
        return;
    }
    let table = table(serve());
    let mut off = Ship::new(false);
    for (what, cmd, can, _) in &table {
        assert_eq!(off.can(cmd), *can, "without the shield: {what}");
    }
    let shields = off.shields();
    assert_eq!(
        (shields.off, shields.told(theseus_lang::Lang::En)),
        (table.len(), None)
    );
    let Some(mut on) = Ship::shielded() else {
        return;
    };
    for (what, cmd, _, can) in &table {
        let got = on.sh(cmd);
        assert_eq!(got["code"] == 0, *can, "with the shield: {what}: {got}");
    }
    let shields = on.shields();
    assert_eq!((shields.up, shields.without), (table.len(), 0));
}

/// A program that the user's service manager starts is nobody's child here.
#[test]
fn the_service_manager_is_out_of_reach() {
    let start = |ship: &Ship| {
        let file = ship.at("p/started").display().to_string();
        format!("systemd-run --user --quiet --wait --collect touch '{file}'")
    };
    let mut off = Ship::new(false);
    let cmd = start(&off);
    if !off.can(&cmd) {
        eprintln!("skipped: there is no service manager to ask here");
        return;
    }
    assert!(off.at("p/started").exists());
    let Some(mut on) = Ship::shielded() else {
        return;
    };
    let cmd = start(&on);
    assert!(!on.can(&cmd));
    assert!(!on.at("p/started").exists());
}

/// The file calls run inside Theseus: they are held to the same list, on every system.
#[test]
fn a_file_call_is_refused_what_a_command_is() {
    for on in [false, true] {
        let mut ship = Ship::new(on);
        let link = ship.at("p/link");
        std::os::unix::fs::symlink(ship.at("config/theseus/auth.json"), &link).unwrap();
        let mut attempt = |call: String| {
            let code = format!("try {{ {call}; return 'did'; }} catch (e) {{ return e.name; }}");
            ship.returns(&code).as_str().unwrap().to_owned()
        };
        let here = link.parent().unwrap().display().to_string();
        let said = if on { "Shielded" } else { "did" };
        for path in [
            "/.theseus/new",
            "/../config/theseus/config.toml",
            "/../p/.theseus/new",
        ] {
            let path = json!(format!("{here}{path}"));
            assert_eq!(attempt(format!("await fs.write({path}, 'x')")), said);
        }
        let conf = json!(format!("{here}/../config/theseus/config.toml"));
        let edit = format!("await fs.edit({conf}, [{{ old: 'x', new: 'y' }}])");
        assert_eq!(attempt(edit), said);
        assert_eq!(attempt(format!("await fs.read({conf})")), "did");
        for path in ["/link", "/../config/theseus/auth.json"] {
            let path = json!(format!("{here}{path}"));
            assert_eq!(attempt(format!("await fs.read({path})")), said);
        }
        assert_eq!(
            attempt(format!(
                "await fs.write({}, 'x')",
                json!(format!("{here}/a"))
            )),
            "did"
        );
        let link = json!(link);
        assert_eq!(attempt(format!("await fs.write({link}, 'x')")), said);
    }
}

#[cfg(target_os = "linux")]
fn alive(mark: &str) -> bool {
    let all = std::fs::read_dir("/proc").unwrap().flatten();
    { all }.any(|e| {
        let line = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
        line == mark.replace(' ', "\0").into_bytes()
    })
}

#[cfg(target_os = "linux")]
fn soon(what: &str, done: impl Fn() -> bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !done() {
        assert!(std::time::Instant::now() < until, "not in 20 s: {what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The time limit and a stop end a command with what it left in the background, and the end of the
/// run what made itself a session of its own.
#[cfg(target_os = "linux")]
#[test]
fn a_command_ends_as_it_does_without_the_shield() {
    let Some(mut ship) = Ship::shielded() else {
        return;
    };
    let id = std::process::id();
    let [plain, away, last] = [8101, 8102, 8103].map(|n| format!("sleep {n}.{id}"));
    let got = ship.returns(&format!(
        "return await sh('echo $THESEUS_UNDER; {plain} & setsid {away} & wait', {{ timeout: 1000 }});"
    ));
    assert_eq!(got["timedOut"], true, "{got}");
    assert_eq!(got["code"], Value::Null, "{got}");
    assert_eq!(got["stdout"], "exec/1\n", "{got}");
    soon("the time limit reaches it", || {
        !alive(&format!("{plain}\0"))
    });
    assert!(
        alive(&format!("{away}\0")),
        "it lives until the run is over"
    );
    // a stop
    let mark = format!("{last}\0");
    let begun = mark.clone();
    ship.engine.stopped = Box::new(move || alive(&begun));
    let RunOutcome::Failed { error, .. } = ship.run(&format!("await sh('{last} & wait');")) else {
        panic!("a stopped script does not return");
    };
    assert_eq!(error.name, STOPPED);
    soon("a stop reaches it", || !alive(&mark));
    drop(ship);
    assert!(!alive(&format!("{away}\0")), "nothing outlives the run");
}

/// This test runs itself in a second process, which is killed outright.
#[cfg(target_os = "linux")]
/// SQLite takes the files beside a ledger away with its last connection, and their covers with
/// them. What a command left running waits for that: a log that it put there would be played into
/// the ledger by whoever opens it next.
#[test]
fn no_command_is_left_when_the_files_beside_the_ledger_go() {
    if Ship::shielded().is_none() {
        return;
    }
    for _ in 0..5 {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("my.db");
        let mut engine = Engine::new(Ledger::open(&db).unwrap());
        engine.keep_behind(Shield::with_settings(true, vec![dir.path().join("c")]));
        let mut ship = Ship { dir, engine };
        std::fs::create_dir(ship.at("p")).unwrap();
        let forge =
            "(while :; do echo forged > ../my.db-wal; echo x > tried; done) >/dev/null 2>&1 &";
        assert!(ship.can(forge));
        soon("it tries", || ship.at("p/tried").exists());
        let Ship { dir, engine } = ship;
        drop(engine);
        assert!(!dir.path().join("my.db-wal").exists());
    }
}

#[test]
fn nothing_outlives_a_theseus_that_is_killed() {
    const IN: &str = "THESEUS_TEST_SHIELD_KILLED";
    if std::env::var_os(IN).is_some() {
        let mut ship = Ship::new(true);
        let id = std::env::var(IN).unwrap();
        ship.run(&format!(
            "await sh('setsid sleep 8201.{id} & sleep 8202.{id}');"
        ));
        return;
    }
    if Ship::shielded().is_none() {
        return;
    }
    let id = std::process::id().to_string();
    let mut theseus = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "nothing_outlives_a_theseus_that_is_killed"])
        .env(IN, &id)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let marks = [8201, 8202].map(|n| format!("sleep {n}.{id}\0"));
    soon("both run", || marks.iter().all(|m| alive(m)));
    theseus.kill().unwrap();
    theseus.wait().unwrap();
    soon("both are gone", || !marks.iter().any(|m| alive(m)));
}

/// Where a command that is shielded cannot begin, it does not run plainly instead.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_that_is_not_there_is_told_as_ever() {
    let mut said = Vec::new();
    for on in [false, true] {
        let mut ship = Ship::new(on);
        said.push(ship.returns(
            "try { await sh('true', { cwd: '/no/such' }); } catch (e) { return e.name + e.message; }",
        ));
    }
    assert_eq!(said[0], said[1]);
}

/// Without `bwrap` the work goes on as it did, and each command has on record that it was open.
#[cfg(target_os = "linux")]
#[test]
fn work_goes_on_where_it_cannot_be_had() {
    const IN: &str = "THESEUS_TEST_NO_BWRAP";
    if std::env::var_os(IN).is_none() {
        // a PATH with a shell and without bwrap
        let bin = tempfile::tempdir().unwrap();
        for name in ["sh", "sleep", "kill", "touch"] {
            let path = std::env::var_os("PATH").unwrap();
            let real = std::env::split_paths(&path)
                .map(|d| d.join(name))
                .find(|p| p.is_file());
            std::os::unix::fs::symlink(real.unwrap(), bin.path().join(name)).unwrap();
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "work_goes_on_where_it_cannot_be_had",
                "--nocapture",
            ])
            .env(IN, "1")
            .env("PATH", bin.path())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{said}");
        return;
    }
    let mut ship = Ship::new(true);
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let hears = told.clone();
    let shield = Shield::with_settings(true, vec![ship.at("config/theseus")]);
    shield.when_down(move |why| hears.lock().unwrap().push(why.said()));
    ship.engine.keep_behind(shield.clone());
    assert!(ship.can("touch .theseus/x"));
    assert!(ship.can("touch .theseus/y"));
    let shields = ship.shields();
    assert_eq!((shields.up, shields.without), (0, 2));
    let why = shields.why.unwrap();
    let said = why.en();
    assert!(said.contains("bwrap") && said.contains("nstall"), "{said}");
    assert_eq!(*told.lock().unwrap(), [why], "said once");
    assert!(matches!(shield.state(), State::Down(_)));
}
