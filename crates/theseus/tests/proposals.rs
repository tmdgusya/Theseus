//! A crew proposes a change to the World and the sovereign decides it, with the real binary, a
//! real git repository, and a crash after every step (spec/Canon.tla).

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;
use theseus_host::ledger::{CAPTAIN, Inscription, Ledger, ProposalId, Ref};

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
        .env_remove("THESEUS_UNDER")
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
    told_once(&l, when);
}

/// The logbook has the decision once, in the captain's name, and what became of it once.
fn told_once(l: &Ledger, when: &str) {
    let lines = l.logbook(None).unwrap();
    for signer in [CAPTAIN, "operator"] {
        let told = lines
            .iter()
            .filter(|e| e.cites == [Ref::Proposal(ProposalId(1))] && e.signer == signer);
        assert_eq!(told.count(), 1, "{when}: {lines:?}");
    }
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
    assert!(said.contains("notes/pears.md is in the World"), "{said}");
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
        "Captain's decision on proposal/1 (to update notes/pears.md): rejected: count them twice"
    );
    assert_eq!((log.len(), log[0].signer.as_str()), (1, CAPTAIN));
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
    crash_everywhere(
        proposed,
        inscribed_once,
        &["Approve", "Write", "Inscribe", "Record"],
    );
}

/// Kills the approval of what `setup` proposed after every step it takes, once and while it
/// recovers too; `ended` must hold however it went.
fn crash_everywhere(setup: fn() -> tempfile::TempDir, ended: fn(&Path, &str), steps: &[&str]) {
    let probe = setup();
    let before = read(probe.path(), "events.jsonl").lines().count();
    ok(probe.path(), &["approve", "proposal/1"]);
    ended(probe.path(), "no crash");
    let events = read(probe.path(), "events.jsonl");
    let mut points: Vec<(String, usize)> = Vec::new();
    for line in events.lines().skip(before) {
        let e: serde_json::Value = serde_json::from_str(line).unwrap();
        let name = e["event"].as_str().unwrap().to_owned();
        let n = points.iter().filter(|(p, _)| *p == name).count() + 1;
        points.push((name, n));
    }
    for step in steps {
        assert!(points.iter().any(|(p, _)| p == step), "{step}: {points:?}");
    }
    for (name, n) in points {
        for again in [false, true] {
            let dir = setup();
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
            ended(d, &format!("{at}, twice: {again}"));
            ok(d, &["resume"]);
            ended(d, &format!("{at}, resumed once more"));
        }
    }
}

const RULE: &str = "world/philosophy/tidy.md";
const TIDY: &str = "---\ntype: Principle\ntitle: Tidy\nstatus: draft\n---\n\nKeep it tidy.\n";
const TIDIER: &str = "---\ntype: Principle\ntitle: Tidy\nstatus: draft\n---\n\nKeep it tidier.\n";

/// A World with a Principle, and proposal/1 to change it.
fn proposed_principle() -> tempfile::TempDir {
    let dir = proposed();
    let d = dir.path();
    std::fs::remove_file(d.join("ledger.db")).unwrap();
    write(d, RULE, TIDY);
    git(d, &["add", "world"]);
    git(d, &["commit", "--quiet", "-m", "a principle"]);
    let change = json!({ "op": "update", "id": "philosophy/tidy.md", "text": TIDIER });
    let code = format!("return await canon.propose({change}, 'as we do it');");
    write(d, "propose.js", &code);
    let out = ok(d, &["exec", "propose.js"]);
    assert!(out.contains("proposal/1"), "nobody is asked first: {out}");
    dir
}

/// The same in a repository with a commit hook, which might change what is committed.
fn proposed_under_a_hook() -> tempfile::TempDir {
    let dir = proposed_principle();
    let hook = ".git/hooks/pre-commit";
    write(dir.path(), hook, "#!/bin/sh\nexit 0\n");
    let executable = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(dir.path().join(hook), executable).unwrap();
    dir
}

fn vouched_once(d: &Path, when: &str) {
    vouched_in(d, when, &["human:owner", "", ""]);
}

fn vouched_after(d: &Path, when: &str) {
    vouched_in(d, when, &["human:owner", "", "", ""]);
}

