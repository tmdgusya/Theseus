//! The shield with the real binary: the user's own file turns it on, and no other does; what a
//! command inside can still ask of Theseus; and what is said where it cannot be had.
#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

struct Home(tempfile::TempDir);

impl Home {
    /// A project in git and a user whose file says `config`.
    fn new(config: &str) -> Home {
        let home = Home(tempfile::tempdir().unwrap());
        std::fs::create_dir_all(home.at("config/theseus")).unwrap();
        std::fs::create_dir_all(home.at("project")).unwrap();
        home.write("config/theseus/config.toml", config);
        for args in [
            &["init", "--quiet"][..],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.invalid"],
        ] {
            let mut git = Command::new("git");
            let done = git.args(args).current_dir(home.at("project")).status();
            assert!(done.unwrap().success());
        }
        home
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    fn write(&self, path: &str, text: &str) {
        std::fs::write(self.at(path), text).unwrap();
    }

    fn theseus(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_theseus"));
        cmd.args(args)
            .current_dir(self.at("project"))
            .env("HOME", self.at("."))
            .env("XDG_CONFIG_HOME", self.at("config"))
            .env_remove("THESEUS_HOME")
            .env_remove("THESEUS_UNDER");
        cmd
    }

    /// `theseus exec` of a script that runs `cmd`.
    fn script(&self, cmd: &str) -> Command {
        self.write("script.ts", &format!("return await sh({});", json!(cmd)));
        self.theseus(&["exec", &self.at("script.ts").display().to_string()])
    }

    fn sh(&self, cmd: &str) -> Value {
        returned(&self.script(cmd).output().unwrap())
    }
}

fn returned(out: &Output) -> Value {
    let said: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
    said["completion"]["return"].clone()
}

const ON: &str = "[crew]\nshield = true\n";

/// Whether the shield can be had here at all.
fn can_be_had() -> bool {
    let out = Home::new(ON).script("true").output().unwrap();
    let said = String::from_utf8(out.stderr).unwrap();
    if said.is_empty() {
        return true;
    }
    assert!(
        std::env::var_os("THESEUS_NEEDS_SHIELD").is_none(),
        "the shield must be had here: {said}"
    );
    eprintln!("skipped: {said}");
    false
}

const TOUCH: &str = "touch .theseus/mark";

#[test]
fn only_the_users_own_file_turns_it_on_or_off() {
    let off = Home::new("[bridge]\nautonomy = \"ask\"\n");
    std::fs::create_dir(off.at("project/.theseus")).unwrap();
    off.write("project/.theseus/config.toml", ON);
    let out = off.script(TOUCH).output().unwrap();
    assert_eq!(returned(&out)["code"], 0);
    assert_eq!(out.stderr, b"", "nothing is said about it");
    let left = std::fs::read_dir(off.at("project/.theseus")).unwrap();
    let left = left.map(|e| e.unwrap().file_name().into_string().unwrap());
    assert!(!left.into_iter().any(|name| name.contains("genesis")));
    let why = off.theseus(&["why", "exec/1"]).output().unwrap();
    assert!(!String::from_utf8(why.stdout).unwrap().contains("shield"));

    if !can_be_had() {
        return;
    }
    let on = Home::new(ON);
    std::fs::create_dir(on.at("project/.theseus")).unwrap();
    on.write("project/.theseus/config.toml", "[crew]\nshield = false\n");
    assert_ne!(on.sh(TOUCH)["code"], 0);
    // nor can what runs behind it turn it off
    for cmd in [
        "echo > ../config/theseus/config.toml",
        "mv ../config/theseus ../config/x",
        "mv ../config ../x",
        "rm -f ../config/theseus/config.toml",
    ] {
        assert_ne!(on.sh(cmd)["code"], 0, "{cmd}");
    }
    let elsewhere = "XDG_CONFIG_HOME=$PWD/none; export XDG_CONFIG_HOME; touch .theseus/mark";
    assert_ne!(on.sh(elsewhere)["code"], 0);
    let why = on.theseus(&["why", "exec/1"]).output().unwrap();
    let why = String::from_utf8(why.stdout).unwrap();
    assert!(why.contains("up for 1 of 1 command"), "{why}");
}

/// The user turns it on and off while a script is at work: what begins after it is as they said.
#[test]
fn a_change_holds_for_the_next_command() {
    if !can_be_had() {
        return;
    }
    let home = Home::new("");
    let turn = |on: bool| format!("[crew]\nshield = {on}\n");
    home.write(
        "script.ts",
        "const seen = [];
         for (const step of ['1', '2', '3']) {
           seen.push((await sh('touch .theseus/mark')).code === 0);
           await sh(`touch at${step}; while [ ! -e go${step} ]; do sleep 0.02; done`);
         }
         return seen;",
    );
    let script = home.at("script.ts").display().to_string();
    let mut run = home.theseus(&["exec", &script]);
    let run = run.stdout(Stdio::piped()).stderr(Stdio::piped());
    let run = run.spawn().unwrap();
    for (step, next) in [(1, true), (2, false), (3, false)] {
        let until = Instant::now() + Duration::from_secs(20);
        while !home.at(&format!("project/at{step}")).exists() {
            assert!(Instant::now() < until, "step {step}");
            std::thread::sleep(Duration::from_millis(10));
        }
        home.write("config/theseus/config.toml", &turn(next));
        home.write(&format!("project/go{step}"), "");
    }
    let out = run.wait_with_output().unwrap();
    assert_eq!(returned(&out), json!([true, false, true]));
    let why = home.theseus(&["why", "exec/1"]).output().unwrap();
    let why = String::from_utf8(why.stdout).unwrap();
    assert!(why.contains("up for 2 of 6 commands, off for 4"), "{why}");
}

#[test]
fn a_command_inside_can_ask_theseus_what_only_reads() {
    if !can_be_had() {
        return;
    }
    let home = Home::new(ON);
    home.sh("true");
    let theseus = env!("CARGO_BIN_EXE_theseus");
    for args in ["why exec/1", "log", "petitions", "proposals", "budget"] {
        let got = home.sh(&format!("{theseus} {args}"));
        assert_eq!(got["code"], 0, "{args}: {got}");
        assert_eq!(got["stderr"], "", "{args}");
    }
    let got = home.sh(&format!("{theseus} exec ../script.ts"));
    assert_ne!(got["code"], 0);
    let said = got["stderr"].as_str().unwrap();
    assert!(said.contains("if the shield is on"), "{said}");
    let got = home.sh(&format!("{theseus} approve proposal/1"));
    assert!(got["stderr"].as_str().unwrap().contains("for the user"));
    // A ledger of its own. No second shield can be raised in there, and the first one holds.
    home.write("inner.ts", "return (await sh('touch .theseus/mark')).code;");
    let got = home.sh(&format!("{theseus} exec --db own.sqlite ../inner.ts"));
    assert_eq!(got["code"], 0, "{got}");
    let said = got["stderr"].as_str().unwrap();
    assert!(said.contains("behind a shield already"), "{said}");
    assert!(!home.at("project/.theseus/mark").exists());
}

/// `bwrap` missing, or one that a command could have put there.
#[test]
fn it_says_so_where_it_cannot_be_had_and_works_on() {
    let home = Home::new(ON);
    let bin = home.at("bin");
    std::fs::create_dir(&bin).unwrap();
    for name in ["sh", "touch", "git"] {
        let path = std::env::var_os("PATH").unwrap();
        let mut dirs = std::env::split_paths(&path).map(|d| d.join(name));
        let real = dirs.find(|p| p.is_file()).unwrap();
        std::os::unix::fs::symlink(real, bin.join(name)).unwrap();
    }
    let run = |home: &Home| home.script(TOUCH).env("PATH", &bin).output().unwrap();
    let out = run(&home);
    assert_eq!(returned(&out)["code"], 0, "work goes on");
    let said = String::from_utf8(out.stderr).unwrap();
    assert_eq!(said.matches("theseus:").count(), 1, "said once: {said}");
    assert!(
        said.contains("run without it") && said.contains("/shield on"),
        "{said}"
    );

    let fake = bin.join("bwrap");
    std::fs::write(&fake, "#!/bin/sh\ntouch was-run\n").unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&fake, mode).unwrap();
    let out = run(&home);
    let said = String::from_utf8(out.stderr).unwrap();
    assert!(said.contains("could replace"), "{said}");
    assert!(!home.at("project/was-run").exists());
}

