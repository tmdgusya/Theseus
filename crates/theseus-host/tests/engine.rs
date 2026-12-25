use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use serde_json::{Value, json};
use theseus_host::ledger::{CallKey, EntryId, ExecutionId, Grade, Ledger, Origin, Status};
use theseus_host::script::ScriptError;
use theseus_host::{Completion, Engine, Event, Grant, Guarded, Launch, RunOutcome, STOPPED};

fn engine(dir: &Path) -> Engine {
    Engine::new(Ledger::open(&dir.join("ledger.db")).unwrap())
}

fn launch(e: &Engine, code: &str, origin: Origin) -> ExecutionId {
    e.start(Launch {
        code: code.into(),
        origin,
        role: "Scout".into(),
        model: Some("fast".into()),
        run_id: None,
    })
    .unwrap()
}

fn returned(outcome: RunOutcome) -> Value {
    match outcome {
        RunOutcome::Done {
            completion: Completion::Return(v),
            ..
        } => v,
        other => panic!("expected a return, got {other:?}"),
    }
}

fn record_events(e: &mut Engine) -> Rc<RefCell<Vec<Event>>> {
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    e.subscribe(move |ev| sink.borrow_mut().push(ev.clone()));
    events
}

#[test]
fn log_write_rejects_entries_without_real_citations() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let id = launch(
        &e,
        "const tryWrite = async (cites: string[]) => {\n\
           try { return await log.write({ kind: 'note', text: 'x', cites }); } catch (err: any) { return err.name; }\n\
         };\n\
         return [await tryWrite([]), await tryWrite(['exec/999']), await tryWrite(['nonsense'])];",
        Origin::Waking,
    );
    assert_eq!(
        returned(e.run(id).unwrap()),
        json!(["Uncited", "Uncited", "TypeError"])
    );
}

#[test]
fn log_write_stamps_dream_watch_and_signer_from_the_run_not_the_script() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let dream = launch(&e, "return 0;", Origin::Dream);
    let waking = launch(&e, "return 0;", Origin::Waking);
    e.run(dream).unwrap();
    e.run(waking).unwrap();

    let writer = launch(
        &e,
        &format!(
            "return [\n\
               await log.write({{ kind: 'event', text: 'from a dream', cites: ['exec/{d}', 'exec/{w}'] }}),\n\
               await log.write({{ kind: 'event', text: 'awake', cites: ['exec/{w}'], dream: false, signer: 'captain' }} as any),\n\
             ];",
            d = dream.0,
            w = waking.0
        ),
        Origin::Waking,
    );
    let ids = returned(e.run(writer).unwrap());
    let entry = |i: usize| {
        e.ledger
            .log_entry(EntryId(ids[i].as_i64().unwrap()))
            .unwrap()
            .unwrap()
    };
    let (cited_dream, awake) = (entry(0), entry(1));
    assert!(cited_dream.dream);
    assert!(!awake.dream);
    assert_eq!(
        (awake.watch.as_str(), awake.signer.as_str()),
        ("day", "Scout (fast)")
    );

    let night = launch(
        &e,
        &format!(
            "return await log.write({{ kind: 'note', text: 'n', cites: ['exec/{}'] }});",
            waking.0
        ),
        Origin::Dream,
    );
    let id = returned(e.run(night).unwrap());
    let entry = e
        .ledger
        .log_entry(EntryId(id.as_i64().unwrap()))
        .unwrap()
        .unwrap();
    assert_eq!((entry.watch.as_str(), entry.dream), ("night", false));
}