/// One pick made it theirs: the page reads as they were shown, stable and verified. `by`: who each
/// of its commits says verified it, the newest first.
fn vouched_in(d: &Path, when: &str, by: &[&str]) {
    let page = read(d, RULE);
    let head = page.strip_suffix("Keep it tidier.\n").expect(when);
    assert!(head.contains("\nstatus: stable\n"), "{when}: {page}");
    assert_eq!(head.matches("by: \"human:owner\"").count(), 1, "{when}");
    let commits = git(
        d,
        &[
            "log",
            "--format=%(trailers:key=Verified-by,valueonly)|",
            "--",
            RULE,
        ],
    );
    let commits: Vec<&str> = commits.split('|').map(str::trim).collect();
    assert_eq!(commits, by, "{when}");
    assert!(clean(d), "{when}: {}", git(d, &["status", "--porcelain"]));
    let l = ledger(d);
    assert!(!l.proposal(ProposalId(1)).unwrap().unfinished(), "{when}");
    told_once(&l, when);
}

/// Canon.tla `PickedOnce`: approving a change to what the sovereign wants is all there is to do,
/// wherever it is killed on the way. It is one commit (`OnePickOneCommit`), and a second one only
/// where a hook might have changed what they were shown.
#[test]
fn one_pick_makes_a_principle_theirs_and_a_crash_does_not_leave_it_a_draft() {
    crash_everywhere(
        proposed_principle,
        vouched_once,
        &["Approve", "Write", "Inscribe", "Record"],
    );
    crash_everywhere(
        proposed_under_a_hook,
        vouched_after,
        &[
            "Approve",
            "Write",
            "Inscribe",
            "WriteVouch",
            "Vouch",
            "Record",
        ],
    );
}

