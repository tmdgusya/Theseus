//! Work behind the shield that a limit cuts off and that goes on later, while the user turns the
//! shield off and on. Its crew reads the talk behind the work whichever it is, and the record says
//! of each command how it ran.
#![cfg(target_os = "linux")]

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use theseus_crew::Setup;
use theseus_crew::talk::{self, Talker};
use theseus_host::ledger::*;
use theseus_host::shield::{Shield, State};

const TASTE: &str = "Both lines should read apart in print";

fn turn(config: &Path, on: bool) {
    std::fs::write(config, format!("[crew]\nshield = {on}\n")).unwrap();
}

fn step(code: &str) -> Value {
    json!({ "text": "I take a step.", "run": [code] })
}

/// What the scripts of a Task's crew returned, in order: whether it could read the talk, where it
/// did, and whether it could write beside the ledger.
fn returned(l: &Ledger, task: TaskId) -> Vec<Value> {
    let runs = l.runs_of(task).unwrap();
    let calls = runs.iter().flat_map(|r| l.calls_of(r.id).unwrap());
    let outcome = |e: ExecutionId| l.execution(e).unwrap().outcome.unwrap();
    calls
        .map(|e| outcome(e).pointer("/completion/return").cloned())
        .map(Option::unwrap_or_default)
        .collect()
}

#[tokio::test]
async fn work_that_goes_on_after_a_limit_says_truly_which_commands_were_shielded() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().canonicalize().unwrap();
    let write = |name: &str, text: &str| {
        let path = d.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let config = d.join("config.toml");
    turn(&config, true);
    let shield = Shield::ours();
    shield.follow(&config).unwrap();
    if !matches!(shield.settle(), State::Up) {
        let state = shield.state();
        let needed = std::env::var_os("THESEUS_NEEDS_SHIELD").is_some();
        assert!(!needed, "the shield must be had here: {state:?}");
        eprintln!("skipped: the shield cannot be had here: {state:?}");
        return;
    }

    let mark = format!(
        "(await sh(`touch '{}/.theseus/mark'`)).code === 0",
        d.display()
    );
    let talk = format!("(await thread.talk()).entries[0].theseus.includes('{TASTE}')");
    // the user turns it on again while the second run is under way
    let on = format!(
        "printf '[crew]\\nshield = true\\n' > '{}'",
        config.display()
    );
    let before = json!([
        step(&format!("return [{talk}, {mark}];")),
        step(&format!("return [{mark}];")),
    ]);
    let after = json!([
        step(&format!("return [{talk}, {mark}];")),
        step(&format!(
            "await sh({}); return [{talk}, {mark}];",
            json!(on)
        )),
    ]);
    let voice = json!([
        step("return await thread.propose({ title: 'Draw the tides', role: 'scout' });"),
        { "text": format!("{TASTE}. Pick it and a scout draws them.") },
    ]);
    write("mocks/scout.json", &before.to_string());
    write("mocks/voice.json", &voice.to_string());
    let role = |model: &str, more: &str| {
        let file = d.join(format!("mocks/{model}.json"));
        format!(
            "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:{}\n    fallback: []\n{more}---\n",
            file.display()
        )
    };
    write("world/crew/theseus.md", &role("voice", ""));
    write(
        "world/crew/scout.md",
        &role("scout", "    grant: [sh]\n    turns: 2\n"),
    );
    write(
        "world/world.md",
        "---\ntype: World\ntitle: Tides\nstatus: stable\ntheseus:\n  vision: Show the tides.\n---\n\n# Tides\n",
    );
    std::fs::create_dir(d.join(".theseus")).unwrap();
    let world = d.join("world");
    let setup = Setup {
        db: d.join(".theseus/ledger.sqlite"),
        catalog: None,
        max_turns: None,
        planks: PlankSet::default(),
        observer: Arc::new(|_| {}),
        harbor: None,
        standing: None,
        reach: None,
        cancel: Default::default(),
        fleet: Default::default(),
        speaks: Default::default(),
    };

    let l = Ledger::open(&setup.db).unwrap();
    let conversation = talk::conversation(&setup, &world).unwrap();
    l.say(conversation, "Draw the tides for me", None).unwrap();
    let talker = Talker::take(&setup).unwrap().of("bridge");
    let next = talker.next(&setup, &world, conversation, None).await;
    next.unwrap().expect("a message waits");
    let first = l.tasks(TaskStatus::Proposed).unwrap()[0].id;
    talk::start_offer(&setup, &world, first, None).unwrap();
    talk::sail_offer(&setup, &world, first, None).await.unwrap();
    assert!(l.cut_short(first).unwrap().is_some(), "its turns ran out");
    assert_eq!(returned(&l, first), [json!([true, false]), json!([false])]);
    let told = |of| l.shields_of(of).unwrap().told(theseus_lang::Lang::En);
    let whole = Some("up for all 2 commands".to_owned());
    assert_eq!(told(SpendOf::Task(first)), whole);

    turn(&config, false);
    write("mocks/scout.json", &after.to_string());
    let again = talk::try_again(&setup, &world, first, None, false).unwrap();
    talk::sail_offer(&setup, &world, again, None).await.unwrap();
    let run = l.runs_of(again).unwrap()[0].id;
    let from = l.session(run).unwrap();
    assert!(from.iter().any(|e| e.run != run), "it goes on from there");
    assert_eq!(
        returned(&l, again),
        [json!([true, true]), json!([true, false])]
    );
    assert_eq!(
        told(SpendOf::Run(run)).as_deref(),
        Some("up for 1 of 3 commands, off for 2")
    );
    assert_eq!(told(SpendOf::Task(again)), told(SpendOf::Run(run)));
    assert_eq!(told(SpendOf::Task(first)), whole, "nothing of it changed");
}