#[test]
fn log_correct_points_back_and_leaves_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let id = launch(
        &e,
        "const first = await log.write({ kind: 'weather', text: 'calm', cites: ['exec/1'] });\n\
         const fix = await log.correct(first, { text: 'storm', cites: ['exec/1'] });\n\
         return [first, fix];",
        Origin::Waking,
    );
    let ids = returned(e.run(id).unwrap());
    let original = e
        .ledger
        .log_entry(EntryId(ids[0].as_i64().unwrap()))
        .unwrap()
        .unwrap();
    let fix = e
        .ledger
        .log_entry(EntryId(ids[1].as_i64().unwrap()))
        .unwrap()
        .unwrap();
    assert_eq!(original.text, "calm");
    assert_eq!(
        (fix.text.as_str(), fix.kind.as_str(), fix.corrects),
        ("storm", "weather", Some(original.id))
    );
}

#[test]
fn a_parked_run_resumes_from_its_journal_and_sees_the_same_world() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let events = record_events(&mut e);
    let id = launch(
        &e,
        "const t = Date.now();\n\
         const r = Math.random();\n\
         await memo.set('r', r);\n\
         const a = await petition.ask({ question: 'go?' });\n\
         return { t, r, a, saved: await memo.get('r') };",
        Origin::Waking,
    );
    let RunOutcome::Parked { petition, question } = e.run(id).unwrap() else {
        panic!("expected to park")
    };
    assert_eq!(question, "go?");
    assert_eq!(e.ledger.execution(id).unwrap().status, Status::Parked);
    let first_now = e
        .ledger
        .journal_entry(id, 1)
        .unwrap()
        .unwrap()
        .result
        .unwrap();

    e.answer(petition, "yes").unwrap();
    events.borrow_mut().clear();
    let v = returned(e.run(id).unwrap());
    assert_eq!(json!({ "ok": v["t"] }), first_now);
    assert_eq!(v["r"], v["saved"]);
    assert_eq!(v["a"], json!("yes"));

    // Replayed calls produce no effect; only the new call does.
    let effects: Vec<u32> = events
        .borrow()
        .iter()
        .filter_map(|ev| match ev {
            Event::JournalEffect { seq, .. } => Some(*seq),
            _ => None,
        })
        .collect();
    assert_eq!(effects, [5]);
    assert_eq!(e.ledger.execution(id).unwrap().status, Status::Done);
}

#[test]
fn a_call_that_differs_from_the_journal_stops_the_execution_and_leaves_the_journal() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let id = launch(&e, "await fs.read('a.txt');", Origin::Waking);
    let recorded = CallKey {
        name: "sh".into(),
        args_hash: "abc".into(),
    };
    e.ledger
        .commit_intent(id, 1, &recorded, Grade::Once)
        .unwrap();

    let RunOutcome::Diverged { seq, expected, got } = e.run(id).unwrap() else {
        panic!("expected divergence")
    };
    assert_eq!((seq, expected), (1, Some(recorded.clone())));
    assert_eq!(got.unwrap().name, "fs.read");
    assert_eq!(e.ledger.execution(id).unwrap().status, Status::Diverged);
    let journal = e.ledger.journal(id).unwrap();
    assert_eq!((journal.len(), &journal[0].key), (1, &recorded));
}

#[test]
fn code_that_ends_before_its_journal_does_is_divergent() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let id = launch(&e, "return 1;", Origin::Waking);
    e.ledger
        .commit_intent(
            id,
            1,
            &CallKey {
                name: "sh".into(),
                args_hash: "abc".into(),
            },
            Grade::Once,
        )
        .unwrap();
    assert!(matches!(
        e.run(id).unwrap(),
        RunOutcome::Diverged {
            seq: 1,
            got: None,
            ..
        }
    ));
}