/// A file that says something else than on or off is not taken for either.
#[test]
fn a_setting_that_cannot_be_read_stops_before_anything_runs() {
    let home = Home::new("[crew]\nshield = \"yes\"\n");
    let out = home.script("touch ran").output().unwrap();
    assert!(!out.status.success());
    let said = String::from_utf8(out.stderr).unwrap();
    assert!(said.contains("shield") && said.contains("true"), "{said}");
    assert!(!home.at("project/ran").exists());
}

fn alive(mark: &str) -> bool {
    let all = std::fs::read_dir("/proc").unwrap().flatten();
    { all }.any(|e| {
        let line = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
        String::from_utf8_lossy(&line).replace('\0', " ").trim_end() == mark
    })
}

fn until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "not in 20 s: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn nothing_outlives_theseus_whatever_ends_it() {
    if !can_be_had() {
        return;
    }
    let home = Home::new(ON);
    for (n, signal) in ["-KILL", "-TERM", "-INT", "-HUP"].iter().enumerate() {
        let id = format!("{}.{n}", 8300 + n as u32 * 10);
        let id = format!("{id}{}", std::process::id());
        let [front, back] = [format!("sleep {id}1"), format!("sleep {id}2")];
        let mut run = home.script(&format!("setsid {back} & {front}; true"));
        let mut run = run.stdout(Stdio::null()).spawn().unwrap();
        until("both run", || alive(&front) && alive(&back));
        let pid = run.id().to_string();
        assert!(
            Command::new("kill")
                .args([signal, pid.as_str()])
                .status()
                .unwrap()
                .success()
        );
        run.wait().unwrap();
        until("both are gone", || !alive(&front) && !alive(&back));
    }
}
