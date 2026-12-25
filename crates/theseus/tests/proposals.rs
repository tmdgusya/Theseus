//! A crew proposes a change to the World and the sovereign decides it, with the real binary, a
//! real git repository, and a crash after every step (spec/Canon.tla).

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;
use theseus_host::ledger::{Inscription, Ledger, ProposalId, Ref};

const NOTE: &str = "world/notes/pears.md";
const BEFORE: &str = "---\ntype: Note\ntitle: Pears\nstatus: draft\n---\n\nTwo pears.\n";
const AFTER: &str = "---\ntype: Note\ntitle: Pears\nstatus: draft\n---\n\nFour pears.\n";

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?}: {err}");
    String::from_utf8(out.stdout).unwrap()
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("prlimit");
    cmd.args(["--core=0", "--", env!("CARGO_BIN_EXE_theseus")])
        .args(args)
        .args(["--db", "ledger.db", "--events", "events.jsonl"])
        .current_dir(dir)
        .env_remove("THESEUS_CRASH_AT");
    cmd
}

fn theseus(dir: &Path, args: &[&str]) -> Output {
    command(dir, args).output().unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = theseus(dir, args);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "theseus {args:?}: {err}");
    String::from_utf8(out.stdout).unwrap()
}

fn refused(dir: &Path, args: &[&str]) -> String {
    let out = theseus(dir, args);
    assert!(!out.status.success(), "theseus {args:?} went through");
    String::from_utf8(out.stderr).unwrap()
}

/// A World in git, and proposal/1: a crew's change to its one note.
fn proposed() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(
        d,
        "world/world.md",
        "---\ntype: World\ntitle: Notes\nstatus: stable\ntheseus:\n  vision: Keep the notes tidy.\n---\n\n# Notes\n",
    );
    write(d, NOTE, BEFORE);
    for args in [
        &["init", "--quiet", "--initial-branch=main"][..],
        &["config", "user.name", "Test"],
        &["config", "user.email", "test@example.invalid"],
        &["config", "commit.gpgsign", "false"],
        &["add", "world"],
        &["commit", "--quiet", "-m", "seed"],
    ] {
        git(d, args);
    }
    propose(d, AFTER);
    dir
}

fn propose(d: &Path, text: &str) {
    let change = json!({ "op": "update", "id": "notes/pears.md", "text": text });
    write(
        d,
        "propose.js",
        &format!("return await canon.propose({change}, 'I counted again');"),
    );
    ok(d, &["exec", "propose.js"]);
}

fn ledger(d: &Path) -> Ledger {
    Ledger::open(&d.join("ledger.db")).unwrap()
}

fn commits(d: &Path) -> usize {
    git(d, &["log", "--format=%H", "--", NOTE]).lines().count()
}

fn clean(d: &Path) -> bool {
    git(d, &["status", "--porcelain", "world"]).is_empty()
}

/// The note is in the World by one commit, and ledger and logbook each say so once.
fn inscribed_once(d: &Path, when: &str) {
    assert_eq!(read(d, NOTE), AFTER, "{when}");
    assert_eq!(commits(d), 2, "{when}");
    assert!(clean(d), "{when}: {}", git(d, &["status", "--porcelain"]));
    let l = ledger(d);
    let p = l.proposal(ProposalId(1)).unwrap();
    let head = git(d, &["log", "-1", "--format=%H", "--", NOTE]);
    let Some((Inscription::Applied { commit }, _)) = p.inscription else {
        panic!("{when}: {:?}", p.inscription);
    };
    assert_eq!(commit, head.trim(), "{when}");
    let lines = l.logbook(None).unwrap();
    let told = lines
        .iter()
        .filter(|e| e.cites == [Ref::Proposal(ProposalId(1))]);
    assert_eq!(told.count(), 1, "{when}: {lines:?}");
}