#[test]
fn guarded_policy_parks_once_calls_and_follows_the_answer() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    e.policy = Box::new(Guarded);
    let file = dir.path().join("effects.log");
    let code = format!(
        "await fs.read('{f}').catch(() => '');\n\
         try {{ await sh('echo ran >> {f}'); }} catch (err: any) {{ return err.name; }}\n\
         return 'ran';",
        f = file.display()
    );
    let lines = || {
        std::fs::read_to_string(&file)
            .map(|s| s.lines().count())
            .unwrap_or(0)
    };

    let approved = launch(&e, &code, Origin::Waking);
    let RunOutcome::Parked { petition, question } = e.run(approved).unwrap() else {
        panic!("expected to park")
    };
    assert!(question.contains("sh"), "{question}");
    assert_eq!(lines(), 0);
    // a yes in words is neither: it is not taken for a no, and the question still waits
    for unclear in ["네 좋아요, 그렇게 해주세요", "yes", "no"] {
        let why = e.answer(petition, unclear).unwrap_err().to_string();
        assert!(why.contains("`approve` or `reject`"), "{why}");
        assert_eq!(e.ledger.open_petitions().unwrap().len(), 1);
    }
    e.answer(petition, "approve: 네 좋아요").unwrap();
    let RunOutcome::Done {
        completion,
        console,
    } = e.run(approved).unwrap()
    else {
        panic!("expected it to run")
    };
    assert_eq!(completion, Completion::Return(json!("ran")));
    assert!(
        console[0].ends_with("with approve, and said: 네 좋아요"),
        "{console:?}"
    );
    assert_eq!(lines(), 1);

    let refused = launch(&e, &code, Origin::Waking);
    let RunOutcome::Parked { petition, .. } = e.run(refused).unwrap() else {
        panic!("expected to park")
    };
    e.answer(petition, "reject: 다음 주에요").unwrap();
    assert_eq!(returned(e.run(refused).unwrap()), json!("Denied"));
    assert_eq!(lines(), 1);
    let journal = e.ledger.journal(refused).unwrap();
    let why = journal.last().unwrap().result.as_ref().unwrap().to_string();
    assert!(
        why.contains("the sovereign said no") && why.contains("다음 주에요"),
        "{why}"
    );

    // a script that asks for a verdict itself compares it with the one word
    let code = "const a = await petition.ask({ question: 'Go?', options: ['approve', 'reject'] });\nreturn a === 'approve';";
    let asks = launch(&e, code, Origin::Waking);
    let RunOutcome::Parked { petition, .. } = e.run(asks).unwrap() else {
        panic!("expected to park")
    };
    assert!(e.answer(petition, "네").is_err());
    e.answer(petition, "Approve: 네, 짧게요").unwrap();
    let RunOutcome::Done {
        completion,
        console,
    } = e.run(asks).unwrap()
    else {
        panic!("expected it to end")
    };
    assert_eq!(completion, Completion::Return(json!(true)));
    assert!(console[0].contains("네, 짧게요"), "{console:?}");
}

#[test]
fn only_granted_functions_are_declared_and_an_ungranted_call_is_refused_in_the_journal() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.txt"), "pear\n").unwrap();
    let mut e = engine(dir.path());
    e.grant = Grant::only(["fs.read"]);
    let dts = e.declarations();
    assert!(
        dts.contains("declare const fs: {\n  read(path: string): Promise<string>; // pure\n};"),
        "{dts}"
    );
    assert!(
        dts.contains("declare function report("),
        "report is always granted:\n{dts}"
    );
    for absent in [
        "write(",
        "edit(",
        "function sh(",
        "const memo",
        "const petition",
        "const log",
        "Date.now",
        "Math.random",
    ] {
        assert!(!dts.contains(absent), "{absent} leaked into:\n{dts}");
    }
    let path = dir.path().join("notes.txt");
    let code = format!(
        "const refusal = async (f: () => Promise<unknown>) => {{ try {{ await f(); return 'ran'; }} catch (err: any) {{ return `${{err.name}}: ${{err.message}}`; }} }};\n\
         return [\n\
           await refusal(() => (globalThis as any).sh('echo no >> {out}')),\n\
           await refusal(() => (fs as any).write('{out}', 'no')),\n\
           await refusal(() => (globalThis as any).petition.ask({{ question: 'may I?' }})),\n\
           (await fs.read('{path}')).trim(),\n\
           typeof Date.now(),\n\
         ];",
        out = dir.path().join("out.txt").display(),
        path = path.display(),
    );
    let id = launch(&e, &code, Origin::Waking);
    let refused =
        "NotGranted: {} is not granted to the Scout role, so it is not among your declarations";
    assert_eq!(
        returned(e.run(id).unwrap()),
        json!([
            refused.replace("{}", "sh"),
            refused.replace("{}", "fs.write"),
            refused.replace("{}", "petition.ask"),
            "pear",
            "number"
        ])
    );
    assert!(
        !dir.path().join("out.txt").exists(),
        "no refused effect happened"
    );
    assert!(e.ledger.open_petitions().unwrap().is_empty());
    // Each refusal is a journaled call, settled without an effect, so `why` shows it.
    let journal: Vec<(String, Grade, Value)> = e
        .ledger
        .journal(id)
        .unwrap()
        .into_iter()
        .map(|j| {
            (
                j.key.name,
                j.grade,
                j.result.unwrap()["err"]["name"].clone(),
            )
        })
        .collect();
    assert_eq!(
        &journal[..3],
        [
            ("sh".into(), Grade::Once, json!("NotGranted")),
            ("fs.write".into(), Grade::Safe, json!("NotGranted")),
            ("petition.ask".into(), Grade::Park, json!("NotGranted")),
        ]
    );
}

