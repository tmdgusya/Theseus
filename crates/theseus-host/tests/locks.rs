//! No call of a script opens the ledger's own files, whatever leads there. The locks SQLite holds
//! belong to the process: closing any other handle on such a file drops them all. The next process
//! that looks into the ledger then takes itself for the only one, and takes away the log that this
//! one goes on writing to.
#![cfg(unix)]

use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use theseus_host::ledger::{Ledger, Origin};
use theseus_host::shield::Shield;
use theseus_host::{Completion, Engine, Launch, RunOutcome};

/// Not a test of its own: the other process, as `theseus why` would be one. It looks into the
/// ledger, says how many executions it has, and is gone.
#[test]
fn another_process_looks() {
    let Some(db) = std::env::var_os("LOOK_INTO") else {
        return;
    };
    let conn = rusqlite::Connection::open(db).unwrap();
    let count = "SELECT count(*) FROM executions";
    let n: i64 = conn.query_row(count, [], |r| r.get(0)).unwrap();
    let check = "PRAGMA integrity_check";
    let sound: String = conn.query_row(check, [], |r| r.get(0)).unwrap();
    println!("has {n} {sound}.");
}

fn look(db: &Path) -> String {
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["another_process_looks", "--exact", "--nocapture"])
        .env("LOOK_INTO", db)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    let has = said.split_once("has ").and_then(|(_, s)| s.split_once('.'));
    has.map_or(said.clone(), |(n, _)| n.to_owned())
}

fn launch(code: String) -> Launch {
    Launch {
        code,
        origin: Origin::Waking,
        role: "crew".into(),
        model: None,
        run_id: None,
    }
}

/// Runs `code` where `rules`, if any, is a link to the ledger, with the shield on or off. `DIR` is
/// the folder. What the script was told, and what another process sees afterwards of the two
/// executions there are.
fn after(code: &str, rules: Option<&str>, shield: bool) -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    let at = |p: &str| dir.path().join(p);
    std::env::set_current_dir(dir.path()).unwrap();
    for folder in [".theseus", "a", "a/.git/info"] {
        std::fs::create_dir_all(at(folder)).unwrap();
    }
    let db = at(".theseus/l.db");
    let mut engine = Engine::new(Ledger::open(&db).unwrap());
    engine.keep_behind(Shield::with_settings(shield, vec![at("config")]));
    symlink(&db, at("link")).unwrap();
    symlink(at(".theseus"), at("folder")).unwrap();
    std::fs::hard_link(&db, at("a/hard")).unwrap();
    if let Some(rules) = rules {
        symlink(&db, at(rules)).unwrap();
    }

    let code = code.replace("DIR", &dir.path().display().to_string());
    let script = format!("try {{ {code} }} catch (e) {{ return e.message }}; return ''");
    let id = engine.start(launch(script)).unwrap();
    let said = match engine.run(id).unwrap() {
        RunOutcome::Done {
            completion: Completion::Return(said),
            ..
        } => said.as_str().unwrap().to_owned(),
        other => panic!("{code}: {other:?}"),
    };
    look(&db);
    engine.start(launch("return 2".into())).unwrap();
    (said, look(&db))
}

#[test]
fn no_call_costs_the_ledger_its_locks() {
    let mut harmed = Vec::new();
    for shield in [false, true] {
        harmed.extend(harm(shield));
    }
    assert!(harmed.is_empty(), "{}", harmed.join("\n"));
}

fn harm(shield: bool) -> Vec<String> {
    let mut harmed = Vec::new();
    for way in [
        "DIR/.theseus/l.db",
        "DIR/.theseus/l.db-wal",
        "DIR/.theseus/l.db-shm",
        ".theseus/l.db",
        "DIR/a/../.theseus/l.db",
        "DIR/link",
        "DIR/a/hard",
        "DIR/folder/l.db-shm",
    ] {
        for code in [
            format!("await fs.read('{way}')"),
            format!("await fs.edit('{way}', [{{ old: 'x', new: 'y' }}])"),
            format!("await fs.write('{way}', 'x')"),
        ] {
            let (said, seen) = after(&code, None, shield);
            if seen != "2 ok" {
                harmed.push(format!("{code}: another process sees {seen}"));
            }
            let refused =
                said.contains("theseus --db") || shield && said.contains("the shield keeps");
            if !refused {
                harmed.push(format!("{code}: said {said:?}"));
            }
        }
    }
    // a way that leads through the ledger as if it were a folder
    let (said, seen) = after("await fs.write('.theseus/l.db/x', 'x')", None, shield);
    if said.is_empty() || seen != "2 ok" {
        harmed.push(format!("through the ledger: {said}, {seen}"));
    }
    // files nobody names: what git is told to leave out, read for a list and for a command's look
    for rules in [
        ".gitignore",
        ".ignore",
        "a/.gitignore",
        "a/.ignore",
        "a/.git/info/exclude",
    ] {
        for code in ["await fs.list('a/*')", "await sh('touch a/new')"] {
            let (said, seen) = after(code, Some(rules), shield);
            if (said.as_str(), seen.as_str()) != ("", "2 ok") {
                harmed.push(format!("{code} with {rules}: {said}, {seen}"));
            }
        }
    }
    harmed
}
