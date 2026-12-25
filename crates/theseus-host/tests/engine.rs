use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use serde_json::{Value, json};
use theseus_host::ledger::{CallKey, EntryId, ExecutionId, Grade, Ledger, Origin, Status};
use theseus_host::script::ScriptError;
use theseus_host::{Completion, Engine, Event, Grant, Guarded, Launch, RunOutcome};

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
    e.answer(petition, "approve").unwrap();
    assert_eq!(returned(e.run(approved).unwrap()), json!("ran"));
    assert_eq!(lines(), 1);

    let refused = launch(&e, &code, Origin::Waking);
    let RunOutcome::Parked { petition, .. } = e.run(refused).unwrap() else {
        panic!("expected to park")
    };
    e.answer(petition, "no").unwrap();
    assert_eq!(returned(e.run(refused).unwrap()), json!("Denied"));
    assert_eq!(lines(), 1);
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
fn full_declarations_carry_every_grade() {
    let dir = tempfile::tempdir().unwrap();
    let dts = engine(dir.path()).declarations();
    for line in [
        "  read(path: string): Promise<string>; // pure",
        "  write(path: string, text: string): Promise<void>; // safe",
        "  edit(path: string, edits: Edit[]): Promise<void>; // once",
        "; // once (safe with idempotent: true)",
        "  ask(p: { question: string }): Promise<string>; // park: waits for the sovereign's answer",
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
    assert_eq!(error.name, theseus_host::STOPPED);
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
        matches!(&outcome, RunOutcome::Failed { error, .. } if error.name == theseus_host::STOPPED),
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