#[test]
fn a_question_carries_its_options_and_refuses_ones_that_cannot_be_buttons() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let id = launch(
        &e,
        "const bad = [];\n\
         for (const options of [['8'], ['8', ' 8 '], ['8', ''], ['8', 'two\\nlines'], ['8', 9], '8 or 9']) {\n\
           try { await petition.ask({ question: '8 or 9?', options } as any); bad.push('asked'); }\n\
           catch (e: any) { bad.push(e.name); }\n\
         }\n\
         const a = await petition.ask({ question: '8 or 9?', options: ['8', '9'] });\n\
         return [a, ...bad];",
        Origin::Waking,
    );
    let RunOutcome::Parked { petition, .. } = e.run(id).unwrap() else {
        panic!("it should wait");
    };
    assert_eq!(e.ledger.petition(petition).unwrap().options, ["8", "9"]);
    // an answer of the sovereign's own is as good as an option
    e.answer(petition, "10").unwrap();
    let mut told = vec![json!("10")];
    told.extend(std::iter::repeat_n(json!("TypeError"), 6));
    assert_eq!(returned(e.run(id).unwrap()), json!(told));
}

#[test]
fn full_declarations_carry_every_grade() {
    let dir = tempfile::tempdir().unwrap();
    let dts = engine(dir.path()).declarations();
    for line in [
        "  read(path: string): Promise<string>; // pure",
        "  write(path: string, text: string): Promise<void>; // safe",
        "  edit(path: string, edits: Edit[]): Promise<void>; // once",
        "; // once (safe with idempotent: true)",
        "  ask(p: { question: string; options?: string[] }): Promise<string>; // park: waits for the sovereign's answer",
    ] {
        assert!(dts.contains(line), "missing {line:?} in:\n{dts}");
    }
}

#[test]
fn report_ends_the_execution_and_a_malformed_report_fails_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let good = launch(
        &e,
        "console.log('before');\nreport({ status: 'partial', summary: 'half', evidence: ['exec/1'] });\nconsole.log('after');",
        Origin::Waking,
    );
    let RunOutcome::Done {
        completion: Completion::Report(r),
        console,
    } = e.run(good).unwrap()
    else {
        panic!("expected report")
    };
    assert_eq!((r.summary.as_str(), r.evidence.len()), ("half", 1));
    assert_eq!(console, ["before"]);
    assert!(
        e.ledger.journal(good).unwrap().is_empty(),
        "report is not a journaled call"
    );

    for (code, name) in [
        (
            "try { report({ status: 'done', summary: 'x', evidence: ['exec/999'] }); } catch {}\nreturn 1;",
            "Uncited",
        ),
        (
            "report({ status: 'great', summary: 'x' } as any);",
            "TypeError",
        ),
    ] {
        let bad = launch(&e, code, Origin::Waking);
        let RunOutcome::Failed { error, .. } = e.run(bad).unwrap() else {
            panic!("expected failure for {code}")
        };
        assert_eq!(error.name, name);
        assert_eq!(e.ledger.execution(bad).unwrap().status, Status::Failed);
    }
}

