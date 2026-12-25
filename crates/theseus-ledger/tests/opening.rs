//! Opening the ledger against `spec/Opening.tla`: the protocol reaches what TLC reaches, state
//! for state and labelled edge for edge, and the file behaves as the spec says it does.

use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use theseus_ledger::{
    Budgets, Error, Ledger, PATIENCE, Saw, Step, bring_up, bring_up_tables, connect,
};

/// What `tlc2.TLC -dump dot,actionlabels` reports for Opening.cfg: distinct states, and distinct
/// edges by action name.
const TLC_STATES: usize = 35_919;
const TLC_EDGES: usize = 131_194;

const MAX_CRASHES: u8 = 1;
const LAYERS: usize = 3;
/// What `old`, `new` and `other` of Opening.cfg want: schema, tables, budgets.
const WANT: [[u8; LAYERS]; 3] = [[1, 1, 1], [2, 1, 1], [2, 1, 2]];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Lock {
    Nobody,
    Writer,
    Held(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Pc {
    Idle,
    At(Step),
    Open,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Proc {
    pc: Pc,
    layer: usize,
    cause: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Sea {
    file: [u8; LAYERS],
    lock: Lock,
    procs: [Proc; 3],
    crashes: u8,
}

const IDLE: Proc = Proc {
    pc: Pc::Idle,
    layer: 0,
    cause: false,
};

fn saw(s: &Sea, p: usize) -> Saw {
    let layer = s.procs[p].layer;
    match s.file[layer].cmp(&WANT[p][layer]) {
        std::cmp::Ordering::Equal => Saw::Settled,
        std::cmp::Ordering::Greater if layer == 0 => Saw::Ahead,
        _ => Saw::Behind,
    }
}

/// `p` goes where the protocol says; past a layer it looks at the next one, or is done.
fn go(s: &mut Sea, p: usize, to: Step) {
    let proc = &mut s.procs[p];
    proc.pc = match to {
        Step::Passed if proc.layer + 1 == LAYERS => Pc::Open,
        Step::Passed => {
            proc.layer += 1;
            Pc::At(Step::Looking)
        }
        to => Pc::At(to),
    };
}

fn steps(s: &Sea) -> Vec<(&'static str, Sea)> {
    let mut out = Vec::new();
    let mut step = |name, change: &dyn Fn(&mut Sea)| {
        let mut to = *s;
        change(&mut to);
        out.push((name, to));
    };
    match s.lock {
        Lock::Nobody => step("WriterTakes", &|s| s.lock = Lock::Writer),
        Lock::Writer => step("WriterCommits", &|s| s.lock = Lock::Nobody),
        Lock::Held(_) => {}
    }
    for p in 0..s.procs.len() {
        match s.procs[p].pc {
            Pc::Idle => step("Start", &|s| go(s, p, Step::Looking)),
            Pc::At(Step::Looking) => step("Look", &|s| {
                let saw = saw(s, p);
                s.procs[p].cause |= saw == Saw::Behind;
                go(s, p, Step::look(saw));
            }),
            Pc::At(Step::Waiting) if s.lock == Lock::Nobody => step("Acquire", &|s| {
                s.lock = Lock::Held(p);
                go(s, p, Step::Holding);
            }),
            Pc::At(Step::Waiting) => step("GiveUp", &|s| go(s, p, Step::GaveUp)),
            Pc::At(Step::Holding) => step("LookAgain", &|s| {
                let to = Step::look_again(saw(s, p));
                if to != Step::Written {
                    s.lock = Lock::Nobody;
                }
                go(s, p, to);
            }),
            Pc::At(Step::Written) => step("Commit", &|s| {
                let layer = s.procs[p].layer;
                s.file[layer] = WANT[p][layer];
                if layer == 0 {
                    s.file[1] = 0;
                }
                s.lock = Lock::Nobody;
                go(s, p, Step::Passed);
            }),
            _ => {}
        }
        let active = matches!(
            s.procs[p].pc,
            Pc::At(Step::Looking | Step::Waiting | Step::Holding | Step::Written)
        );
        if active && s.crashes < MAX_CRASHES {
            step("Crash", &|s| {
                s.crashes += 1;
                if s.lock == Lock::Held(p) {
                    s.lock = Lock::Nobody;
                }
                s.procs[p] = IDLE;
            });
        }
    }
    out
}

#[test]
fn the_protocol_reaches_exactly_what_tlc_reaches() {
    let mut seen = HashSet::new();
    let mut queue = VecDeque::new();
    for schema in 0..=2 {
        for tables in 0..=1 {
            for budgets in 0..=2 {
                if schema == 0 && (tables, budgets) != (0, 0) {
                    continue;
                }
                let s = Sea {
                    file: [schema, tables, budgets],
                    lock: Lock::Nobody,
                    procs: [IDLE; 3],
                    crashes: 0,
                };
                seen.insert(s);
                queue.push_back(s);
            }
        }
    }
    let mut edges = 0;
    while let Some(s) = queue.pop_front() {
        for p in s.procs {
            let waits = matches!(
                p.pc,
                Pc::At(Step::Waiting | Step::Holding | Step::Written | Step::GaveUp)
            );
            assert!(!waits || p.cause, "WaitsForCause: {s:?}");
        }
        let mut from_here = HashSet::new();
        for (name, to) in steps(&s) {
            if from_here.insert((name, to)) {
                edges += 1;
            }
            if seen.insert(to) {
                queue.push_back(to);
            }
        }
    }
    assert_eq!((seen.len(), edges), (TLC_STATES, TLC_EDGES));
}

// ── the file ────────────────────────────────────────────────────────────────────────────────

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS crate_rows (id INTEGER PRIMARY KEY AUTOINCREMENT, of INTEGER REFERENCES tasks (id));
CREATE INDEX IF NOT EXISTS crate_rows_of ON crate_rows (of);
CREATE TRIGGER IF NOT EXISTS crate_rows_kept BEFORE DELETE ON crate_rows
BEGIN SELECT RAISE(ABORT, 'crate_rows: append-only'); END;
DROP TRIGGER IF EXISTS crate_rows_real;
CREATE TRIGGER crate_rows_real BEFORE INSERT ON crate_rows
WHEN NEW.of < 0 BEGIN SELECT RAISE(ABORT, 'crate_rows: real'); END;
";

/// Another process at a commit that does not end.
fn writer(db: &Path) -> Connection {
    let conn = Connection::open(db).unwrap();
    conn.execute_batch("BEGIN IMMEDIATE; CREATE TABLE half_done (x);")
        .unwrap();
    conn
}

fn version(db: &Path) -> i64 {
    let conn = Connection::open(db).unwrap();
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

fn latest() -> i64 {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.db");
    Ledger::open(&db).unwrap();
    version(&db)
}

/// WaitsForCause. This is `theseus: ledger: database is locked` on a disk that many builds share.
#[test]
fn a_ledger_that_is_up_to_date_opens_while_another_process_writes() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.db");
    let budgets = Budgets::default();
    let l = Ledger::open(&db).unwrap();
    l.set_budgets(&budgets, "test").unwrap();
    bring_up_tables(&connect(&db).unwrap(), TABLES).unwrap();
    drop(l);

    let _writer = writer(&db);
    let began = Instant::now();
    let l = Ledger::open(&db).unwrap();
    assert!(!l.set_budgets(&budgets, "test").unwrap());
    bring_up_tables(&connect(&db).unwrap(), TABLES).unwrap();
    let took = began.elapsed();
    assert!(took < PATIENCE / 2, "it waited for the writer: {took:?}");
}

/// GiveUp: whoever has something to write and cannot says so, and changes nothing.
#[test]
fn work_that_waits_in_vain_says_who_has_the_ledger_open() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.db");
    Ledger::open(&db).unwrap();
    let conn = connect(&db).unwrap();
    conn.busy_timeout(Duration::from_millis(50)).unwrap();
    let held = writer(&db);
    let add = || {
        bring_up(
            &conn,
            |_| Ok(Saw::Behind),
            |tx| Ok(tx.execute_batch("CREATE TABLE mine (x)")?),
        )
    };
    let e = add().unwrap_err();
    assert!(matches!(e, Error::Busy(None)), "{e}");
    assert!(e.to_string().contains("try again in a moment"), "{e}");

    let keeper = dir.path().join("ledger.db.keeper");
    std::fs::write(&keeper, "theseus tui (pid 7)").unwrap();
    let file = std::fs::File::open(&keeper).unwrap();
    file.lock().unwrap();
    let e = add().unwrap_err().to_string();
    assert!(e.contains("theseus tui (pid 7) has it open"), "{e}");

    // `theseus tui` keeps the ship before it opens the ledger: it is not told of itself
    let me = format!("theseus tui (pid {})", std::process::id());
    std::fs::write(&keeper, me).unwrap();
    assert!(matches!(add().unwrap_err(), Error::Busy(None)));

    held.execute_batch("ROLLBACK").unwrap();
    assert_eq!(add().unwrap(), Saw::Behind, "the writer let go");
}

/// NeverTwice, SchemaOnlyGrows: under the lock it looks again.
#[test]
fn work_done_meanwhile_is_not_done_again() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.db");
    Ledger::open(&db).unwrap();
    let conn = connect(&db).unwrap();
    for meanwhile in [Saw::Settled, Saw::Ahead] {
        let looks = std::cell::Cell::new(0);
        let look = |_: &Connection| {
            looks.set(looks.get() + 1);
            Ok(if looks.get() == 1 {
                Saw::Behind
            } else {
                meanwhile
            })
        };
        let saw = bring_up(&conn, look, |_| panic!("written over")).unwrap();
        assert_eq!((saw, looks.get()), (meanwhile, 2));
        assert!(conn.is_autocommit(), "the lock is let go");
    }
}

#[test]
fn a_trigger_that_is_made_anew_is_put_right_and_the_rest_is_left() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.db");
    Ledger::open(&db).unwrap();
    let conn = connect(&db).unwrap();
    bring_up_tables(&conn, TABLES).unwrap();
    let real = "SELECT sql FROM sqlite_master WHERE name = 'crate_rows_real'";
    let sql = || conn.query_row(real, [], |r| r.get::<_, String>(0)).unwrap();
    let made = sql();
    conn.execute_batch(
        "DROP TRIGGER crate_rows_real;
         CREATE TRIGGER crate_rows_real BEFORE INSERT ON crate_rows
         WHEN NEW.of < 9 BEGIN SELECT RAISE(ABORT, 'an older build'); END;",
    )
    .unwrap();
    assert_ne!(sql(), made);
    bring_up_tables(&conn, TABLES).unwrap();
    assert_eq!(sql(), made);
    conn.execute_batch("DROP INDEX crate_rows_of").unwrap();
    bring_up_tables(&conn, TABLES).unwrap();
    conn.execute_batch("DROP INDEX crate_rows_of").unwrap();
}

/// Many at once on a ledger that is not there yet: turning WAL on, then every migration once.
#[test]
fn many_processes_create_one_ledger() {
    for _ in 0..5 {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.db");
        let start = Arc::new(Barrier::new(8));
        let opening: Vec<_> = (0..8)
            .map(|_| {
                let (db, start) = (db.clone(), start.clone());
                thread::spawn(move || {
                    start.wait();
                    Ledger::open(&db).map(drop).map_err(|e| e.to_string())
                })
            })
            .collect();
        for one in opening {
            one.join().unwrap().unwrap();
        }
        let conn = Connection::open(&db).unwrap();
        let mode: String = conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }
}

/// Not a test of its own: the process that [`a_process_killed_while_it_opens_leaves_no_half`]
/// kills.
#[test]
#[ignore = "run by another test"]
fn open_once() {
    if let Some(db) = std::env::var_os("OPENING_DB") {
        Ledger::open(Path::new(&db)).unwrap();
    }
}

/// Crash: what was not committed never was, and the next one opens it.
#[test]
fn a_process_killed_while_it_opens_leaves_no_half() {
    let latest = latest();
    for after in 0..12 {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.db");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "open_once", "--ignored"])
            .env("OPENING_DB", &db)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // killed at a different moment of its work each time, from the file's first byte on
        let until = Instant::now() + Duration::from_secs(20);
        while !db.exists() && Instant::now() < until {
            thread::yield_now();
        }
        thread::sleep(Duration::from_millis(after));
        let _ = child.kill();
        child.wait().unwrap();
        let left = version(&db);
        assert!(left == 0 || left == latest, "half migrated: {left}");
        Ledger::open(&db).unwrap();
        assert_eq!(version(&db), latest);
    }
}
