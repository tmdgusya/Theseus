//! The crew end to end: the real binary, roles whose models are canned turns (set by the World's
//! `crew/<role>.md` docs), a parent run that proposes subtasks, and `theseus dispatch` sending
//! them out as a swarm. Everything asserted here is read back from the ledger, the event log and
//! `theseus why`.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};
use theseus_host::ledger::{
    DispatchDecision, Ledger, Ref, Run, RunId, RunStatus, Status, Task, TaskId, TaskStatus,
};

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
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A role doc that points a role at canned turns in `mocks/`.
fn role_doc(model: &str, fallback: &[&str], extra: &str) -> String {
    let fallback: Vec<String> = fallback
        .iter()
        .map(|f| format!("mock:../mocks/{f}"))
        .collect();
    format!(
        "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:../mocks/{model}\n    fallback: [{}]\n{extra}---\n",
        fallback.join(", ")
    )
}

/// A World in git: Voyage serves Epoch serves the World (the Vision), plus `crew/` docs.
fn fixture(crew: &[(&str, String)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path().join("world");
    write(
        &w,
        "world.md",
        "---\ntype: World\ntitle: Notes\nstatus: stable\ntheseus:\n  vision: Keep the notes tidy and trustworthy.\n---\n\n# Notes\n",
    );
    write(
        &w,
        "goals/epoch.md",
        "---\ntype: Goal\ntitle: Trustworthy notes\nstatus: stable\ntheseus:\n  horizon: epoch\n  relations:\n    - {rel: serves, to: ../world.md}\n---\n\nNotes anyone can trust.\n",
    );
    write(
        &w,
        "goals/voyage.md",
        "---\ntype: Goal\ntitle: Sorted notes\nstatus: stable\ntheseus:\n  horizon: voyage\n  relations:\n    - {rel: serves, to: epoch.md}\n---\n\nSort the notes.\n",
    );
    for (name, doc) in crew {
        write(&w, &format!("crew/{name}.md"), doc);
    }
    write(dir.path(), "notes.txt", "pear\napple\nfig\n");
    git(dir.path(), &["init", "--quiet", "--initial-branch=main"]);
    git(dir.path(), &["config", "user.name", "Test"]);
    git(
        dir.path(),
        &["config", "user.email", "test@example.invalid"],
    );
    git(dir.path(), &["config", "commit.gpgsign", "false"]);
    git(dir.path(), &["add", "world"]);
    git(dir.path(), &["commit", "--quiet", "-m", "seed"]);
    dir
}

/// Canned turns at `mocks/<name>`, optionally standing in for a named provider.
fn mock(dir: &Path, name: &str, provider: Option<&str>, turns: Value) {
    let body = match provider {
        Some(p) => json!({ "provider": p, "turns": turns }),
        None => turns,
    };
    write(dir, &format!("mocks/{name}"), &body.to_string());
}

/// One turn running `code`.
fn turn(code: &str) -> Value {
    json!({ "run": [code] })
}

fn report(status: &str, summary: &str) -> Value {
    turn(&format!(
        "report({{ status: '{status}', summary: {} }});",
        json!(summary)
    ))
}

fn theseus(dir: &Path, args: &[&str]) -> Output {
    crashing(dir, args, None)
}

/// The binary, aborted by `THESEUS_CRASH_AT=<crash>` when given (core dumps off).
fn crashing(dir: &Path, args: &[&str], crash: Option<&str>) -> Output {
    let bin = env!("CARGO_BIN_EXE_theseus");
    let mut cmd = if Command::new("prlimit").arg("--version").output().is_ok() {
        let mut c = Command::new("prlimit");
        c.args(["--core=0", "--", bin]);
        c
    } else {
        Command::new(bin)
    };
    cmd.args(args)
        .args(["--db", "ledger.db", "--events", "events.jsonl"])
        .current_dir(dir)
        .env_remove("THESEUS_UNDER")
        .env_remove("THESEUS_CRASH_AT");
    if let Some(c) = crash {
        cmd.env("THESEUS_CRASH_AT", c);
    }
    cmd.output().unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = theseus(dir, args);
    assert!(
        out.status.success(),
        "theseus {args:?}: {}\nstdout:\n{}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn ledger(dir: &Path) -> Ledger {
    Ledger::open(&dir.join("ledger.db")).unwrap()
}

fn events(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join("events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn named<'a>(events: &'a [Value], name: &str) -> Vec<&'a Value> {
    events.iter().filter(|e| e["event"] == name).collect()
}

fn task_titled(l: &Ledger, title: &str) -> Task {
    let mut all = Vec::new();
    for status in [
        TaskStatus::Proposed,
        TaskStatus::Active,
        TaskStatus::Done,
        TaskStatus::Partial,
        TaskStatus::Blocked,
        TaskStatus::Failed,
    ] {
        all.extend(l.tasks(status).unwrap());
    }
    all.into_iter()
        .find(|t| t.title == title)
        .unwrap_or_else(|| panic!("no Task titled {title:?}"))
}

fn only_run(l: &Ledger, task: TaskId) -> Run {
    let mut runs = l.runs_of(task).unwrap();
    assert_eq!(runs.len(), 1, "{task} has one run");
    runs.pop().unwrap()
}

/// The most runs that were open at one instant, from their recorded start and end times.
fn peak(runs: &[Run]) -> usize {
    let mut edges: Vec<(&str, i32)> = Vec::new();
    for r in runs {
        edges.push((&r.started_at, 1));
        edges.push((r.ended_at.as_deref().expect("every run ended"), -1));
    }
    // At the same millisecond, an end comes before a start.
    edges.sort_by(|a, b| a.0.cmp(b.0).then(a.1.cmp(&b.1)));
    let (mut open, mut most) = (0, 0);
    for (_, d) in edges {
        open += d;
        most = most.max(open);
    }
    most as usize
}

fn report_status(run: &Run) -> String {
    run.stop.as_ref().unwrap()["value"]["report"]["status"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A Navigator proposes three subtasks, one waiting for another; `dispatch --max 2` sends them
/// out under three roles, two at a time, the Auditor only after the Shipwright; the parent ends
/// done; and `why` on a child's execution reaches its role, its parent and the Vision.
#[test]
fn a_parent_task_splits_into_a_swarm_that_rolls_back_up() {
    let dir = fixture(&[
        ("navigator", role_doc("navigator.json", &[], "")),
        ("scout", role_doc("scout.json", &[], "")),
        ("shipwright", role_doc("shipwright.json", &[], "")),
        ("auditor", role_doc("auditor.json", &[], "")),
    ]);
    let d = dir.path();
    mock(
        d,
        "navigator.json",
        None,
        json!([
            turn(
                "const survey = await thread.propose({ title: 'Survey the notes', role: 'scout' });\n\
                 const sort = await thread.propose({ title: 'Sort the notes', role: 'shipwright' });\n\
                 const check = await thread.propose({ title: 'Check the sorted notes', role: 'auditor', after: [sort] });\n\
                 return [survey, sort, check];"
            ),
            report(
                "done",
                "split into a survey, a sort, and a check of the sort"
            ),
        ]),
    );
    mock(
        d,
        "scout.json",
        None,
        json!([turn(
            "const notes = await fs.read('notes.txt');\n\
             report({ status: 'done', summary: `${notes.trim().split('\\n').length} notes, unsorted` });"
        )]),
    );
    mock(
        d,
        "shipwright.json",
        None,
        json!([turn(
            "await sh('sleep 0.6');\n\
             const notes = await fs.read('notes.txt');\n\
             await fs.write('sorted.txt', notes.trim().split('\\n').sort().join('\\n') + '\\n');\n\
             report({ status: 'done', summary: 'wrote sorted.txt' });"
        )]),
    );
    mock(
        d,
        "auditor.json",
        None,
        json!([turn(
            "const sorted = (await fs.read('sorted.txt')).trim().split('\\n');\n\
             const ok = sorted.join() === [...sorted].sort().join();\n\
             report({ status: ok ? 'done' : 'failed', summary: ok ? 'sorted.txt is sorted' : 'not sorted' });"
        )]),
    );

    let out = ok(
        d,
        &[
            "run",
            "Plan the sort",
            "--role",
            "navigator",
            "--serves",
            "goals/voyage.md",
        ],
    );
    assert!(out.contains("reported done"), "{out}");
    let l = ledger(d);
    let parent = task_titled(&l, "Plan the sort");
    // Its own report is done, but its children are not yet: the parent is still active.
    assert_eq!(parent.status, TaskStatus::Active);
    let children = l.children(parent.id).unwrap();
    assert_eq!(children.len(), 3);
    assert!(children.iter().all(|c| c.status == TaskStatus::Proposed));

    let out = ok(d, &["dispatch", "--max", "2"]);
    println!("{out}");
    let survey = task_titled(&l, "Survey the notes");
    let sort = task_titled(&l, "Sort the notes");
    let check = task_titled(&l, "Check the sorted notes");
    assert_eq!(check.after, [sort.id]);

    // Three roles, each run recorded as its role, each reported done.
    let runs: Vec<Run> = [&survey, &sort, &check]
        .iter()
        .map(|t| only_run(&l, t.id))
        .collect();
    let roles: Vec<&str> = runs.iter().map(|r| r.role.as_str()).collect();
    assert_eq!(roles, ["scout", "shipwright", "auditor"]);
    for (t, r) in [&survey, &sort, &check].iter().zip(&runs) {
        assert_eq!(report_status(r), "done", "{}", t.title);
        assert_eq!(l.task(t.id).unwrap().status, TaskStatus::Done);
        let d = l.dispatches(t.id).unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].decision, DispatchDecision::Dispatched);
        assert_eq!(d[0].rule, "task");
        assert!(
            d[0].reason
                .en()
                .contains("inside the Voyage goals/voyage.md"),
            "{}",
            d[0].reason.en()
        );
    }
    for r in &runs {
        let first = l.session(r.id).unwrap().into_iter().next().unwrap();
        assert_eq!(first.run, r.id, "each crew run has its own transcript");
    }
    // Never more than two at sea, by the runs' own times and by the dispatcher's count. (That
    // the limit is reached and binds is `no_more_than_max_crews_are_at_sea_at_once`.)
    assert!(peak(&runs) <= 2, "{runs:#?}");
    let e = events(d);
    let starts = named(&e, "CrewStart");
    assert_eq!(starts.len(), 3);
    assert!(starts.iter().all(|s| s["crews"].as_u64().unwrap() <= 2));
    // The check started only once the sort had ended, and the sort's report reached its briefing.
    let (sort_run, check_run) = (&runs[1], &runs[2]);
    assert!(check_run.started_at > *sort_run.ended_at.as_ref().unwrap());
    let briefing = &l.session(check_run.id).unwrap()[0].body;
    assert!(
        briefing.to_string().contains("It follows task/3")
            && briefing.to_string().contains("wrote sorted.txt"),
        "{briefing}"
    );
    // Every child is done, so the parent is.
    assert_eq!(l.task(parent.id).unwrap().status, TaskStatus::Done);
    let settled: Vec<&Value> = named(&e, "TaskSettled")
        .into_iter()
        .filter(|s| s["task"] == json!(parent.id))
        .collect();
    assert_eq!(settled.last().unwrap()["status"], "done");

    // `why` on the Auditor's execution: role, parent Task, the proposing call, and the Vision.
    let exec = l.call_execution(check_run.id, "t1-1").unwrap().unwrap();
    let why = ok(d, &["why", &Ref::Exec(exec).to_string()]);
    println!("{why}");
    // The Scout and the Shipwright set out together, so which got run/2 is a race.
    let (scout_run, sort_run) = (&runs[0].id, &runs[1].id);
    for line in [
        "role     auditor · role-spec ".to_owned(),
        "task     task/4 \"Check the sorted notes\" · done".to_owned(),
        "orders   role auditor (named when it was proposed)".to_owned(),
        "after    task/3 \"Sort the notes\" · done".to_owned(),
        "dispatched at L1 → auditor (the Task named it)".to_owned(),
        "◀ part of task/1 \"Plan the sort\": proposed by exec/1#3".to_owned(),
        "exec/1#3 · thread.propose · safe · done".to_owned(),
        "role     navigator · role-spec ".to_owned(),
        "task     task/1 \"Plan the sort\" · done".to_owned(),
        format!("subtasks task/2 \"Survey the notes\" · done · scout {scout_run}"),
        format!("task/3 \"Sort the notes\" · done · shipwright {sort_run}"),
        "task/4 \"Check the sorted notes\" · done · auditor run/4".to_owned(),
        "✓ reaches the Vision: world.md".to_owned(),
    ] {
        assert!(why.contains(&line), "missing {line:?} in:\n{why}");
    }
    // A second dispatch finds nothing left to do.
    let out = ok(d, &["dispatch", "--max", "2"]);
    assert!(out.contains("nothing to dispatch"), "{out}");
}

/// Three ready Tasks and `--max 2`: two crews at sea, the third waits for a permit.
#[test]
fn no_more_than_max_crews_are_at_sea_at_once() {
    let dir = fixture(&[
        ("navigator", role_doc("navigator.json", &[], "")),
        ("shipwright", role_doc("shipwright.json", &[], "")),
    ]);
    let d = dir.path();
    mock(
        d,
        "navigator.json",
        None,
        json!([turn(
            "for (const n of [1, 2, 3]) await thread.propose({ title: `Sort part ${n}`, role: 'shipwright' });\n\
             report({ status: 'done', summary: 'three parts' });"
        )]),
    );
    mock(
        d,
        "shipwright.json",
        None,
        json!([turn(
            "await sh('sleep 0.5');\nreport({ status: 'done', summary: 'sorted a part' });"
        )]),
    );
    ok(
        d,
        &[
            "run",
            "Sort in parts",
            "--role",
            "navigator",
            "--serves",
            "goals/voyage.md",
        ],
    );
    ok(d, &["dispatch", "--max", "2"]);
    let l = ledger(d);
    let runs: Vec<Run> = (1..=3)
        .map(|n| only_run(&l, task_titled(&l, &format!("Sort part {n}")).id))
        .collect();
    assert_eq!(peak(&runs), 2, "{runs:#?}");
    let e = events(d);
    let counts: Vec<u64> = named(&e, "CrewStart")
        .iter()
        .map(|s| s["crews"].as_u64().unwrap())
        .collect();
    assert_eq!(counts.len(), 3);
    assert_eq!(counts.iter().max(), Some(&2), "{counts:?}");
    // The third crew set out only after another came back.
    let (mut at_sea, mut back, mut third) = (0, 0, None);
    for e in &e {
        match e["event"].as_str() {
            Some("CrewStart") => {
                at_sea += 1;
                if at_sea + back == 3 {
                    third = Some(back);
                }
            }
            Some("CrewEnd") => {
                at_sea -= 1;
                back += 1;
            }
            _ => {}
        }
        assert!(at_sea <= 2);
    }
    assert!(third.is_some_and(|back| back >= 1), "{third:?}");
    assert_eq!(task_titled(&l, "Sort in parts").status, TaskStatus::Done);
}

/// A Scout that calls `sh` or `fs.write` is refused, as data, journaled; neither is in the
/// declarations its runs get. A Shipwright running the same script does both.
#[test]
fn a_role_calls_only_what_it_is_granted() {
    let dir = fixture(&[]);
    let d = dir.path();
    let script = "const attempt = async (f: () => Promise<unknown>) => { try { await f(); return 'ran'; } catch (err: any) { return `${err.name}: ${err.message}`; } };\n\
                  const got = [\n\
                    await attempt(() => (globalThis as any).sh('echo hi > hi.txt')),\n\
                    await attempt(() => (globalThis as any).fs.write('w.txt', 'w')),\n\
                  ];\n\
                  report({ status: 'done', summary: JSON.stringify(got) });";
    mock(d, "both.json", None, json!([turn(script)]));
    let model = "mock:mocks/both.json";

    ok(
        d,
        &[
            "run",
            "Look around",
            "--role",
            "scout",
            "--model",
            model,
            "--serves",
            "goals/voyage.md",
        ],
    );
    let l = ledger(d);
    let scout = only_run(&l, task_titled(&l, "Look around").id);
    let summary: Vec<String> = serde_json::from_str(
        scout.stop.as_ref().unwrap()["value"]["report"]["summary"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let refused =
        "NotGranted: {} is not granted to the scout role, so it is not among your declarations";
    assert_eq!(
        summary,
        [
            refused.replace("{}", "sh"),
            refused.replace("{}", "fs.write")
        ]
    );
    assert!(!d.join("hi.txt").exists() && !d.join("w.txt").exists());
    let exec = l.call_execution(scout.id, "t1-1").unwrap().unwrap();
    let journal: Vec<(String, Value)> = l
        .journal(exec)
        .unwrap()
        .into_iter()
        .map(|j| (j.key.name, j.result.unwrap()["err"]["name"].clone()))
        .collect();
    assert_eq!(
        &journal[..2],
        [
            ("sh".into(), json!("NotGranted")),
            ("fs.write".into(), json!("NotGranted"))
        ]
    );

    // The declarations: what `theseus crew <role>` prints is what the run was given, by hash.
    let dts = ok(d, &["crew", "scout"]);
    let plank = &scout.plank_set.0["host-api"];
    assert!(dts.contains(&format!("host-api  {plank}")), "{dts}");
    assert!(dts.contains("declare const fs"), "{dts}");
    assert!(dts.contains("  read(path: string)"), "{dts}");
    assert!(!dts.contains("  write(path"), "{dts}");
    assert!(!dts.contains("sh("), "{dts}");
    assert!(!dts.contains("declare const petition"), "{dts}");
    let dts = ok(d, &["crew", "shipwright"]);
    assert!(dts.contains("  write(path") && dts.contains("sh("), "{dts}");

    ok(
        d,
        &[
            "run",
            "Make things",
            "--role",
            "shipwright",
            "--model",
            model,
            "--serves",
            "goals/voyage.md",
        ],
    );
    let shipwright = only_run(&l, task_titled(&l, "Make things").id);
    assert_ne!(shipwright.plank_set.0["host-api"], *plank);
    let summary = shipwright.stop.as_ref().unwrap()["value"]["report"]["summary"].clone();
    assert_eq!(summary, json!(json!(["ran", "ran"]).to_string()));
    assert!(d.join("hi.txt").exists() && d.join("w.txt").exists());

    // An unknown role is refused before anything is written.
    let out = theseus(d, &["run", "x", "--role", "pirate", "--model", model]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("`pirate` is not a crew role"));
}

/// The first model refuses; the run ends by that error and a new run retries on the fallback,
/// continuing the transcript on a new branch. Both attempts are in the ledger and in `why`.
#[test]
fn a_refusal_falls_back_to_the_next_model_as_a_recorded_retry() {
    let dir = fixture(&[("scout", role_doc("refuses.json", &["answers.json"], ""))]);
    let d = dir.path();
    mock(
        d,
        "refuses.json",
        None,
        json!([{ "text": "I would rather not.", "end": "refusal" }]),
    );
    mock(
        d,
        "answers.json",
        None,
        json!([turn(
            "report({ status: 'done', summary: (await fs.read('notes.txt')).trim().split('\\n').length + ' notes' });"
        )]),
    );
    let out = ok(
        d,
        &[
            "run",
            "Count the notes",
            "--role",
            "scout",
            "--serves",
            "goals/voyage.md",
        ],
    );
    assert!(out.contains("reported done"), "{out}");
    let l = ledger(d);
    let task = task_titled(&l, "Count the notes");
    assert_eq!(task.status, TaskStatus::Done);
    let runs = l.runs_of(task.id).unwrap();
    assert_eq!(runs.len(), 2);
    let (first, retry) = (&runs[0], &runs[1]);
    assert_eq!(first.stop.as_ref().unwrap()["reason"], "error");
    assert_eq!(first.stop.as_ref().unwrap()["error"]["kind"], "refusal");
    assert!(first.model.ends_with("refuses.json"));
    assert!(retry.model.ends_with("answers.json"));
    assert_eq!(retry.retry_of, Some(first.id));
    assert_eq!(retry.chain, first.chain);
    assert_eq!(retry.chain.len(), 2);
    assert_eq!(retry.status, RunStatus::Ended);
    // The retry's transcript is the first run's, up to its failure, then its own.
    let session = l.session(retry.id).unwrap();
    assert_eq!(session[0].run, first.id, "the briefing is the first run's");
    assert!(session[1..].iter().all(|e| e.run == retry.id));
    assert_eq!(retry.branch_from, Some(session[0].id));
    let first_session = l.session(first.id).unwrap();
    assert_eq!(first_session.len(), 2, "the briefing, then the end");
    let e = events(d);
    let starts = named(&e, "RunStart");
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[1]["retry_of"], json!(first.id));

    let exec = l.call_execution(retry.id, "t1-1").unwrap().unwrap();
    let why = ok(d, &["why", &Ref::Exec(exec).to_string()]);
    for line in [
        "run      run/2 · ended (concluded, reported done)",
        "attempt  2 of 2 on the chain mock:refuses.json → mock:answers.json",
        "retries  run/1 · ended (error: refusal) · model mock:refuses.json",
        "✓ reaches the Vision",
    ] {
        assert!(why.contains(line), "missing {line:?} in:\n{why}");
    }
}

/// With `independent: true` the Auditor sails on a provider other than the work it reviews, and
/// when none of its models can, the dispatcher holds it and says why.
#[test]
fn an_independent_auditor_never_shares_a_provider_with_the_work_it_reviews() {
    let setup = |auditor_fallback: &[&str]| {
        let dir = fixture(&[
            ("navigator", role_doc("navigator.json", &[], "")),
            ("shipwright", role_doc("build.json", &[], "")),
            (
                "auditor",
                role_doc(
                    "audit-alpha.json",
                    auditor_fallback,
                    "    independent: true\n",
                ),
            ),
        ]);
        let d = dir.path();
        mock(
            d,
            "navigator.json",
            Some("alpha"),
            json!([turn(
                "const build = await thread.propose({ title: 'Build it', role: 'shipwright' });\n\
                 await thread.propose({ title: 'Review it', role: 'auditor', after: [build] });\n\
                 report({ status: 'done', summary: 'build, then review' });"
            )]),
        );
        mock(
            d,
            "build.json",
            Some("alpha"),
            json!([report("done", "built")]),
        );
        mock(
            d,
            "audit-alpha.json",
            Some("alpha"),
            json!([report("done", "reviewed on alpha")]),
        );
        mock(
            d,
            "audit-beta.json",
            Some("beta"),
            json!([report("done", "reviewed on beta")]),
        );
        ok(
            d,
            &[
                "run",
                "Ship it",
                "--role",
                "navigator",
                "--serves",
                "goals/voyage.md",
            ],
        );
        dir
    };

    let dir = setup(&["audit-beta.json"]);
    let d = dir.path();
    ok(d, &["crew"]).contains("reviews   independently");
    ok(d, &["dispatch"]);
    let l = ledger(d);
    let build = only_run(&l, task_titled(&l, "Build it").id);
    let review_task = task_titled(&l, "Review it");
    let review = only_run(&l, review_task.id);
    assert!(build.plank_set.0["model"].starts_with("alpha/"));
    assert!(review.plank_set.0["model"].starts_with("beta/"));
    assert_eq!(
        review.chain.len(),
        1,
        "the alpha model is struck from the chain"
    );
    assert!(review.chain[0].ends_with("audit-beta.json"));
    let decision = l.dispatches(review_task.id).unwrap().pop().unwrap();
    assert_eq!(decision.decision, DispatchDecision::Dispatched);
    assert!(
        decision
            .reason
            .en()
            .contains(&format!("independent of {} on alpha", build.id))
            && decision.reason.en().contains("audit-beta.json (beta)"),
        "{}",
        decision.reason.en()
    );
    assert_eq!(task_titled(&l, "Ship it").status, TaskStatus::Done);

    // Only alpha models: it cannot be independent, so it does not sail.
    let dir = setup(&[]);
    let d = dir.path();
    let out = ok(d, &["dispatch"]);
    let l = ledger(d);
    let review_task = task_titled(&l, "Review it");
    assert!(
        l.runs_of(review_task.id).unwrap().is_empty(),
        "no run was started"
    );
    let decision = l.dispatches(review_task.id).unwrap().pop().unwrap();
    assert_eq!(decision.decision, DispatchDecision::Held);
    assert!(
        decision
            .reason
            .en()
            .contains("must run on a provider other than the work it reviews")
            && decision.reason.en().contains("on alpha"),
        "{}",
        decision.reason.en()
    );
    assert!(out.contains("held"), "{out}");
    assert_eq!(review_task.status, TaskStatus::Blocked);
    assert_eq!(task_titled(&l, "Ship it").status, TaskStatus::Blocked);
}

/// A Voyage that was reached lets nothing out by itself (Goals.tla `SendAlone`): work planned for
/// it before asks first, as work outside any Voyage does, and no new work can serve it.
#[test]
fn a_goal_that_is_over_sends_nothing_by_itself() {
    let dir = fixture(&[
        ("navigator", role_doc("navigator.json", &[], "")),
        ("scout", role_doc("scout.json", &[], "")),
    ]);
    let d = dir.path();
    let propose = "await thread.propose({ title: 'Survey', role: 'scout' });\n\
                   report({ status: 'done', summary: 'one survey' });";
    mock(d, "navigator.json", None, json!([turn(propose)]));
    mock(d, "scout.json", None, json!([report("done", "surveyed")]));
    let serve = ["--role", "navigator", "--serves", "goals/voyage.md"];
    ok(d, &[&["run", "Plan"][..], &serve].concat());
    let page = d.join("world/goals/voyage.md");
    let text = std::fs::read_to_string(&page).unwrap();
    let over = text.replace("horizon: voyage", "horizon: voyage\n  state: done");
    std::fs::write(&page, over).unwrap();
    ok(d, &["dispatch", "--autonomy", "L1"]);
    let l = ledger(d);
    let gate = l.dispatches(task_titled(&l, "Survey").id).unwrap().pop();
    let gate = gate.unwrap();
    assert_eq!(gate.decision, DispatchDecision::Asked);
    assert!(
        gate.reason.en().contains("reached or dropped"),
        "{}",
        gate.reason.en()
    );
}

/// L0 asks before every dispatch, and sails only what the sovereign approves; L1 sails inside a
/// Voyage and asks outside one; L2 proposes a Voyage to the Canon and sails.
#[test]
fn autonomy_decides_when_the_sovereign_is_asked_first() {
    let dir = fixture(&[
        ("navigator", role_doc("navigator.json", &[], "")),
        ("scout", role_doc("scout.json", &[], "")),
    ]);
    let d = dir.path();
    mock(
        d,
        "navigator.json",
        None,
        json!([turn(
            "await thread.propose({ title: 'Survey A', role: 'scout' });\n\
             await thread.propose({ title: 'Survey B', role: 'scout' });\n\
             await thread.propose({ title: 'Survey C', role: 'scout', serves: 'goals/epoch.md' });\n\
             await thread.propose({ title: 'Survey D', role: 'scout', serves: 'goals/epoch.md' });\n\
             report({ status: 'done', summary: 'four surveys' });"
        )]),
    );
    mock(d, "scout.json", None, json!([report("done", "surveyed")]));
    ok(
        d,
        &[
            "run",
            "Survey",
            "--role",
            "navigator",
            "--serves",
            "goals/voyage.md",
        ],
    );
    let l = ledger(d);
    let [a, b, c, dd] =
        ["Survey A", "Survey B", "Survey C", "Survey D"].map(|t| task_titled(&l, t).id);

    // L0: every Task waits for the sovereign; nothing sails.
    let out = ok(d, &["dispatch", "--autonomy", "L0"]);
    assert!(out.contains("answer with: theseus answer"), "{out}");
    let gates: Vec<_> = [a, b, c, dd]
        .iter()
        .map(|t| l.dispatches(*t).unwrap().pop().unwrap())
        .collect();
    assert!(gates.iter().all(|g| g.decision == DispatchDecision::Asked));
    assert!(gates.iter().all(|g| g.gate.is_some()));
    assert!(
        [a, b, c, dd]
            .iter()
            .all(|t| l.runs_of(*t).unwrap().is_empty())
    );
    let open = l.open_petitions().unwrap();
    assert_eq!(open.len(), 4);
    assert!(
        open[0]
            .question
            .en()
            .contains("You asked me to check with you before any work starts")
    );
    // The gate is an execution of the dispatcher's own, traced to the Task it gates.
    let why = ok(d, &["why", &format!("petition/{}", open[0].id.0)]);
    assert!(why.contains("dispatcher"), "{why}");
    assert!(
        why.contains("the dispatcher's gate for task/2 at L0"),
        "{why}"
    );
    assert!(why.contains("✓ reaches the Vision"), "{why}");

    ok(d, &["answer", &open[0].id.0.to_string(), "approve"]);
    let other = open[1].id.0.to_string();
    let unclear = theseus(d, &["answer", &other, "not now"]);
    let said = String::from_utf8_lossy(&unclear.stderr).into_owned();
    assert!(
        !unclear.status.success() && said.contains("`approve` or `reject`"),
        "{said}"
    );
    ok(d, &["answer", &other, "reject: not now"]);
    ok(d, &["dispatch", "--autonomy", "L0"]);
    let last = |t: TaskId| l.dispatches(t).unwrap().pop().unwrap();
    assert_eq!(last(a).decision, DispatchDecision::Dispatched);
    assert!(
        last(a).reason.en().contains("approved"),
        "{}",
        last(a).reason.en()
    );
    assert_eq!(l.task(a).unwrap().status, TaskStatus::Done);
    assert_eq!(last(b).decision, DispatchDecision::Declined);
    assert!(
        last(b).reason.en().contains("\"not now\""),
        "{}",
        last(b).reason.en()
    );
    assert_eq!(l.task(b).unwrap().status, TaskStatus::Blocked);
    assert!(l.runs_of(b).unwrap().is_empty());
    assert_eq!(last(c).decision, DispatchDecision::Asked, "still waiting");

    // L1 and L2 on fresh Tasks outside any Voyage (they serve the Epoch).
    let dir = fixture(&[
        ("navigator", role_doc("navigator.json", &[], "")),
        ("scout", role_doc("scout.json", &[], "")),
    ]);
    let d = dir.path();
    mock(
        d,
        "navigator.json",
        None,
        json!([turn(
            "await thread.propose({ title: 'Survey inside', role: 'scout' });\n\
             await thread.propose({ title: 'Survey outside', role: 'scout', serves: 'goals/epoch.md' });\n\
             report({ status: 'done', summary: 'two surveys' });"
        )]),
    );
    mock(d, "scout.json", None, json!([report("done", "surveyed")]));
    ok(
        d,
        &[
            "run",
            "Survey",
            "--role",
            "navigator",
            "--serves",
            "goals/voyage.md",
        ],
    );
    ok(d, &["dispatch", "--autonomy", "L1"]);
    let l = ledger(d);
    let inside = task_titled(&l, "Survey inside").id;
    let outside = task_titled(&l, "Survey outside").id;
    let last = |t: TaskId| l.dispatches(t).unwrap().pop().unwrap();
    assert_eq!(last(inside).decision, DispatchDecision::Dispatched);
    assert_eq!(last(outside).decision, DispatchDecision::Asked);
    assert!(
        last(outside)
            .reason
            .en()
            .contains("not part of a plan you agreed to"),
        "{}",
        last(outside).reason.en()
    );
    // L2 does not take back what L1 asked: the sovereign still decides it.
    ok(d, &["dispatch", "--autonomy", "L2"]);
    assert_eq!(last(outside).decision, DispatchDecision::Asked);

    let dir = fixture(&[
        ("navigator", role_doc("navigator.json", &[], "")),
        ("scout", role_doc("scout.json", &[], "")),
    ]);
    let d = dir.path();
    mock(
        d,
        "navigator.json",
        None,
        json!([turn(
            "await thread.propose({ title: 'Survey outside', role: 'scout', serves: 'goals/epoch.md' });\n\
             report({ status: 'done', summary: 'one survey' });"
        )]),
    );
    mock(d, "scout.json", None, json!([report("done", "surveyed")]));
    ok(
        d,
        &[
            "run",
            "Survey",
            "--role",
            "navigator",
            "--serves",
            "goals/voyage.md",
        ],
    );
    ok(d, &["dispatch", "--autonomy", "L2"]);
    let l = ledger(d);
    let outside = task_titled(&l, "Survey outside");
    let decision = l.dispatches(outside.id).unwrap().pop().unwrap();
    assert_eq!(decision.decision, DispatchDecision::Dispatched);
    assert!(
        decision
            .reason
            .en()
            .contains("L2 dispatches it, and its gate proposes the Voyage goals/voyage-task-2.md"),
        "{}",
        decision.reason.en()
    );
    let gate = l.execution(decision.gate.unwrap()).unwrap();
    assert_eq!(gate.status, Status::Done);
    assert_eq!(gate.role, "dispatcher");
    assert!(gate.code.contains("canon.propose"));
    assert_eq!(outside.status, TaskStatus::Done);
    let _: RunId = only_run(&l, outside.id).id;
}

/// The dispatcher dies with crews at sea; dispatching again finishes the swarm from the ledger:
/// no Task is decided twice, no run is started twice, no effect happens twice. The crew that was in
/// the middle of a command hears that: the command may have run, so nobody runs it for it again.
#[test]
fn a_dispatch_cut_short_is_finished_by_the_next_one() {
    let dir = fixture(&[
        ("navigator", role_doc("navigator.json", &[], "")),
        ("shipwright", role_doc("shipwright.json", &[], "")),
    ]);
    let d = dir.path();
    mock(
        d,
        "navigator.json",
        None,
        json!([turn(
            "const a = await thread.propose({ title: 'Part A', role: 'shipwright' });\n\
             await thread.propose({ title: 'Part B', role: 'shipwright', after: [a] });\n\
             await thread.propose({ title: 'Part C', role: 'shipwright' });\n\
             report({ status: 'done', summary: 'three parts' });"
        )]),
    );
    mock(
        d,
        "shipwright.json",
        None,
        json!([
            turn(
                "const t = await thread.task();\n\
                 if (t.title === 'Part A') {\n\
                   try { await sh('touch began; sleep 600; echo late >> effects.log'); }\n\
                   catch (e) { await sh(`echo ${e.name} >> told.log`); }\n\
                 }\n\
                 if (t.title === 'Part C') await sh('while ! test -e began; do sleep 0.02; done');\n\
                 await sh(`echo ${t.id} >> effects.log`);\n\
                 return t.id;"
            ),
            report("done", "made a part"),
        ]),
    );
    ok(
        d,
        &[
            "run",
            "Make three parts",
            "--role",
            "navigator",
            "--serves",
            "goals/voyage.md",
        ],
    );
    // Abort right after the script of Part C has run, with Part A in the middle of its command:
    // both runs are open, and only the effect of C has happened.
    let out = crashing(d, &["dispatch", "--max", "2"], Some("ToolExecutionEnd:1"));
    assert!(!out.status.success(), "the crash fired");
    let log = |name: &str| std::fs::read_to_string(d.join(name)).unwrap();
    assert_eq!(log("effects.log"), "task/4\n");
    let l = ledger(d);
    assert!(!l.open_runs().unwrap().is_empty(), "a run was cut short");
    ok(d, &["dispatch", "--max", "2"]);
    for title in ["Part A", "Part B", "Part C"] {
        let t = task_titled(&l, title);
        assert_eq!(t.status, TaskStatus::Done, "{title}");
        assert_eq!(
            l.dispatches(t.id).unwrap().len(),
            1,
            "{title} was decided once"
        );
        assert_eq!(report_status(&only_run(&l, t.id)), "done", "{title}");
    }
    assert_eq!(log("told.log"), "Interrupted\n", "said once");
    assert_eq!(log("effects.log"), "task/4\ntask/2\ntask/3\n", "each once");
    assert_eq!(task_titled(&l, "Make three parts").status, TaskStatus::Done);
}

/// The dispatcher dies as its first crew sets out. Only what a crew could take at once had been
/// decided, and `theseus resume` begins that one: its record says dispatched, and it has no run.
#[test]
fn a_task_decided_when_the_process_died_is_begun_by_resume() {
    let dir = fixture(&[
        ("navigator", role_doc("navigator.json", &[], "")),
        ("shipwright", role_doc("shipwright.json", &[], "")),
    ]);
    let d = dir.path();
    mock(
        d,
        "navigator.json",
        None,
        json!([turn(
            "for (const p of ['A', 'B', 'C']) await thread.propose({ title: `Part ${p}`, role: 'shipwright' });\n\
             report({ status: 'done', summary: 'three parts' });"
        )]),
    );
    mock(d, "shipwright.json", None, json!([report("done", "made")]));
    ok(
        d,
        &[
            "run",
            "Make three parts",
            "--role",
            "navigator",
            "--serves",
            "goals/voyage.md",
        ],
    );
    let out = crashing(d, &["dispatch", "--max", "1"], Some("CrewStart:1"));
    assert!(!out.status.success(), "the crash fired");
    let l = ledger(d);
    let part = |p: &str| task_titled(&l, &format!("Part {p}"));
    assert_eq!(part("A").status, TaskStatus::Active);
    assert!(l.runs_of(part("A").id).unwrap().is_empty());
    for p in ["B", "C"] {
        assert_eq!(part(p).status, TaskStatus::Proposed, "Part {p}");
        assert_eq!(l.dispatches(part(p).id).unwrap(), [], "Part {p}");
    }

    ok(d, &["resume"]);
    assert_eq!(part("A").status, TaskStatus::Done);
    assert_eq!(l.dispatches(part("A").id).unwrap().len(), 1);
    assert_eq!(report_status(&only_run(&l, part("A").id)), "done");
    assert_eq!(part("B").status, TaskStatus::Proposed);
    ok(d, &["dispatch", "--max", "1"]);
    assert_eq!(task_titled(&l, "Make three parts").status, TaskStatus::Done);
}

/// Only roles that plan or build may ask the sovereign. Any role may propose a change to what the
/// project is for: its work goes on, and the sovereign is asked once, with the change to read.
#[test]
fn a_change_to_the_vision_is_asked_about_once_and_holds_no_work_up() {
    let dir = fixture(&[("cartographer", role_doc("cartographer.json", &[], ""))]);
    let d = dir.path();
    let vision = "---\ntype: World\ntitle: Notes\nstatus: draft\ntheseus:\n  vision: Keep the notes tidy, sorted and trustworthy.\n---\n\n# Notes\n";
    mock(
        d,
        "cartographer.json",
        None,
        json!([
            turn(
                "try { await (globalThis as any).petition.ask({ question: 'may I?' }); return 'asked'; } catch (e: any) { return e.name; }"
            ),
            turn(&format!(
                "return await canon.propose({{ op: 'update', id: 'world.md', text: {} }}, 'say sorted');",
                json!(vision)
            )),
            report("done", "proposed a sharper Vision"),
        ]),
    );
    let out = ok(
        d,
        &[
            "run",
            "Sharpen the Vision",
            "--role",
            "cartographer",
            "--serves",
            "goals/voyage.md",
        ],
    );
    assert!(out.contains("NotGranted"), "{out}");
    assert!(!out.contains("waits for the sovereign"), "{out}");
    let l = ledger(d);
    assert!(l.open_petitions().unwrap().is_empty());
    let task = task_titled(&l, "Sharpen the Vision");
    assert_eq!(task.status, TaskStatus::Done);
    let run = only_run(&l, task.id);
    let waiting = ok(d, &["proposals"]);
    assert!(waiting.contains("only you may approve it"), "{waiting}");
    assert_eq!(run.role, "cartographer");
}
