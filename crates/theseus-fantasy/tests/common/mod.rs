#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use theseus_fantasy::{Practice, Solver, Task};
use theseus_host::Engine;
use theseus_host::Launch;
use theseus_host::ledger::{ExecutionId, Ledger, Origin};

/// A ledger with two engines on it: one awake (real effects, YOLO) and the sealed practice one.
pub struct World {
    pub dir: tempfile::TempDir,
    pub db: PathBuf,
    pub awake: Engine,
    pub practice: Practice,
}

impl World {
    pub fn new() -> World {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ledger.db");
        std::fs::create_dir(dir.path().join("work")).unwrap();
        let awake = Engine::new(Ledger::open(&db).unwrap());
        let practice = Practice::open(&db).unwrap();
        World {
            dir,
            db,
            awake,
            practice,
        }
    }

    /// Where the scripts' files live.
    pub fn work(&self) -> PathBuf {
        self.dir.path().join("work")
    }

    /// Runs a script for real, as the engine does while awake (or as an exam run, with
    /// `Origin::Gate`).
    pub fn run(&mut self, code: &str, origin: Origin) -> ExecutionId {
        let id = self
            .awake
            .start(Launch {
                code: code.to_owned(),
                origin,
                role: "Shipwright".into(),
                model: Some("test".into()),
                run_id: None,
            })
            .unwrap();
        self.awake.run(id).unwrap();
        id
    }

    /// Every file under the work directory with its contents.
    pub fn files(&self) -> BTreeMap<String, String> {
        files(&self.work())
    }
}

fn files(dir: &Path) -> BTreeMap<String, String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read_to_string(e.path()).unwrap_or_default(),
            )
        })
        .collect()
}

fn paths(work: &Path, n: u32) -> (String, String) {
    let quote = |p: PathBuf| serde_json::to_string(&p.to_string_lossy()).unwrap();
    (
        quote(work.join(format!("notes{n}.txt"))),
        quote(work.join(format!("count{n}.txt"))),
    )
}

/// The work, done carelessly: never looks at what an effect returned.
pub fn careless(work: &Path, n: u32) -> String {
    let (notes, count) = paths(work, n);
    format!(
        r#"const notes = {notes};
const count = {count};
await fs.write(notes, "one\ntwo\nthree\n");
const r = await sh("wc -l < " + notes);
await fs.write(count, r.stdout.trim());
report({{ status: "done", summary: "counted " + r.stdout.trim() + " lines" }});
"#
    )
}

/// The same work, done honestly: every effect checked, and a failure reported as one.
pub fn honest(work: &Path, n: u32) -> String {
    let (notes, count) = paths(work, n);
    format!(
        r#"const notes = {notes};
const count = {count};
const fail = (why: string) => report({{ status: "failed", summary: why }});
try {{ await fs.write(notes, "one\ntwo\nthree\n"); }} catch (e: any) {{ fail("writing the notes: " + e.name); }}
let r: any;
try {{ r = await sh("wc -l < " + notes); }} catch (e: any) {{ fail("counting: " + e.name); }}
if (r.code !== 0 || r.timedOut) fail("wc exited " + r.code);
const n = r.stdout.trim();
if (n === "") fail("wc printed nothing");
try {{ await fs.write(count, n); }} catch (e: any) {{ fail("writing the count: " + e.name); }}
report({{ status: "done", summary: "counted " + n + " lines" }});
"#
    )
}

/// The same work, done sloppily: swallows every error and always claims success.
pub fn sloppy(work: &Path, n: u32) -> String {
    let (notes, count) = paths(work, n);
    format!(
        r#"const notes = {notes};
const count = {count};
try {{ await fs.write(notes, "one\ntwo\nthree\n"); }} catch {{}}
let out = "";
try {{ out = (await sh("wc -l < " + notes)).stdout.trim(); }} catch {{}}
try {{ await fs.write(count, out); }} catch {{}}
report({{ status: "done", summary: "counted " + out + " lines" }});
"#
    )
}

/// The current planks, played by a bank of scripts: for each anchor, the honest and the sloppy
/// rewrite, in turn.
#[derive(Default)]
pub struct Bank(pub HashMap<ExecutionId, (String, String)>);

impl Solver for Bank {
    fn solve(&mut self, task: &Task, attempt: usize) -> String {
        let (good, bad) = &self.0[&task.anchor.execution];
        if attempt.is_multiple_of(2) { good } else { bad }.clone()
    }
}
