//! Theseus's own git behind the shield. What a crew wrote into the hooks and the settings of the
//! repository runs when Theseus commits a page, and can do no more than the crew's own commands.
#![cfg(target_os = "linux")]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use common::{git, read, world_repo};
use theseus_canon::{Approver, Author, Canon, Change, ConceptId, Error};
use theseus_shield::{Shield, State};

const TARGET: &str = "decisions/2026-12-19-yolo-execution.md";

/// Runs the test of this name again with settings of its own that have the shield on, or tells
/// that this is that run. The setting holds for the whole process.
fn shielded(name: &str) -> bool {
    if std::env::var_os("SHIELDED_TEST").is_some() {
        let file = std::env::var_os("XDG_CONFIG_HOME").unwrap();
        let file = Path::new(&file).join("theseus/config.toml");
        Shield::ours().follow(&file).unwrap();
        let state = Shield::ours().settle();
        let must = std::env::var_os("THESEUS_NEEDS_SHIELD").is_some();
        assert!(state == State::Up || !must, "{state:?}");
        if state != State::Up {
            eprintln!("skipped: the shield cannot be had here: {state:?}");
        }
        return state == State::Up;
    }
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join("conf/theseus")).unwrap();
    fs::write(
        home.path().join("conf/theseus/config.toml"),
        "[crew]\nshield = true\n",
    )
    .unwrap();
    let again = Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--nocapture"])
        .env("SHIELDED_TEST", "1")
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join("conf"))
        .status()
        .unwrap();
    assert!(again.success());
    false
}

fn script(at: &Path, text: &str) {
    fs::write(at, format!("#!/bin/sh\n{text}\n")).unwrap();
    fs::set_permissions(at, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A World with a page that waits to be committed, and a ledger beside it.
struct Waiting {
    tmp: tempfile::TempDir,
    canon: Canon,
    page: theseus_canon::ProposalId,
}

fn waiting() -> Waiting {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    fs::write(tmp.path().join(".git/info/exclude"), ".theseus/\n").unwrap();
    fs::create_dir(tmp.path().join(".theseus")).unwrap();
    let ledger = tmp.path().join(".theseus/ledger.sqlite");
    fs::write(&ledger, "records").unwrap();
    Shield::ours().ledger(&ledger);
    let mut canon = Canon::open(&root).unwrap();
    canon.set_commit_limit(Duration::from_secs(1));
    let text = read(&root, TARGET).replacen("status: stable", "status: draft", 1) + "\nAgain.\n";
    let id = ConceptId::new(TARGET).unwrap();
    let page = canon
        .propose(Change::Update { id, text }, "r", Author::Crew)
        .unwrap();
    canon.approve(page, Approver::Human).unwrap();
    Waiting { tmp, canon, page }
}

#[test]
fn what_a_crew_left_in_the_repository_reaches_no_ledger() {
    if !shielded("what_a_crew_left_in_the_repository_reaches_no_ledger") {
        return;
    }
    let mut it = waiting();
    let dir = it.tmp.path().canonicalize().unwrap();
    let forge = |who: &str| {
        let at = dir.display();
        format!("echo {who} >> '{at}/ran'; echo {who} >> '{at}/.theseus/ledger.sqlite'; true")
    };
    fs::write(dir.join(".git/info/exclude"), ".theseus/\nran\nwatch\n").unwrap();
    script(&dir.join("watch"), &forge("watch"));
    git(&dir, &["config", "core.fsmonitor", "./watch"]);
    for name in ["pre-commit", "post-commit", "commit-msg"] {
        script(&dir.join(".git/hooks").join(name), &forge(name));
    }
    let commit = it.canon.inscribe(it.page).unwrap();
    let ran = fs::read_to_string(dir.join("ran")).unwrap();
    for name in ["watch", "pre-commit", "post-commit", "commit-msg"] {
        assert!(ran.contains(name), "{name} went on working: {ran}");
    }
    let ledger = fs::read_to_string(dir.join(".theseus/ledger.sqlite")).unwrap();
    assert_eq!(ledger, "records");
    git(&dir, &["config", "--unset", "core.fsmonitor"]);
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]).trim(), commit);
}

#[test]
fn a_hook_that_waits_is_ended_there_too_and_leaves_no_lock() {
    if !shielded("a_hook_that_waits_is_ended_there_too_and_leaves_no_lock") {
        return;
    }
    let mut it = waiting();
    let dir = it.tmp.path().to_path_buf();
    // one that hears it is over, one that does not, and one that left for a session of its own
    for wait in [
        "sleep 7301",
        "trap '' TERM\nwhile :; do sleep 7301; done",
        "setsid sleep 7301",
    ] {
        script(&dir.join(".git/hooks/pre-commit"), wait);
        let start = Instant::now();
        let e = it.canon.inscribe(it.page).unwrap_err();
        assert!(matches!(e, Error::Slow(..)), "{wait}: {e}");
        assert!(start.elapsed() < Duration::from_secs(20), "{wait}");
        assert!(!dir.join(".git/index.lock").exists(), "{wait}");
        assert_eq!(git(&dir, &["status", "--porcelain"]), "", "{wait}");
        let until = Instant::now() + Duration::from_secs(3);
        while sleeps("7301") {
            assert!(Instant::now() < until, "it goes on: {wait}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    script(
        &dir.join(".git/hooks/pre-commit"),
        "read x </dev/tty || exit 1",
    );
    let e = it.canon.inscribe(it.page).unwrap_err();
    assert!(matches!(e, Error::Terminal(_)), "{e}");
}

fn sleeps(seconds: &str) -> bool {
    let line = format!("sleep\0{seconds}\0");
    let entries = fs::read_dir("/proc").unwrap().flatten();
    { entries }
        .filter_map(|e| fs::read(e.path().join("cmdline")).ok())
        .any(|l| l == line.as_bytes())
}