#[test]
fn an_uncaught_error_fails_the_execution_as_data() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let id = launch(&e, "await fs.read('/definitely/not/here');", Origin::Waking);
    let RunOutcome::Failed { error, .. } = e.run(id).unwrap() else {
        panic!("expected failure")
    };
    assert_eq!(error.name, "IoError");
    let exec = e.ledger.execution(id).unwrap();
    assert_eq!(exec.status, Status::Failed);
    assert_eq!(
        exec.outcome.unwrap()["error"],
        serde_json::to_value(ScriptError { ..error }).unwrap()
    );
}

fn abort_when(e: &mut Engine, ready: impl Fn() -> bool + 'static) {
    e.stopped = Box::new(ready);
}

#[test]
fn an_abort_kills_the_command_under_way_and_starts_no_other_call() {
    let dir = tempfile::tempdir().unwrap();
    let (pid, wrote) = (dir.path().join("pid"), dir.path().join("wrote"));
    let mut e = engine(dir.path());
    let events = record_events(&mut e);
    let id = launch(
        &e,
        &format!(
            "try {{ await sh('echo begun; sleep 60 & echo $! > {p}.tmp; mv {p}.tmp {p}; wait'); }} catch (e) {{}}\n\
             await fs.write('{w}', 'after');\n\
             report({{ status: 'done', summary: 'all done' }});",
            p = pid.display(),
            w = wrote.display()
        ),
        Origin::Waking,
    );
    let begun = pid.clone();
    abort_when(&mut e, move || begun.exists());
    let started = std::time::Instant::now();
    let RunOutcome::Failed { error, .. } = e.run(id).unwrap() else {
        panic!("an aborted script does not report");
    };
    assert_eq!(error.name, STOPPED);
    assert!(started.elapsed().as_secs() < 20);
    assert!(!wrote.exists(), "no call starts after the abort");
    // the outcome of the effect that had begun is in the journal, and nothing after it
    let journal = e.ledger.journal(id).unwrap();
    assert_eq!(journal.len(), 1);
    let result = journal[0].result.as_ref().unwrap().to_string();
    assert!(
        result.contains("was killed") && result.contains("begun"),
        "{result}"
    );
    assert_eq!(e.ledger.execution(id).unwrap().status, Status::Failed);
    assert!(matches!(
        events.borrow().last(),
        Some(Event::ExecutionEnd { .. })
    ));
    // the grandchild went with its process group
    assert!(gone(&pid));
}

/// Whether the process whose id is in `file` is gone.
fn gone(file: &Path) -> bool {
    let id = std::fs::read_to_string(file).unwrap();
    let state = std::fs::read_to_string(format!("/proc/{}/stat", id.trim()));
    state.map_or(true, |s| s.contains(") Z"))
}

/// The shell is done at once; what it left in the background still writes to its output.
#[test]
fn an_abort_and_the_time_limit_reach_what_a_command_left_in_the_background() {
    let dir = tempfile::tempdir().unwrap();
    let pid = dir.path().join("pid");
    let code = |o: &str| {
        let p = pid.display();
        format!("return await sh('sleep 60 & echo $! > {p}.tmp; mv {p}.tmp {p}; echo started'{o});")
    };
    let started = std::time::Instant::now();
    let mut e = engine(dir.path());
    let id = launch(&e, &code(""), Origin::Waking);
    let begun = pid.clone();
    abort_when(&mut e, move || begun.exists());
    let RunOutcome::Failed { error, .. } = e.run(id).unwrap() else {
        panic!("an aborted script does not return");
    };
    assert_eq!(error.name, STOPPED);
    assert!(started.elapsed().as_secs() < 20);
    soon_gone(&pid);

    let mut e = engine(dir.path());
    let id = launch(&e, &code(", { timeout: 1000 }"), Origin::Waking);
    let RunOutcome::Done { completion, .. } = e.run(id).unwrap() else {
        panic!("it returns what there was");
    };
    let Completion::Return(got) = completion else {
        panic!("it returns");
    };
    assert_eq!(got["timedOut"], true, "{got}");
    assert_eq!(got["stdout"], "started\n", "{got}");
    assert!(started.elapsed().as_secs() < 40);
    soon_gone(&pid);
}