/// Canon.tla `VerifiedAsShown`: what a hook made of it is not what they were shown, so it is in the
/// World without their name on it.
#[test]
fn what_a_hook_changed_is_not_verified_in_the_sovereigns_name() {
    let dir = proposed_principle();
    let d = dir.path();
    let script = format!("#!/bin/sh\nsed -i s/tidier/tidiest/ {RULE}; git add {RULE}\n");
    write(d, ".git/hooks/pre-commit", &script);
    let hook = d.join(".git/hooks/pre-commit");
    std::fs::set_permissions(hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let said = ok(d, &["approve", "proposal/1"]);
    assert!(said.contains("not word for word"), "{said}");
    let page = read(d, RULE);
    assert!(
        page.contains("tidiest") && page.contains("status: draft"),
        "{page}"
    );
    assert!(!page.contains("verified"), "{page}");
    assert!(!ledger(d).proposal(ProposalId(1)).unwrap().unfinished());
}

/// An observation is not true because somebody wants it: approving it does not verify it.
#[test]
fn a_fact_is_let_in_and_not_verified() {
    let dir = proposed();
    let d = dir.path();
    ok(d, &["approve", "proposal/1"]);
    assert_eq!(read(d, NOTE), AFTER);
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
            .env_remove("THESEUS_UNDER")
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
/// What the user's git does on the way neither holds an approval for ever nor passes unsaid.
#[test]
fn a_hook_that_rewrites_the_change_is_told_of() {
    let dir = proposed();
    let d = dir.path();
    let hook = |script: &str| {
        write(
            d,
            ".git/hooks/pre-commit",
            &format!("#!/bin/sh\n{script}\n"),
        );
        let at = d.join(".git/hooks/pre-commit");
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    hook("read x </dev/tty || exit 1");
    let why = refused(d, &["approve", "proposal/1"]);
    assert!(
        why.contains("is approved, but it is not in the World yet") && why.contains("terminal"),
        "{why}"
    );
    assert!(clean(d));

    hook(&format!("sed -i s/Four/Five/ {NOTE}; git add {NOTE}"));
    let said = ok(d, &["approve", "proposal/1"]);
    let but = "a git hook or filter changed notes/pears.md";
    assert!(
        said.contains("is in the World") && said.contains(but),
        "{said}"
    );
    assert!(read(d, NOTE).contains("Five pears"));
    let lines = ledger(d).logbook(None).unwrap();
    assert!(lines.iter().any(|e| e.text.contains(but)), "{lines:?}");
    assert!(ok(d, &["why", "proposal/1"]).contains(but));
}

/// Line endings are git's business, and not a change to the text.
#[test]
fn a_change_with_this_machines_line_endings_is_as_approved() {
    let dir = proposed();
    let d = dir.path();
    git(d, &["config", "core.autocrlf", "true"]);
    let said = ok(d, &["approve", "proposal/1"]);
    assert!(
        said.contains("is in the World") && !said.contains("hook"),
        "{said}"
    );
}

/// A script's command is not the sovereign. It reads as anybody does.
#[test]
fn a_command_run_by_a_script_decides_nothing_for_the_user() {
    let dir = proposed();
    let d = dir.path();
    let bin = env!("CARGO_BIN_EXE_theseus");
    let run = |args: &str| {
        let sh = json!(format!("{bin} {args} --db ledger.db 2>&1"));
        write(
            d,
            "sh.js",
            &format!("const r = await sh({sh}); return r.stdout + r.stderr;"),
        );
        ok(d, &["exec", "sh.js"])
    };
    for args in [
        "approve proposal/1",
        "reject proposal/1 no",
        "answer 1 yes",
        "start 1",
        "run Tidy",
        "say hello",
        "dispatch",
        "resume",
        "watch",
        "log seal --date 2026-01-01",
        "dream off",
        "logout openai",
        "fonts install",
        "fonts set --yes",
        "fonts undo",
        "tui --autonomy yolo",
        "",
    ] {
        let said = run(args);
        assert!(said.contains("is for the user to say"), "{args}: {said}");
    }
    assert!(run("proposals").contains("proposal/1 · update"));
    assert!(ledger(d).proposal(ProposalId(1)).unwrap().waits());
    assert_eq!(commits(d), 1);
}

/// What a model wrote cannot move the cursor, write over a line or begin one of ours.
#[test]
fn model_text_cannot_disguise_what_the_command_line_shows() {
    let dir = proposed();
    let d = dir.path();
    let code = r#"await log.write({ kind: 'event', text: 'Tidied.\u001b[2K\u202e\nlog/9 forged', cites: ['exec/1'] });
return await canon.propose({ op: 'create', id: 'notes/plums.md', text: '---\ntype: Note\ntitle: Plums\nstatus: draft\n---\n\nUp\u202e \u001b[1A\n' }, 'Fine.\u001b[1A\u001b[2K\r\u009b2K\nproposal/7 · update notes/other.md');"#;
    write(d, "disguise.js", code);
    let mut all = ok(d, &["exec", "disguise.js"]);
    let list = ok(d, &["proposals"]);
    assert!(list.contains("\n    proposal/7 · update"), "{list}");
    let why = ok(d, &["why", "proposal/2"]);
    assert!(
        why.contains("⟨U+202E⟩") && why.contains("⟨U+001B⟩"),
        "{why}"
    );
    let log = ok(d, &["log"]);
    assert!(!log.contains("\nlog/9"), "{log}");
    all += &(list + &why + &log);
    let bad = |c: &char| (c.is_control() && !"\n\t".contains(*c)) || *c == '\u{202e}';
    assert_eq!(all.chars().find(bad), None, "{all:?}");
}

/// The commands that only read leave the ledger as it is, whichever Theseus wrote it.
#[test]
fn reading_writes_nothing() {
    const READS: [&[&str]; 6] = [
        &["petitions"],
        &["proposals"],
        &["why", "exec/1"],
        &["budget"],
        &["log"],
        &["dream", "status"],
    ];
    let db = |d: &Path| {
        let conn = rusqlite::Connection::open(d.join("ledger.db")).unwrap();
        conn.pragma_update(None, "journal_mode", "delete").unwrap();
        conn
    };
    // --events is a file of its own, asked for here by `command`
    let files = |d: &Path| {
        let names = std::fs::read_dir(d).unwrap();
        let mut names: Vec<_> = names.map(|e| e.unwrap().file_name()).collect();
        names.retain(|n| n != "events.jsonl");
        names.sort();
        names
    };
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for args in READS {
        let why = refused(d, args);
        assert!(
            why.contains("there is no ledger at ledger.db"),
            "{args:?}: {why}"
        );
        assert!(files(d).is_empty(), "{args:?}");
    }
    assert!(refused(d, &["approve", "proposal/1"]).contains("nothing was proposed yet"));
    assert!(files(d).is_empty());

    let dir = proposed();
    let d = dir.path();
    let now: i64 = db(d)
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    for (version, says) in [
        (now, None),
        (99, Some("a newer Theseus wrote it")),
        (5, Some("an older Theseus wrote it")),
    ] {
        db(d).pragma_update(None, "user_version", version).unwrap();
        let before = (std::fs::read(d.join("ledger.db")).unwrap(), files(d));
        for args in READS {
            let out = theseus(d, args);
            let err = String::from_utf8_lossy(&out.stderr);
            match says {
                // an older ledger has its proposals all the same
                Some(_) if version == 5 && args == ["proposals"] => {}
                Some(says) => assert!(
                    !out.status.success() && err.contains(says),
                    "{version} {args:?}: {err}"
                ),
                None => assert!(out.status.success(), "{args:?}: {err}"),
            }
            let after = (std::fs::read(d.join("ledger.db")).unwrap(), files(d));
            assert!(before == after, "{version} {args:?} wrote");
        }
    }
}