#[test]
fn an_approval_is_a_commit_with_its_author_and_approver() {
    let dir = proposed();
    let d = dir.path();
    let list = ok(d, &["proposals"]);
    assert!(
        list.starts_with("proposal/1 · update notes/pears.md · exec/1#1\n    I counted again\n"),
        "{list}"
    );
    let why = ok(d, &["why", "proposal/1"]);
    assert!(
        why.contains("- Two pears.") && why.contains("+ Four pears."),
        "{why}"
    );
    assert!(why.contains("proposed by exec/1#1"), "{why}");

    let said = ok(d, &["approve", "proposal/1"]);
    assert!(
        said.contains("notes/pears.md is in the World: commit"),
        "{said}"
    );
    let message = git(d, &["log", "-1", "--format=%B"]);
    assert!(
        message.contains("Proposed-by: crew\nApproved-by: human\nInscription: "),
        "{message}"
    );
    inscribed_once(d, "approved");
    assert_eq!(
        ok(d, &["proposals"]),
        "no changes to the World are waiting for you\n"
    );
    assert!(refused(d, &["approve", "proposal/1"]).contains("proposal/1 is already approved"));
}

#[test]
fn a_rejection_keeps_its_reason_and_changes_nothing() {
    let dir = proposed();
    let d = dir.path();
    ok(d, &["reject", "proposal/1", "count", "them", "twice"]);
    assert_eq!((read(d, NOTE).as_str(), commits(d)), (BEFORE, 1));
    let log = ledger(d).logbook(None).unwrap();
    assert_eq!(
        log.last().unwrap().text,
        "The sovereign rejected proposal/1, to update notes/pears.md: count them twice"
    );
    assert!(refused(d, &["approve", "1"]).contains("already rejected"));
}

/// The text the change was made against is gone: approving must not undo what came after.
#[test]
fn a_change_to_a_concept_that_has_changed_since_is_refused() {
    let dir = proposed();
    let d = dir.path();
    let theirs = BEFORE.replace("Two", "Three");
    write(d, NOTE, &theirs);
    git(d, &["commit", "--quiet", "-am", "by hand"]);
    let said = refused(d, &["approve", "proposal/1"]);
    assert!(
        said.contains("was not applied") && said.contains("Nothing changed"),
        "{said}"
    );
    assert_eq!((read(d, NOTE), commits(d)), (theirs, 2));
    ok(d, &["resume"]);
    assert!(refused(d, &["approve", "proposal/1"]).contains("already approved"));
    assert_eq!(commits(d), 2);
}

/// Somebody is still writing a file the commit would take along: theirs is left alone, and the
/// approval waits until it is out of the way.
#[test]
fn uncommitted_work_is_not_swept_up_and_the_approval_waits() {
    let dir = proposed();
    let d = dir.path();
    write(d, "world/log.md", "# Log\n\nhalf a line");
    let said = refused(d, &["approve", "proposal/1"]);
    assert!(
        said.contains("log.md has changes that are not committed"),
        "{said}"
    );
    assert_eq!(read(d, NOTE), BEFORE);
    assert_eq!(read(d, "world/log.md"), "# Log\n\nhalf a line");
    let list = ok(d, &["proposals"]);
    assert!(
        list.contains("approved, not in the World yet: log.md"),
        "{list}"
    );

    git(d, &["add", "world/log.md"]);
    git(d, &["commit", "--quiet", "-m", "log"]);
    ok(d, &["approve", "proposal/1"]);
    assert_eq!((read(d, NOTE).as_str(), commits(d)), (AFTER, 2));
    assert!(clean(d));
}

/// Killed after any step of the protocol or of the logbook line, `theseus resume` ends it: one
/// commit, one record, one line.
#[test]
fn a_crash_after_any_step_inscribes_exactly_once() {
    let probe = proposed();
    let before = read(probe.path(), "events.jsonl").lines().count();
    ok(probe.path(), &["approve", "proposal/1"]);
    inscribed_once(probe.path(), "no crash");
    let events = read(probe.path(), "events.jsonl");
    let mut points: Vec<(String, usize)> = Vec::new();
    for line in events.lines().skip(before) {
        let e: serde_json::Value = serde_json::from_str(line).unwrap();
        let name = e["event"].as_str().unwrap().to_owned();
        let n = points.iter().filter(|(p, _)| *p == name).count() + 1;
        points.push((name, n));
    }
    for step in ["Approve", "Write", "Inscribe", "Record"] {
        assert!(points.iter().any(|(p, _)| p == step), "{step}: {points:?}");
    }
    for (name, n) in points {
        for again in [false, true] {
            let dir = proposed();
            let d = dir.path();
            let at = format!("{name}:{n}");
            let crashed = command(d, &["approve", "proposal/1"])
                .env("THESEUS_CRASH_AT", &at)
                .output()
                .unwrap();
            assert!(!crashed.status.success(), "{at} did not crash");
            if again {
                // a second crash, at the same step, while recovering
                command(d, &["resume"])
                    .env("THESEUS_CRASH_AT", &at)
                    .output()
                    .unwrap();
            }
            ok(d, &["resume"]);
            inscribed_once(d, &format!("{at}, twice: {again}"));
            ok(d, &["resume"]);
            inscribed_once(d, &format!("{at}, resumed once more"));
        }
    }
}