/// A server left running for the next script serves until its run is over, and no longer.
#[test]
fn what_a_command_leaves_running_ends_with_its_run() {
    let dir = tempfile::tempdir().unwrap();
    let pid = dir.path().join("pid");
    let mut e = engine(dir.path());
    let p = pid.display();
    // SIGTERM to the whole group is a common way to clean up, and must not free the rest
    let code = format!(
        "await sh('trap \"\" TERM; sleep 60 >/dev/null 2>&1 & echo $! > {p}; kill -TERM 0'); return 1;"
    );
    let id = launch(&e, &code, Origin::Waking);
    let started = std::time::Instant::now();
    assert!(matches!(e.run(id).unwrap(), RunOutcome::Done { .. }));
    assert!(started.elapsed().as_secs() < 20, "nobody waits for it");
    assert!(!gone(&pid), "the next script may use it");
    let id = launch(
        &e,
        "return (await sh('echo alone')).stdout;",
        Origin::Waking,
    );
    assert!(matches!(e.run(id).unwrap(), RunOutcome::Done { .. }));
    assert!(!gone(&pid));
    drop(e);
    soon_gone(&pid);
}

fn soon_gone(file: &Path) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !gone(file) {
        assert!(std::time::Instant::now() < until, "still there after 10s");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// This test runs itself in a second process, which is killed outright.
#[test]
fn a_command_does_not_outlive_the_theseus_that_ran_it() {
    const IN: &str = "THESEUS_TEST_KILLED_IN";
    let me = "a_command_does_not_outlive_the_theseus_that_ran_it";
    if let Some(dir) = std::env::var_os(IN) {
        let dir = Path::new(&dir);
        let pid = dir.join("pid").display().to_string();
        let mut e = engine(dir);
        let code = format!("await sh('sleep 60 & echo $! > {pid}.tmp; mv {pid}.tmp {pid}; wait');");
        let id = launch(&e, &code, Origin::Waking);
        e.run(id).unwrap();
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let pid = dir.path().join("pid");
    let mut theseus = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", me])
        .env(IN, dir.path())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let wait = |ready: &dyn Fn() -> bool| {
        while !ready() {
            assert!(std::time::Instant::now() < until);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    wait(&|| pid.exists());
    assert!(!gone(&pid));
    theseus.kill().unwrap();
    theseus.wait().unwrap();
    wait(&|| gone(&pid));
}

#[test]
fn an_abort_reaches_a_script_that_sleeps_or_computes() {
    for code in ["await sleep(60000); return 1;", "while (true) {}"] {
        let dir = tempfile::tempdir().unwrap();
        let mut e = engine(dir.path());
        let id = launch(&e, code, Origin::Waking);
        let from = std::time::Instant::now();
        abort_when(&mut e, move || from.elapsed().as_millis() > 200);
        let RunOutcome::Failed { error, .. } = e.run(id).unwrap() else {
            panic!("{code}: it did not stop");
        };
        assert_eq!(error.name, STOPPED, "{code}");
        assert!(from.elapsed().as_secs() < 10, "{code}");
    }
}

#[test]
fn an_execution_aborted_after_a_crash_says_what_may_have_happened() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let id = launch(&e, "await sh('touch x'); return 1;", Origin::Waking);
    let key = CallKey {
        name: "sh".into(),
        args_hash: "h".into(),
    };
    e.ledger.commit_intent(id, 1, &key, Grade::Once).unwrap();
    abort_when(&mut e, || true);
    assert!(matches!(e.run(id).unwrap(), RunOutcome::Failed { .. }));
    let journal = e.ledger.journal(id).unwrap();
    let result = journal[0].result.as_ref().unwrap().to_string();
    assert!(result.contains("Interrupted"), "{result}");
    assert!(e.run(id).is_err(), "it is over");
}

/// Whether a process whose command line holds `mark` is alive.
fn alive(mark: &str) -> bool {
    std::process::Command::new("pgrep")
        .args(["-f", mark])
        .output()
        .unwrap()
        .status
        .success()
}

#[test]
fn a_stop_kills_the_command_with_its_children_and_the_script_goes_no_further() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let after = dir.path().join("after");
    // a command that starts another, which would outlive its shell
    let mark = format!("sleep 61.{}", std::process::id());
    let id = launch(
        &e,
        &format!(
            "try {{ await sh({cmd}); }} catch (err: any) {{ console.log(err.name); }}\n\
             await fs.write({after}, 'went on');\nreturn 1;",
            cmd = json!(format!("{mark} & {mark}")),
            after = json!(after),
        ),
        Origin::Waking,
    );
    // once it runs; a stop is final
    let (stop, waits) = (std::cell::Cell::new(false), mark.clone());
    e.stopped = Box::new(move || {
        stop.set(stop.get() || alive(&waits));
        stop.get()
    });
    let outcome = e.run(id).unwrap();
    let RunOutcome::Failed { error, console } = outcome else {
        panic!("{outcome:?}")
    };
    assert_eq!(error.name, STOPPED);
    assert_eq!(console, ["Stopped"], "the script heard why");
    assert!(!after.exists());
    let gone = std::time::Instant::now();
    while alive(&mark) {
        assert!(gone.elapsed().as_secs() < 5, "a child outlived the stop");
    }
    // the cut call has its outcome, and nothing came after it
    let journal = e.ledger.journal(id).unwrap();
    assert_eq!(journal.len(), 1);
    assert_eq!(
        journal[0].result.as_ref().unwrap()["err"]["name"],
        "Stopped"
    );
    assert_eq!(e.ledger.execution(id).unwrap().status, Status::Failed);
}

#[test]
fn a_rerun_stopped_on_its_way_through_the_journal_has_not_diverged() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let id = launch(
        &e,
        "await memo.set('a', 1);\nawait memo.set('b', 2);\nawait petition.ask({ question: 'Go on?' });\nreturn 1;",
        Origin::Waking,
    );
    let RunOutcome::Parked { petition, .. } = e.run(id).unwrap() else {
        panic!("it asks")
    };
    e.answer(petition, "yes").unwrap();
    e.stopped = Box::new(|| true);
    let outcome = e.run(id).unwrap();
    assert!(
        matches!(&outcome, RunOutcome::Failed { error, .. } if error.name == STOPPED),
        "{outcome:?}"
    );
    assert_eq!(e.ledger.journal(id).unwrap().len(), 3, "the journal stays");
}

#[test]
fn a_sleep_ends_with_a_stop() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let id = launch(&e, "await sleep(60000);\nreturn 1;", Origin::Waking);
    let started = std::time::Instant::now();
    e.stopped = Box::new(move || started.elapsed().as_millis() > 300);
    assert!(matches!(e.run(id).unwrap(), RunOutcome::Failed { .. }));
    assert!(started.elapsed().as_secs() < 10);
}

