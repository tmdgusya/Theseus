//! `theseus` on a ledger that another process is writing and does not finish (`spec/Opening.tla`,
//! WaitsForCause): with nothing of its own to write, it starts at once.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use rusqlite::Connection;

fn resume(dir: &Path) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_theseus"))
        .args(["--db", "ledger.db", "resume"])
        .current_dir(dir)
        .env("THESEUS_HOME", dir.join("home"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), said)
}

fn stores(db: &Path) {
    theseus_dream::Store::open(db).unwrap();
    theseus_genesis::Store::open(db).unwrap();
    theseus_fantasy::Store::open(db).unwrap();
    theseus_improve::Store::open(db).unwrap();
}

#[test]
fn theseus_starts_while_another_process_is_writing() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().canonicalize().unwrap();
    let db = d.join("ledger.db");
    std::fs::create_dir_all(d.join("world")).unwrap();
    std::fs::write(
        d.join("world/world.md"),
        "---\ntype: World\ntitle: W\n---\n",
    )
    .unwrap();
    let (ok, said) = resume(&d);
    assert!(ok, "{said}");
    stores(&db);

    let writer = Connection::open(&db).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let began = Instant::now();
    let (ok, said) = resume(&d);
    assert!(ok, "{said}");
    stores(&db);
    let took = began.elapsed();
    assert!(took < Duration::from_secs(15), "it waited: {took:?}");
}