/// The commit landed, the ledger did not hear of it, and then someone undid it by hand. The file
/// reads as it did before, so only the mark in git tells that the change was already inscribed.
#[test]
fn a_commit_undone_by_hand_before_the_ledger_heard_of_it_is_not_made_again() {
    let dir = proposed();
    let d = dir.path();
    let crashed = command(d, &["approve", "proposal/1"])
        .env("THESEUS_CRASH_AT", "Inscribe:1")
        .output()
        .unwrap();
    assert!(!crashed.status.success());
    let commit = git(d, &["rev-parse", "HEAD"]);
    git(d, &["revert", "--no-edit", "HEAD"]);
    ok(d, &["resume"]);
    assert_eq!((read(d, NOTE).as_str(), commits(d)), (BEFORE, 3));
    let p = ledger(d).proposal(ProposalId(1)).unwrap();
    let applied = Inscription::Applied {
        commit: commit.trim().into(),
    };
    assert_eq!(p.inscription.unwrap().0, applied);
}

/// Killed while git commits: the files are written and staged, and git itself lives on. Whether
/// its commit lands or not, the change is inscribed once.
#[test]
fn a_crash_inside_the_commit_inscribes_exactly_once() {
    for lands in [true, false] {
        let dir = proposed();
        let d = dir.path();
        let hook = d.join(".git/hooks/pre-commit");
        let end = if lands { "exit 0" } else { "exit 1" };
        write(
            d,
            ".git/hooks/pre-commit",
            &format!(
                "#!/bin/sh\n: > \"{0}/hooked\"\nwhile [ ! -e \"{0}/go\" ]; do sleep 0.05; done\n{end}\n",
                d.display()
            ),
        );
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut approving = Command::new(env!("CARGO_BIN_EXE_theseus"))
            .args(["approve", "proposal/1", "--db", "ledger.db"])
            .current_dir(d)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        wait("the hook runs", || {
            // not the lock: `git add`, before the commit, takes that too
            d.join("hooked").exists()
        });
        approving.kill().unwrap();
        approving.wait().unwrap();

        assert_eq!(read(d, NOTE), AFTER);
        // git still holds its lock: nothing is taken from under it, and nothing is lost
        let said = refused(d, &["resume"]);
        assert!(said.contains("not in the World yet"), "{said}");
        write(d, "go", "");
        wait("git ends", || !d.join(".git/index.lock").exists());
        std::fs::remove_file(&hook).unwrap();
        wait("the commit is written", || !lands || commits(d) == 2);

        ok(d, &["resume"]);
        assert_eq!((read(d, NOTE).as_str(), commits(d)), (AFTER, 2), "{lands}");
        let p = ledger(d).proposal(ProposalId(1)).unwrap();
        assert!(!p.unfinished(), "{lands}: {p:?}");
        assert!(clean(d), "{lands}: {}", git(d, &["status", "--porcelain"]));
    }
}

fn wait(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "{what}: not in 60s");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Asking what waits makes no ledger, and deciding needs one.
#[test]
fn with_no_ledger_there_is_nothing_to_decide() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    assert_eq!(
        ok(d, &["proposals"]),
        "no changes to the World are waiting for you\n"
    );
    assert!(refused(d, &["approve", "proposal/1"]).contains("nothing was proposed yet"));
    assert!(!d.join("ledger.db").exists());
}