#[test]
fn a_command_that_takes_too_long_is_killed_with_its_children() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path());
    let mark = format!("sleep 62.{}", std::process::id());
    let code = format!(
        "return await sh({}, {{ timeout: 300 }});",
        json!(format!("{mark} & {mark}"))
    );
    let id = launch(&e, &code, Origin::Waking);
    assert_eq!(returned(e.run(id).unwrap())["timedOut"], true);
    let gone = std::time::Instant::now();
    while alive(&mark) {
        assert!(gone.elapsed().as_secs() < 5, "a child outlived the timeout");
    }
}

/// `fs.list` in `root`: the paths under it, and what was printed beside them.
fn listed(e: &mut Engine, root: &Path, glob: &str) -> (Vec<String>, String) {
    let glob = json!(root.join(glob)).to_string();
    let id = launch(e, &format!("return await fs.list({glob});"), Origin::Waking);
    let RunOutcome::Done {
        completion: Completion::Return(found),
        console,
    } = e.run(id).unwrap()
    else {
        panic!("{glob} was not listed")
    };
    let at = format!("{}/", root.display());
    let found = found.as_array().unwrap().iter();
    let found = found.map(|p| p.as_str().unwrap().strip_prefix(&at).unwrap().to_owned());
    (found.collect(), console.join("\n").replace(&at, ""))
}

