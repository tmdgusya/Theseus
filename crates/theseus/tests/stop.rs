//! Stopping one Task, and taking up what a killed process left, with the real binary: roles on
//! canned turns, commands that really run, and processes that are really killed. Read back from
//! the ledger and from the processes left on this machine.

use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use theseus_host::ledger::{ExecutionId, Ledger, RunStatus, Task, TaskId, TaskStatus};

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
}

/// A World in git with a role per entry, each on one canned script followed by its report.
fn fixture(roles: &[(&str, String)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(
        d,
        "world/world.md",
        "---\ntype: World\ntitle: Notes\nstatus: stable\ntheseus:\n  vision: Keep the notes tidy.\n---\n\n# Notes\n",
    );
    write(
        d,
        "world/goals/epoch.md",
        "---\ntype: Goal\ntitle: Trustworthy notes\nstatus: stable\ntheseus:\n  horizon: epoch\n  relations:\n    - {rel: serves, to: ../world.md}\n---\n\nNotes anyone can trust.\n",
    );
    write(
        d,
        "world/goals/voyage.md",
        "---\ntype: Goal\ntitle: Sorted notes\nstatus: stable\ntheseus:\n  horizon: voyage\n  relations:\n    - {rel: serves, to: epoch.md}\n---\n\nSort the notes.\n",
    );
    for (name, code) in roles {
        write(
            d,
            &format!("world/crew/{name}.md"),
            &format!(
                "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/{name}.json\n    fallback: []\n---\n"
            ),
        );
        write(
            d,
            &format!("mocks/{name}.json"),
            &json!([
                { "run": [code] },
                { "run": ["report({ status: 'done', summary: 'all of it' });"] },
            ])
            .to_string(),
        );
    }
    git(d, &["init", "--quiet", "--initial-branch=main"]);
    git(d, &["config", "user.name", "Test"]);
    git(d, &["config", "user.email", "test@example.invalid"]);
    git(d, &["config", "commit.gpgsign", "false"]);
    git(d, &["add", "world"]);
    git(d, &["commit", "--quiet", "-m", "seed"]);
    dir
}

/// A command that waits for the file `name` in the working directory.
fn wait_for(name: &str) -> String {
    format!("while [ ! -e {name} ]; do sleep 0.05; done")
}

fn sh(command: &str) -> String {
    format!("await sh({}, {{ timeout: 60000 }});", json!(command))
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_theseus"));
    cmd.args(args)
        .args(["--db", "ledger.db"])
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

/// A process that is killed, should a test fail while it runs.
struct Running(Child);

impl Running {
    fn new(dir: &Path, args: &[&str]) -> Running {
        let mut cmd = command(dir, args);
        Running(
            cmd.stdout(Stdio::null())
                .stderr(Stdio::inherit())
                .spawn()
                .unwrap(),
        )
    }

    fn kill(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }

    fn back(&mut self) {
        until("the process is back", || {
            self.0.try_wait().unwrap().is_some()
        });
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "not in 30s: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Whether a process whose command line holds `mark` is alive.
fn alive(mark: &str) -> bool {
    let out = Command::new("pgrep").args(["-f", mark]).output().unwrap();
    out.status.success()
}

fn ledger(dir: &Path) -> Ledger {
    Ledger::open(&dir.join("ledger.db")).unwrap()
}

fn titled(l: &Ledger, title: &str) -> Task {
    let task = (1..)
        .map_while(|id| l.task(TaskId(id)).ok())
        .find(|t| t.title == title);
    task.unwrap_or_else(|| panic!("no Task {title:?}"))
}

fn stops(l: &Ledger, task: TaskId) -> Vec<Value> {
    let runs = l.runs_of(task).unwrap();
    assert!(runs.iter().all(|r| r.status == RunStatus::Ended));
    runs.into_iter().map(|r| r.stop.unwrap()).collect()
}

#[test]
fn stopping_one_task_ends_its_commands_and_leaves_the_others_at_work() {
    let mark = format!("sleep 71.{}", std::process::id());
    let dir = fixture(&[
        (
            "navigator",
            "const long = await thread.propose({ title: 'Long', role: 'crew' });\n\
             await thread.propose({ title: 'Other', role: 'shipwright' });\n\
             await thread.propose({ title: 'After long', role: 'auditor', after: [long] });\n\
             report({ status: 'done', summary: 'split' });"
                .into(),
        ),
        ("crew", sh(&format!("touch long; {mark} & {mark}"))),
        (
            "shipwright",
            sh(&format!("touch other; {}", wait_for("go"))),
        ),
        ("auditor", sh("touch audited")),
    ]);
    let d = dir.path();
    ok(
        d,
        &[
            "run",
            "Plan",
            "--role",
            "navigator",
            "--serves",
            "goals/voyage.md",
        ],
    );
    let l = ledger(d);
    let long = titled(&l, "Long").id;
    let early = theseus(d, &["stop", &long.to_string()]);
    assert!(!early.status.success(), "it has not started");

    let mut dispatch = Running::new(d, &["dispatch", "--max", "2"]);
    until("both are at work", || {
        d.join("long").exists() && d.join("other").exists() && alive(&mark)
    });
    let said = ok(d, &["stop", &long.to_string()]);
    assert_eq!(
        said,
        format!("{long} \"Long\" stopped; what it had done stays\n")
    );
    until("its commands are gone", || !alive(&mark));
    assert_eq!(l.task(long).unwrap().status, TaskStatus::Failed);
    assert_eq!(stops(&l, long)[0]["reason"], "aborted");

    let other = titled(&l, "Other").id;
    assert_eq!(l.runs_of(other).unwrap()[0].status, RunStatus::Running);
    assert!(dispatch.0.try_wait().unwrap().is_none(), "it goes on");
    write(d, "go", "");
    dispatch.back();
    assert_eq!(l.task(other).unwrap().status, TaskStatus::Done);
    // what waited for the stopped Task is held, and says why
    let after = titled(&l, "After long").id;
    assert_eq!(l.task(after).unwrap().status, TaskStatus::Blocked);
    assert!(!d.join("audited").exists());
    let held = l.dispatches(after).unwrap().pop().unwrap();
    assert!(
        held.reason.en().contains("which was stopped"),
        "{}",
        held.reason.en()
    );

    // a stop is final, and there is nothing left to stop
    ok(d, &["resume"]);
    ok(d, &["dispatch"]);
    assert_eq!(l.runs_of(long).unwrap().len(), 1);
    assert!(!theseus(d, &["stop", &long.to_string()]).status.success());
}

#[test]
fn a_task_that_waits_for_an_answer_can_be_stopped() {
    let dir = fixture(&[(
        "crew",
        "const a = await petition.ask({ question: 'Which way?' });\nawait fs.write('answered', a);"
            .into(),
    )]);
    let d = dir.path();
    let _ = theseus(d, &["run", "Ask first"]);
    let l = ledger(d);
    let petition = l.open_petitions().unwrap()[0].id;
    ok(d, &["stop", "task/1"]);
    assert_eq!(l.task(TaskId(1)).unwrap().status, TaskStatus::Failed);
    assert!(l.open_petitions().unwrap().is_empty());
    let late = theseus(d, &["answer", &petition.0.to_string(), "left"]);
    assert!(!late.status.success(), "nobody waits for it");
    ok(d, &["resume"]);
    assert_eq!(stops(&l, TaskId(1)).len(), 1);
    assert!(!d.join("answered").exists());
}

/// Two Tasks are cut short by the same kind of kill. The one the sovereign had stopped ends there;
/// the other goes on from where it stood, and repeats nothing it had done.
#[test]
fn killed_work_goes_on_and_stopped_work_does_not() {
    let code = "const { title } = await thread.task();
await sh(`echo once >> ${title}.log`);
while (!(await fs.list('*')).includes('go')) await sleep(50);
await sh(`echo after >> ${title}.log`);";
    let dir = fixture(&[("crew", code.into())]);
    let d = dir.path();
    let text = |name: &str| std::fs::read_to_string(d.join(name)).unwrap_or_default();
    let mut kept = Running::new(d, &["run", "Kept"]);
    let mut stopped = Running::new(d, &["run", "Stopped"]);
    // its place in the journal: the first command is over, and it waits
    until("both did their first part", || {
        d.join("ledger.db").exists() && {
            let l = ledger(d);
            [1, 2].iter().all(|&id| {
                l.journal(ExecutionId(id))
                    .is_ok_and(|calls| calls.len() >= 4)
            })
        }
    });
    kept.kill();
    stopped.kill();
    write(d, "go", "");

    assert_eq!(text("Kept.log"), "once\n");
    let l = ledger(d);
    let (kept, stopped) = (titled(&l, "Kept").id, titled(&l, "Stopped").id);
    // the stop was written, and the process died before it acted on it
    l.stop_task(stopped).unwrap();
    ok(d, &["resume"]);
    assert_eq!(text("Kept.log"), "once\nafter\n");
    assert_eq!(l.task(kept).unwrap().status, TaskStatus::Done);
    assert_eq!(text("Stopped.log"), "once\n");
    assert_eq!(l.task(stopped).unwrap().status, TaskStatus::Failed);
    assert_eq!(stops(&l, stopped)[0]["reason"], "aborted");
}

#[test]
fn a_killed_process_takes_its_commands_with_it() {
    let mark = format!("sleep 72.{}", std::process::id());
    let dir = fixture(&[("crew", sh(&format!("{mark} & {mark}")))]);
    let mut run = Running::new(dir.path(), &["run", "Sleep"]);
    until("the command runs", || alive(&mark));
    run.kill();
    until("the command is gone", || !alive(&mark));
}

#[test]
fn a_second_process_keeps_away_from_a_task_that_is_being_worked_on() {
    let code = format!("await sh('echo once >> log');\n{}", sh(&wait_for("go")));
    let dir = fixture(&[("crew", code)]);
    let d = dir.path();
    let mut run = Running::new(d, &["run", "Alone"]);
    until("it works", || d.join("log").exists());
    ok(d, &["resume"]);
    let l = ledger(d);
    assert_eq!(l.runs_of(TaskId(1)).unwrap()[0].status, RunStatus::Running);
    write(d, "go", "");
    run.back();
    assert_eq!(l.task(TaskId(1)).unwrap().status, TaskStatus::Done);
    assert_eq!(std::fs::read_to_string(d.join("log")).unwrap(), "once\n");
}
