//! `theseus resume` never reruns a fantasy's practice run. A practice run a crash left `running`
//! would otherwise be rerun on the waking engine, with real effects; it is discarded instead,
//! while a waking execution the same crash left behind is still resumed.

use std::path::Path;
use std::process::Command;

use theseus_host::ledger::{Ledger, Origin, Status};
use theseus_host::{Engine, Launch};

fn launch(code: String, origin: Origin, run_id: Option<&str>) -> Launch {
    Launch {
        code,
        origin,
        role: "crew".into(),
        model: None,
        run_id: run_id.map(str::to_owned),
    }
}

fn path_literal(p: &Path) -> String {
    serde_json::Value::from(p.display().to_string()).to_string()
}

#[test]
fn resume_discards_a_crashed_practice_run_and_performs_none_of_its_effects() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let db = d.join("ledger.db");
    let leak = d.join("leaked.txt");
    let resumed = d.join("resumed.txt");
    let mut engine = Engine::new(Ledger::open(&db).unwrap());

    // The anchor: real work, finished.
    let anchor = engine
        .start(launch(
            "await memo.set('seen', 1);\nreturn 1;".into(),
            Origin::Waking,
            None,
        ))
        .unwrap();
    engine.run(anchor).unwrap();

    // A practice run of a fantasy anchored there, as `Practice` starts one: a dream execution
    // under `dream/fantasy/<id>` whose journal holds the anchor's calls, settled. The process
    // died before the script got past them; its next call writes a file.
    let practice = engine
        .start(launch(
            format!(
                "await memo.set('seen', 1);\nawait fs.write({}, 'a dream reached the world');\nreturn 2;",
                path_literal(&leak)
            ),
            Origin::Dream,
            Some("dream/fantasy/0123456789abcdef"),
        ))
        .unwrap();
    for e in engine.ledger.journal(anchor).unwrap() {
        engine
            .ledger
            .commit_settled(practice, e.seq, &e.key, e.grade, &e.result.unwrap())
            .unwrap();
    }

    // A waking execution the same crash left behind: resume must still run it.
    let waking = engine
        .start(launch(
            format!(
                "await fs.write({}, 'resumed');\nreturn 3;",
                path_literal(&resumed)
            ),
            Origin::Waking,
            None,
        ))
        .unwrap();
    drop(engine);

    let out = Command::new(env!("CARGO_BIN_EXE_theseus"))
        .env_remove("THESEUS_UNDER")
        .args(["resume", "--db"])
        .arg(&db)
        .arg("--world")
        .arg(d.join("no-world"))
        .current_dir(d)
        .env_remove("THESEUS_CRASH_AT")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "theseus resume: {}\n{stdout}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );

    assert!(!leak.exists(), "the practice run's write reached the world");
    let l = Ledger::open(&db).unwrap();
    let p = l.execution(practice).unwrap();
    assert_eq!(p.status, Status::Failed);
    assert_eq!(p.outcome.unwrap()["error"]["name"], "Discarded");
    assert_eq!(
        l.journal(practice).unwrap().len(),
        1,
        "the practice run made no call past the settled journal"
    );

    assert_eq!(
        std::fs::read_to_string(&resumed).unwrap(),
        "resumed",
        "{stdout}"
    );
    assert_eq!(l.execution(waking).unwrap().status, Status::Done);
    assert!(l.resumable().unwrap().is_empty());
}