#[test]
fn a_listing_leaves_out_what_is_not_the_projects_work_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("pears");
    for (file, text) in [
        (".git/HEAD", ""),
        (".git/objects/aa", ""),
        (".theseus/ledger.sqlite", ""),
        (".theseus/.gitignore", "*"),
        (".gitignore", "/build/\n*.log\n!keep.log\n"),
        ("build/out/page.html", ""),
        ("src/build/page.html", ""),
        ("src/run.log", ""),
        ("src/keep.log", ""),
        ("src/.gitignore", "tmp\n"),
        ("src/tmp/x", ""),
        ("README.md", ""),
    ] {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let e = &mut engine(dir.path());
    let (found, told) = listed(e, &root, "**/*");
    assert_eq!(
        found,
        [
            ".gitignore",
            "README.md",
            "src",
            "src/.gitignore",
            "src/build",
            "src/build/page.html",
            "src/keep.log"
        ]
    );
    assert!(
        told.contains(" aside: .git, .theseus, build, src/run.log, src/tmp. "),
        "{told}"
    );
    // only what the glob would have named
    assert_eq!(
        listed(e, &root, "*.md"),
        (vec!["README.md".into()], "".into())
    );
    let (found, told) = listed(e, &root, "**/*.html");
    assert_eq!(found, ["src/build/page.html"]);
    assert!(told.contains(" aside: build. "), "{told}");
    // asked for by path
    for (glob, all) in [
        (".git/*", &[".git/HEAD", ".git/objects"][..]),
        (
            ".theseus/**/*",
            &[".theseus/.gitignore", ".theseus/ledger.sqlite"],
        ),
        ("build/**/*.html", &["build/out/page.html"]),
        ("src/tmp/*", &["src/tmp/x"]),
        ("src/run.log", &["src/run.log"]),
        ("build", &["build"]),
    ] {
        assert_eq!(
            listed(e, &root, glob),
            (all.iter().map(|p| (*p).to_owned()).collect(), "".into())
        );
    }
}

/// Journal.tla: a rerun gives the script the same list, and tells the model the same.
#[test]
fn what_was_left_out_of_a_listing_is_told_again_after_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir(root.join(".git")).unwrap();
    std::fs::write(root.join("a.md"), "").unwrap();
    let mut e = engine(dir.path());
    let glob = json!(root.join("*")).to_string();
    let code = format!(
        "const all = await fs.list({glob});\nconst ok = await petition.ask({{ question: 'Go on?' }});\nreturn all.includes({});",
        json!(root.join("a.md"))
    );
    let id = launch(&e, &code, Origin::Waking);
    let RunOutcome::Parked { petition, .. } = e.run(id).unwrap() else {
        panic!("it asks first")
    };
    std::fs::remove_dir(root.join(".git")).unwrap();
    e.answer(petition, "yes").unwrap();
    let RunOutcome::Done { console, .. } = e.run(id).unwrap() else {
        panic!("it goes on")
    };
    assert_eq!(console.len(), 1);
    assert!(console[0].contains(".git"), "{console:?}");
}
