//! Work goes on in the folder it began in, wherever `theseus resume` is said from, and nowhere
//! else.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::json;

fn theseus(at: &Path, cwd: &str, args: &[&str], crash: Option<&str>) -> Output {
    let ledger = at.join("ledger.db");
    let world = at.join("world");
    let mut cmd = Command::new("prlimit");
    cmd.args(["--core=0", "--", env!("CARGO_BIN_EXE_theseus")])
        .args(args)
        .arg("--db")
        .arg(ledger)
        .arg("--world")
        .arg(world)
        .current_dir(at.join(cwd))
        .env("HOME", at.join("home"))
        .env_remove("THESEUS_HOME")
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("THESEUS_UNDER")
        .env_remove("THESEUS_CRASH_AT");
    if let Some(at) = crash {
        cmd.env("THESEUS_CRASH_AT", at);
    }
    cmd.output().unwrap()
}

#[test]
fn cut_off_work_goes_on_where_it_began_or_not_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().canonicalize().unwrap();
    for folder in ["home", "first", "second", "world"] {
        std::fs::create_dir(d.join(folder)).unwrap();
    }
    std::fs::write(
        d.join("world/world.md"),
        "---\ntype: World\ntitle: Notes\nstatus: stable\ntheseus:\n  vision: Keep the notes tidy.\n---\n\n# Notes\n",
    )
    .unwrap();
    let script = "await fs.write('one.txt', '1');\nawait sh('touch two.txt');\nreport({ status: 'done', summary: 'written' });";
    let turns = d.join("crew.json");
    std::fs::write(&turns, json!([{ "run": [script] }]).to_string()).unwrap();
    let model = format!("mock:{}", turns.display());
    let run = [
        "run",
        "Write the notes",
        "--serves",
        "world.md",
        "--model",
        &model,
    ];
    let cut = theseus(&d, "first", &run, Some("1:after-outcome"));
    assert!(!cut.status.success());
    assert!(d.join("first/one.txt").exists() && !d.join("first/two.txt").exists());

    // the folder is not there: nothing runs, and it says which folder that was
    std::fs::rename(d.join("first"), d.join("away")).unwrap();
    let out = theseus(&d, "second", &["resume"], None);
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let folder = d.join("first").display().to_string();
    assert!(
        said.contains(&folder) && said.contains("not there any more"),
        "{said}"
    );
    assert!(!out.status.success(), "{said}");

    std::fs::rename(d.join("away"), d.join("first")).unwrap();
    let out = theseus(&d, "second", &["resume"], None);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(d.join("first/two.txt").exists(), "{err}");
    assert_eq!(std::fs::read_dir(d.join("second")).unwrap().count(), 0);
}
