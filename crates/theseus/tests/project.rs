//! The real binary, started inside a project: it finds the ship from any folder of it, works from
//! its top, takes the user's defaults, and writes nothing by looking.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::json;

const WORLD: &str = "---\ntype: World\ntitle: Shop\nstatus: stable\ntheseus:\n  vision: Sell pears.\n---\n\n# Shop\n";

/// A home directory with a git project `shop` in it.
struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Home {
        let home = Home(tempfile::tempdir().unwrap());
        std::fs::create_dir_all(home.at("shop/src/pay")).unwrap();
        let init = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(home.at("shop"))
            .status();
        assert!(init.unwrap().success());
        home
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.0.path().join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        std::fs::create_dir_all(self.at(rel).parent().unwrap()).unwrap();
        std::fs::write(self.at(rel), text).unwrap();
    }

    fn theseus(&self, cwd: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_theseus"))
            .env_remove("THESEUS_UNDER")
            .args(args)
            .current_dir(self.at(cwd))
            .env("HOME", self.0.path())
            .env_remove("THESEUS_HOME")
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_CONFIG_HOME")
            .output()
            .unwrap()
    }

    fn ok(&self, cwd: &str, args: &[&str]) -> String {
        let out = self.theseus(cwd, args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "theseus {args:?}: {err}");
        String::from_utf8(out.stdout).unwrap()
    }
}

fn names(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).unwrap();
    let mut names: Vec<String> = entries
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn looking_at_a_project_writes_nothing() {
    let home = Home::new();
    for args in [
        &["budget"][..],
        &["log"],
        &["petitions"],
        &["resume"],
        &["dispatch"],
        &["dream", "status"],
    ] {
        let said = home.ok("shop/src", args);
        assert_eq!(said, "nothing has been started in shop yet\n", "{args:?}");
    }
    home.ok("shop/src", &["crew"]);
    for args in [
        &["run", "Sell"][..],
        &["why", "exec/1"],
        &["answer", "1", "yes"],
    ] {
        let out = home.theseus("shop/src", args);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            !out.status.success() && err.contains("nothing has been started in shop"),
            "{args:?}: {err}"
        );
    }
    // talk needs no goal, but a model
    let out = home.theseus("shop/src", &["say", "Hello"]);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        !out.status.success() && err.contains("no model is connected"),
        "{err}"
    );
    assert_eq!(names(&home.at("shop")), [".git", "src"]);
    assert_eq!(names(&home.at("shop/src")), ["pay"]);
    assert_eq!(names(home.0.path()), ["shop"]);
}

/// Said from a script, before there is a goal: answered, kept in `.theseus/`, and nothing else.
#[test]
fn talk_without_a_world_is_answered_and_kept_out_of_git() {
    let home = Home::new();
    home.write(
        "shop/turns.json",
        &json!([{ "text": "It sells." }]).to_string(),
    );
    let said = home.ok(
        "shop",
        &["say", "What is it?", "--model", "mock:turns.json"],
    );
    assert!(said.contains("It sells."), "{said}");
    assert_eq!(
        names(&home.at("shop")),
        [".git", ".theseus", "src", "turns.json"]
    );
    let ignore = std::fs::read_to_string(home.at("shop/.theseus/.gitignore")).unwrap();
    assert_eq!(ignore.trim(), "*");
    // it is counted like every other call
    assert!(home.ok("shop", &["budget"]).contains("1 request"));
}

#[test]
fn a_run_from_any_folder_works_from_the_top_under_the_user_s_defaults() {
    let home = Home::new();
    home.write("shop/world/world.md", WORLD);
    home.write("shop/top.txt", "the top");
    home.write(
        "shop/src/pay/turns.json",
        &json!([{ "run": ["const t = await fs.read('top.txt');\nreport({ status: 'done', summary: String(typeof t === 'string' ? t : JSON.stringify(t)) });"] }]).to_string(),
    );
    home.write(
        ".config/theseus/config.toml",
        "[budget]\ndaily = { tokens = 123456 }\n",
    );
    // a folder the user made for the configuration is ignored too
    home.write("shop/.theseus/config.toml", "");
    // a mock and an event file named from where the user stands
    let said = home.ok(
        "shop/src/pay",
        &[
            "run",
            "Look",
            "--model",
            "mock:turns.json",
            "--events",
            "events.jsonl",
        ],
    );
    assert!(said.contains("the top"), "{said}");
    assert_eq!(
        names(&home.at("shop/src/pay")),
        ["events.jsonl", "turns.json"]
    );
    assert_eq!(
        std::fs::read_to_string(home.at("shop/.theseus/.gitignore")).unwrap(),
        "*\n"
    );
    let budget = home.ok("shop/src", &["budget"]);
    assert!(
        budget.contains("123456") || budget.contains("123,456") || budget.contains("123k"),
        "{budget}"
    );

    home.write(
        "shop/.theseus/config.toml",
        "[budget]\ndaily = { tokens = 777 }\n",
    );
    let budget = home.ok("shop", &["budget"]);
    assert!(budget.contains("777"), "{budget}");
}

#[test]
fn the_home_directory_keeps_the_user_s_own_world() {
    let home = Home::new();
    home.ok("", &["petitions"]);
    assert!(home.at(".local/share/theseus/world/world.md").is_file());
    let ledger = home.at(".local/share/theseus/ledger.sqlite");
    assert!(!ledger.exists(), "looking makes none");
    home.write("one.js", "return 1;");
    home.ok("", &["exec", "one.js"]);
    assert!(ledger.is_file());
    assert!(!home.at(".theseus").exists() && !home.at("world").exists());
}

/// `world/` is a name a project may have used long before Theseus came. What the folder is, its
/// page, the ledger and git say; that Theseus was spoken to there says nothing.
#[test]
fn a_folder_that_is_only_named_world_stays_the_project_s_own() {
    let home = Home::new();
    let turns = json!([{ "text": "One." }, { "text": "Two." }, { "text": "Three." }]);
    home.write("turns.json", &turns.to_string());
    let mock = format!("mock:{}", home.at("turns.json").display());
    let say = |at: &str| home.ok(at, &["say", "What is it?", "--model", &mock]);
    let worlds = |at: &str| {
        let db = home.at(at).join(".theseus/ledger.sqlite");
        let l = theseus_host::ledger::Ledger::open(&db).unwrap();
        let talk = l.conversation().unwrap().unwrap();
        let runs = l.runs_of(talk).unwrap().into_iter();
        let names = runs.map(|r| {
            let world = PathBuf::from(r.world.unwrap());
            world.file_name().unwrap().to_str().unwrap().to_owned()
        });
        names.collect::<Vec<_>>()
    };

    // a game's own page is not our World, however often we talk
    let page = "---\ntitle: The realm\n---\n# The realm of Zed\n";
    home.write("shop/world/world.md", page);
    say("shop");
    say("shop");
    assert_eq!(worlds("shop"), ["theseus-world", "theseus-world"]);
    assert!(!home.at("shop/theseus-world").exists());

    // a World that is there without a ledger opens, and is still ours once its page is broken
    home.write("farm/world/world.md", WORLD);
    say("farm");
    home.write("farm/world/world.md", "broken");
    say("farm");
    std::fs::remove_file(home.at("farm/world/world.md")).unwrap();
    home.write("farm/world/map.txt", "x");
    let out = home.theseus("farm", &["say", "And now?", "--model", &mock]);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(err.contains("gone from world"), "{err}");
    assert!(
        worlds("farm").iter().all(|w| w == "world"),
        "{:?}",
        worlds("farm")
    );
}
