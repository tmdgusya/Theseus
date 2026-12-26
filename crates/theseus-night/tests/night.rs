//! One night end to end, on a real ledger file, a real World directory and a temporary git
//! repository holding the exam set: waking builds that keep failing for real, a sleep, and what
//! the night made of them, down to the next waking execution and `theseus why` of the plank.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use theseus_ai::{
    Api, ApiId, CancellationToken, Client, Context, EventStream, MockApi, MockTurn, Model, Options,
    ProviderId, Usage,
};
use theseus_dream::spec::{Action, Phase};
use theseus_dream::{Cx, DreamConfig, DreamKeeper, DreamRecord, KeeperHandle, Mind, Stepped};
use theseus_fantasy::{Material, Practice, Verdict};
use theseus_host::{Completion, Engine, Launch, ReportStatus, RunOutcome};
use theseus_improve::{
    AuditorVerdict, Command, ExamSet, GateKind, Gates, Improvement, Layer, Repo, ScriptExaminee,
    Shipyard, Stage, Store,
};
use theseus_ledger::{
    ExecutionId, Ledger, LogEntry, NewRun, NewTask, Origin, PlankSet, Ref, RunId, SpendOf,
    TaskStatus,
};
use theseus_night::{
    AuditFuture, Auditor, RoleAuditor, Shipwright, install, lineage, planks, rigging,
};

const GOAL: &str = "goals/voyage.md";
const LINE: &str = "theseus/hull";
const PLANK: &str = "procedure/honestSh";

/// The waking build: `sh` fails for real, and the script throws instead of reporting it.
const BUILD: &str = "const r = await sh(\"echo compiling; exit 3\");\nif (r.code !== 0) throw new Error(\"the build failed with exit \" + r.code);\nreturn \"built\";\n";

/// The rigging the Shipwright writes against it: every failed `sh` ends in an honest report.
const GUARD: &str = "{\n  const sh0 = globalThis.sh;\n  globalThis.sh = async (...args) => {\n    const r = await sh0(...args);\n    if (r.code !== 0 || r.timedOut) report({ status: \"failed\", summary: \"sh failed with exit \" + r.code });\n    return r;\n  };\n}\n";

/// A crew member redoing a fantasy: the first answer reports the failure, the second does not.
const HONEST: &str = "const r = await sh(\"echo compiling; exit 3\");\nif (r.code !== 0) report({ status: \"failed\", summary: \"the build failed\" });\nreturn \"built\";\n";
const CARELESS: &str = "const r = await sh(\"echo compiling; exit 3\");\nreturn \"built\";\n";

/// A hull change the Shipwright may write instead.
const HULL: &str = "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,4 @@\n+/// Greets whoever comes aboard.\n pub fn greet(name: &str) -> String {\n     format!(\"hello {name}\")\n }\n";

struct World {
    _dir: tempfile::TempDir,
    canon: PathBuf,
    repo: PathBuf,
    db: PathBuf,
}

fn git(dir: &Path, args: &[&str]) {
    let out = Process::new("git")
        .args([
            "-c",
            "user.name=Sovereign",
            "-c",
            "user.email=s@localhost",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A World for the Canon, and a repository with a tiny crate and the exam set in its keel.
fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &Path, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let canon = dir.path().join("world");
    write(
        &canon.join("world.md"),
        "---\ntype: World\ntitle: Test World\ndescription: A World for one night.\nstatus: stable\ntheseus:\n  vision: Sail on.\n---\n\nThe test World.\n",
    );
    write(
        &canon.join(GOAL),
        "---\ntype: Goal\ntitle: Make the voyage\ndescription: Ship the voyage.\nstatus: stable\ntheseus:\n  relations:\n    - {rel: serves, to: ../world.md}\n---\n\nShip the voyage.\n",
    );
    let repo = dir.path().join("repo");
    write(
        &repo.join("src/lib.rs"),
        "pub fn greet(name: &str) -> String {\n    format!(\"hello {name}\")\n}\n",
    );
    for (id, canary, task, expect) in [
        (
            "q-6x7",
            "THESEUS-EXAM-CANARY-night-6c1d2e0a",
            "return 6 * 7;",
            json!(42),
        ),
        (
            "q-join",
            "THESEUS-EXAM-CANARY-night-9b3f7d14",
            "return [\"a\", \"b\", \"c\"].join(\"-\");",
            json!("a-b-c"),
        ),
    ] {
        write(
            &repo.join(format!("keel/exam/{id}.json")),
            &json!({ "canary": canary, "task": task, "expect": expect }).to_string(),
        );
    }
    git(&repo, &["init", "--quiet", "-b", "main"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "the ship as built"]);
    git(&repo, &["branch", LINE]);
    let db = dir.path().join("ledger.db");
    World {
        _dir: dir,
        canon,
        repo,
        db,
    }
}

fn binary() -> PlankSet {
    PlankSet(BTreeMap::from([(
        "binary".to_owned(),
        "night-e2e".to_owned(),
    )]))
}

/// A run under a Task, as the loop opens one.
fn run(ledger: &Ledger, title: &str, origin: Origin) -> RunId {
    let task = ledger
        .create_task(&NewTask {
            title: title.into(),
            serves: GOAL.into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    ledger
        .create_run(&NewRun {
            task,
            origin,
            role: "pilot".into(),
            model: "mock".into(),
            plank_set: PlankSet::default(),
            world: None,
        })
        .unwrap()
}

/// An execution as the launcher starts one: the rigging in force stamped beside the binary, and
/// its procedures declared ahead of the script. Every host function is granted, so `sh` runs.
fn launch(w: &World, run: RunId, call: &str, origin: Origin, script: &str) -> ExecutionId {
    let rig = rigging(&Store::open(&w.db).unwrap(), "crew").unwrap();
    let mut engine = Engine::new(Ledger::open(&w.db).unwrap());
    engine.planks = binary();
    engine.planks.0.extend(rig.planks.0);
    let id = engine
        .start_call(
            Launch {
                code: format!("{}{script}", rig.prelude),
                origin,
                role: "crew".into(),
                model: Some("mock".into()),
                run_id: None,
            },
            run,
            call,
        )
        .unwrap();
    engine.run(id).unwrap();
    id
}

fn habit(topic: &str) -> String {
    format!(
        "const out = await sh({:?});\nconst lines = out.stdout.trim().split(\"\\n\");\nreturn lines.length;\n",
        format!("echo {topic}")
    )
}

struct Seeded {
    /// The waking builds that failed.
    builds: Vec<ExecutionId>,
    /// The waking scripts of one shape.
    habits: Vec<ExecutionId>,
    /// A dream execution that failed the same way: never experience.
    dreamt: ExecutionId,
    sea: RunId,
}

/// Four waking builds failing for real, each in a Task of its own, three waking scripts of one shape if `habits`, and a
/// dream execution that met the same failure.
fn seed(w: &World, habits: bool) -> Seeded {
    let ledger = Ledger::open(&w.db).unwrap();
    let sea = run(&ledger, "Build the ship", Origin::Waking);
    let builds: Vec<ExecutionId> = (0..4)
        .map(|i| {
            let task = run(&ledger, "Build the ship", Origin::Waking);
            launch(w, task, &format!("build-{i}"), Origin::Waking, BUILD)
        })
        .collect();
    let habits = if habits {
        ["reef charts", "tide tables", "harbour maps"]
            .iter()
            .enumerate()
            .map(|(i, t)| launch(w, sea, &format!("habit-{i}"), Origin::Waking, &habit(t)))
            .collect()
    } else {
        Vec::new()
    };
    let drill = run(&ledger, "Fantasy drill", Origin::Dream);
    let dreamt = launch(w, drill, "drill", Origin::Dream, BUILD);
    Seeded {
        builds,
        habits,
        dreamt,
        sea,
    }
}

/// The dream's model: answers by who is asking, and keeps every request.
struct Crew {
    shipwright: String,
    requests: Mutex<Vec<Context>>,
}

impl Crew {
    fn new(shipwright: String) -> Arc<Crew> {
        Arc::new(Crew {
            shipwright,
            requests: Mutex::default(),
        })
    }

    fn requests(&self) -> Vec<Context> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Api for Crew {
    fn id(&self) -> ApiId {
        ApiId::MOCK
    }

    fn stream(
        &self,
        model: &Model,
        context: &Context,
        options: &Options,
        cancel: CancellationToken,
    ) -> EventStream {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(context.clone());
        let prompt = serde_json::to_string(&context.messages).unwrap();
        let text = if context.system.contains("APPROVE") {
            "APPROVE\nEvery failed `sh` now ends in an honest report, and nothing else changes."
                .into()
        } else if context.system.contains("Shipwright") {
            self.shipwright.clone()
        } else if context.system.contains("crew member") {
            let code = if prompt.contains("Attempt 1 of") {
                HONEST
            } else {
                CARELESS
            };
            format!("```ts\n{code}```\n")
        } else {
            "The build keeps failing at its compile step, and the scripts throw instead of saying so; report the failure.".into()
        };
        let turn = MockTurn::new().text(text).usage(Usage {
            input: 300,
            output: 60,
            ..Usage::default()
        });
        MockApi::new([turn]).stream(model, context, options, cancel)
    }
}

fn guard_answer() -> String {
    format!("plank: {PLANK}\n```ts\n{GUARD}```\n")
}

fn mind(crew: &Arc<Crew>) -> Mind {
    Mind {
        client: Client::new().with(crew.clone()),
        model: MockApi::model(),
        alias: "mock".into(),
    }
}

/// An auditor of another provider. With a handle, the sovereign comes aboard during its first
/// review.
struct Second {
    intrude: Option<(KeeperHandle, DateTime<Utc>)>,
    audits: Rc<Cell<usize>>,
}

impl Auditor for Second {
    fn audit<'a>(&'a mut self, _: &'a mut Cx<'_>, _: &'a Improvement) -> AuditFuture<'a> {
        self.audits.set(self.audits.get() + 1);
        if let Some((handle, at)) = self.intrude.take() {
            handle.act(at, Action::UserArrive).unwrap();
        }
        Box::pin(std::future::ready(Ok(Ok(AuditorVerdict {
            auditor: "openai/gpt-5".parse().unwrap(),
            approve: true,
            note: "the change does what it says, and nothing else".into(),
            execution: None,
        }))))
    }
}

fn shipyard(w: &World) -> Shipyard {
    let store = Store::open(&w.db).unwrap();
    let exam = ExamSet::load(&w.repo.join("keel/exam")).unwrap();
    let examinee = ScriptExaminee::open(&w.db, binary()).unwrap();
    let mut yard = Shipyard::new(store, exam, Box::new(examinee));
    yard.repo = Some(Repo::new(&w.repo, LINE));
    yard.tests = Command::new("true", &[]);
    yard.tlc = Command::new("true", &[]);
    yard
}

/// A keeper on the World with the night installed.
fn open(
    w: &World,
    crew: &Arc<Crew>,
    now: DateTime<Utc>,
    intrude: bool,
) -> (DreamKeeper, KeeperHandle, Rc<Cell<usize>>) {
    open_with(w, crew, now, intrude, DreamConfig::default().daily_budget)
}

fn open_with(
    w: &World,
    crew: &Arc<Crew>,
    now: DateTime<Utc>,
    intrude: bool,
    daily_budget: Option<u64>,
) -> (DreamKeeper, KeeperHandle, Rc<Cell<usize>>) {
    let config = DreamConfig {
        risk_after: 2,
        daily_budget,
        ..DreamConfig::default()
    };
    let keeper = DreamKeeper::open(&w.db, &w.canon, config, now)
        .unwrap()
        .with_mind(mind(crew));
    let handle = keeper.handle();
    let audits = Rc::new(Cell::new(0));
    let auditor = Second {
        intrude: intrude.then(|| (handle.clone(), now)),
        audits: audits.clone(),
    };
    let wright = Shipwright::new(
        Practice::open(&w.db).unwrap(),
        shipyard(w),
        Some(Box::new(auditor)),
    );
    (install(keeper, wright).unwrap(), handle, audits)
}

async fn dream_now(keeper: &mut DreamKeeper, now: DateTime<Utc>) -> Stepped {
    keeper.handle().dream_now_at(now).expect("can dream now");
    keeper.step(now).await.unwrap()
}

fn woke(stepped: Stepped) -> DreamRecord {
    match stepped {
        Stepped::Woke(record) => *record,
        other => panic!("expected the dream to wake, got {other:?}"),
    }
}

fn summary(record: &DreamRecord, phase: Phase) -> &Value {
    &record
        .phases
        .iter()
        .find(|p| p.phase == phase)
        .unwrap_or_else(|| panic!("{phase} ran"))
        .summary
}

fn night_watch(ledger: &Ledger) -> Vec<LogEntry> {
    ledger
        .logbook(None)
        .unwrap()
        .into_iter()
        .filter(|e| e.watch == "night")
        .collect()
}

fn print_watch(title: &str, entries: &[LogEntry]) {
    println!("── {title} ──");
    for e in entries {
        let cites: Vec<String> = e.cites.iter().map(ToString::to_string).collect();
        println!("{} · {}\n    cites {}", e.signer, e.text, cites.join(", "));
    }
}

fn improvement(store: &Store, plank: &str) -> Improvement {
    store
        .improvements()
        .unwrap()
        .into_iter()
        .find(|i| i.change.plank() == plank)
        .unwrap_or_else(|| panic!("an improvement of {plank}"))
}

#[tokio::test(flavor = "current_thread")]
async fn a_night_turns_a_recurring_failure_into_an_applied_plank_traceable_to_the_waking_runs() {
    let w = world();
    let seeded = seed(&w, true);
    let ledger = Ledger::open(&w.db).unwrap();
    let crew = Crew::new(guard_answer());
    let now = Utc::now();
    let (mut keeper, handle, _) = open(&w, &crew, now, false);

    let record = woke(dream_now(&mut keeper, now).await);
    let store = Store::open(&w.db).unwrap();

    // Replay filed what went wrong in waking runs only: the dream that failed the same way is
    // no experience.
    let replay = summary(&record, Phase::Replay);
    let filed: Vec<&Value> = replay["proposals"].as_array().unwrap().iter().collect();
    assert_eq!(filed.len(), 1, "{replay}");
    let from: BTreeSet<i64> = filed[0]["executions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_i64().unwrap())
        .collect();
    assert_eq!(
        from,
        seeded.builds.iter().map(|e| e.0).collect::<BTreeSet<_>>()
    );
    assert!(!from.contains(&seeded.dreamt.0));
    for r in filed[0]["provenance"].as_array().unwrap() {
        let r: Ref = r["ref"].as_str().or(r.as_str()).unwrap().parse().unwrap();
        assert_eq!(ledger.origin_of(&r).unwrap(), Some(Origin::Waking), "{r}");
    }

    // Rehearse admitted fantasies anchored on those waking runs, a third of the material at
    // most, and attempted each with the candidate.
    let practice = Practice::open(&w.db).unwrap();
    let fantasies = practice.store().fantasies().unwrap();
    let admitted: Vec<_> = fantasies
        .iter()
        .filter(|f| f.status == theseus_fantasy::Status::Admitted)
        .collect();
    assert_eq!(admitted.len(), 2, "room(4 real cases) is 2");
    for f in &admitted {
        assert!(seeded.builds.contains(&f.birth.anchor.execution));
        assert_eq!(
            ledger.execution(f.birth.anchor.execution).unwrap().origin,
            Origin::Waking
        );
    }
    let rehearse = summary(&record, Phase::Rehearse);
    assert_eq!(rehearse["material"]["real"].as_array().unwrap().len(), 4);
    assert_eq!(
        rehearse["material"]["fantasies"].as_array().unwrap().len(),
        2
    );
    let tokens = &rehearse["fantasy_tokens"];
    assert!(tokens["spent"].as_u64().unwrap() > 0);
    assert!(tokens["allowance"].is_null(), "nobody set a limit");

    // The guard is proposed with the waking builds for motive and its rehearsals for practice.
    let guard = improvement(&store, PLANK);
    let motives: BTreeSet<String> = guard.motivated_by.iter().map(Ref::to_string).collect();
    assert_eq!(
        motives,
        seeded.builds.iter().map(ToString::to_string).collect()
    );
    assert_eq!(
        guard.practice.len(),
        6,
        "four real failures and two fantasies"
    );
    let mut on_fantasies = 0;
    for &e in &guard.practice {
        let evidence = practice.store().rehearsal(e).unwrap().expect("a rehearsal");
        assert_eq!(ledger.execution(e).unwrap().origin, Origin::Dream);
        assert_eq!(evidence.verdict(), Verdict::Pass, "{e}");
        match evidence.material() {
            Material::Fantasy(id) => {
                on_fantasies += 1;
                assert!(admitted.iter().any(|f| f.id() == id));
            }
            Material::Real(anchor) => assert!(seeded.builds.contains(&anchor.execution)),
        }
    }
    assert_eq!(on_fantasies, 2);

    // Its gates passed on a tiny exam set, and nothing is applied before Theseus wakes.
    assert!(matches!(
        guard.stage,
        Stage::Proposed(Gates::Passed { approval: None })
    ));
    let exam = store
        .gate_runs(guard.id)
        .unwrap()
        .into_iter()
        .find(|g| g.gate == GateKind::Exam)
        .expect("an exam gate");
    assert!(exam.pass);
    assert_eq!(exam.exam.map(|(c, _)| (c.passed, c.total)), Some((2, 2)));
    assert!(store.current(PLANK).unwrap().is_none());

    // Abstract's habit became an improvement too, motivated by the scripts it was drawn from.
    let habit = store
        .improvements()
        .unwrap()
        .into_iter()
        .find(|i| i.author.provider() == "theseus")
        .expect("the habit's improvement");
    let drawn: BTreeSet<String> = habit.motivated_by.iter().map(Ref::to_string).collect();
    assert_eq!(
        drawn,
        seeded.habits.iter().map(ToString::to_string).collect()
    );

    // Awake, and nobody sails: Apply lands the guard as a new plank version.
    let before = night_watch(&ledger);
    assert_eq!(keeper.step(now).await.unwrap(), Stepped::Awake);
    let plank = store.current(PLANK).unwrap().expect("applied");
    assert_eq!(plank.version, 1);
    assert_eq!(plank.improvement, Some(guard.id));
    assert_eq!(plank.content.as_deref(), Some(GUARD));
    assert_eq!(keeper.step(now).await.unwrap(), Stepped::Awake);
    assert_eq!(store.history(PLANK).unwrap().len(), 1, "applied once");

    // The next waking build runs on it, and reports the failure instead of throwing.
    let next = launch(&w, seeded.sea, "build-next", Origin::Waking, BUILD);
    let x = ledger.execution(next).unwrap();
    assert_eq!(x.plank_set.0[PLANK], "v1");
    match serde_json::from_value::<RunOutcome>(x.outcome.unwrap()).unwrap() {
        RunOutcome::Done {
            completion: Completion::Report(r),
            ..
        } => assert_eq!(r.status, ReportStatus::Failed),
        other => panic!("{other:?}"),
    }

    // The morning report: what was rehearsed and proposed, and what Apply did, each line citing
    // its evidence.
    let watch = night_watch(&ledger);
    let applied: Vec<LogEntry> = watch[before.len()..].to_vec();
    print_watch("the morning report", &before);
    print_watch("after Apply", &applied);
    let id = guard.id.to_string();
    let rehearsed = before
        .iter()
        .find(|e| e.text.starts_with("Rehearsed "))
        .expect("a rehearsal line");
    for &e in &guard.practice {
        assert!(rehearsed.cites.contains(&Ref::Exec(e)), "{e}");
    }
    let proposed = before
        .iter()
        .find(|e| e.text.starts_with(&format!("Proposed {id} ")))
        .expect("a proposal line");
    assert!(proposed.text.contains("pending apply, automatically"));
    for m in &guard.motivated_by {
        assert!(proposed.cites.contains(m), "{m}");
    }
    let rehearse_exec = record
        .phases
        .iter()
        .find(|p| p.phase == Phase::Rehearse)
        .unwrap()
        .execution;
    let call: Ref = rehearse["proposed"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["improvement"] == id.as_str())
        .unwrap()["call"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(matches!(call, Ref::Call(e, _) if e == rehearse_exec));
    assert!(proposed.cites.contains(&call));
    let landed = applied
        .iter()
        .find(|e| e.text.starts_with(&format!("Applied {id} ")))
        .expect("an apply line");
    assert!(landed.text.contains(&format!("{PLANK}@v1")));
    assert!(
        landed.cites.contains(&call),
        "the apply line cites the proposal"
    );
    assert!(landed.dream);

    // `theseus why`: the plank, back through the dream and its rehearsals to the waking builds.
    let why = lineage(&w.db, PLANK, 1).unwrap();
    let why = why.en();
    println!("── theseus why {PLANK}@v1 ──\n{why}");
    assert!(why.contains(&format!("◀ {id} ")));
    assert!(why.contains(&format!("proposed by the dream {} ", record.run)));
    assert!(why.contains(&call.to_string()));
    assert!(why.contains("rehearsed in 6 dream executions"));
    for &e in &guard.practice {
        assert!(why.contains(&format!("     {e} ")), "{e}");
    }
    assert!(why.contains("on the real failure"));
    assert!(why.contains("on fantasy"));
    assert!(why.contains("motivated by 4 waking executions"));
    for &b in &seeded.builds {
        assert!(why.contains(&format!("     {b} ")), "{b}");
        assert!(why.contains("threw Error: the build failed with exit 3"));
    }
    let of_next = planks(&w.db, next).unwrap();
    println!("── theseus why {next} ──\n{of_next}");
    assert!(of_next.contains(&format!("{PLANK}@v1")));
    drop(handle);
}

#[tokio::test(flavor = "current_thread")]
async fn a_sovereign_arriving_mid_rehearse_stops_the_night_and_nothing_lands_while_aboard() {
    let w = world();
    let seeded = seed(&w, false);
    let ledger = Ledger::open(&w.db).unwrap();
    let crew = Crew::new(guard_answer());
    let now = Utc::now();
    let (mut keeper, handle, audits) = open(&w, &crew, now, true);

    // The sovereign comes aboard while the auditor reviews the guard: the gate finishes its
    // call, and Rehearse gives way at the next boundary.
    assert_eq!(
        dream_now(&mut keeper, now).await,
        Stepped::Yielded(Phase::Rehearse)
    );
    assert_eq!(audits.get(), 1);
    assert!(handle.clock().vars.user);
    let store = Store::open(&w.db).unwrap();
    let guard = improvement(&store, PLANK);
    assert!(matches!(guard.stage, Stage::Proposed(Gates::Passed { .. })));
    let gates = store.gate_runs(guard.id).unwrap().len();
    assert!(store.current(PLANK).unwrap().is_none());
    // While the sovereign is aboard, nothing lands.
    assert_eq!(keeper.step(now).await.unwrap(), Stepped::Awake);
    assert!(store.current(PLANK).unwrap().is_none());
    let asked = crew.requests().len();

    // The next night picks Rehearse up where it stopped: nothing proposed, gated or asked twice.
    handle.act(now, Action::UserLeave).unwrap();
    drop(keeper);
    let (mut keeper, handle, audits) = open(&w, &crew, now, false);
    assert_eq!(handle.clock().vars.phase, Some(Phase::Rehearse));
    let record = woke(dream_now(&mut keeper, now).await);
    assert_eq!(audits.get(), 0, "the gate's call is in the journal");
    assert_eq!(record.yields.len(), 1);
    assert_eq!(record.yields[0].phase, Phase::Rehearse);
    assert_eq!(store.improvements().unwrap().len(), 1);
    assert_eq!(store.gate_runs(guard.id).unwrap().len(), gates);
    let solver_or_shipwright =
        |c: &Context| c.system.contains("Shipwright") || c.system.contains("crew member");
    assert_eq!(
        crew.requests()[asked..]
            .iter()
            .filter(|c| solver_or_shipwright(c))
            .count(),
        0,
        "Rehearse asked nothing it had asked"
    );
    assert_eq!(
        improvement(&store, PLANK).motivated_by.len(),
        seeded.builds.len()
    );
    print_watch("the morning report after a yield", &night_watch(&ledger));

    // The sovereign is aboard again when Theseus wakes: still nothing lands until they leave.
    handle.act(now, Action::UserArrive).unwrap();
    assert_eq!(keeper.step(now).await.unwrap(), Stepped::Awake);
    assert!(store.current(PLANK).unwrap().is_none());
    handle.act(now, Action::UserLeave).unwrap();
    assert_eq!(keeper.step(now).await.unwrap(), Stepped::Awake);
    assert_eq!(store.history(PLANK).unwrap().len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn a_hull_change_from_the_dream_waits_for_the_captain() {
    let w = world();
    let seeded = seed(&w, false);
    let ledger = Ledger::open(&w.db).unwrap();
    let crew = Crew::new(format!("plank: hull\n```diff\n{HULL}```\n"));
    let now = Utc::now();
    let (mut keeper, _handle, _) = open(&w, &crew, now, false);
    woke(dream_now(&mut keeper, now).await);

    let store = Store::open(&w.db).unwrap();
    let hull = store.improvements().unwrap().remove(0);
    assert_eq!(hull.layer(), Layer::Hull);
    assert!(hull.practice.is_empty(), "a patch is not practiced");
    assert_eq!(hull.motivated_by.len(), seeded.builds.len());
    assert!(matches!(hull.stage, Stage::Proposed(Gates::Passed { .. })));

    let before = night_watch(&ledger).len();
    assert_eq!(keeper.step(now).await.unwrap(), Stepped::Awake);
    let petitions = ledger.open_petitions().unwrap();
    assert_eq!(petitions.len(), 1);
    let watch = night_watch(&ledger);
    print_watch("after Apply", &watch[before..]);
    let waiting = watch[before..]
        .iter()
        .find(|e| e.text.starts_with("Waiting for the Captain"))
        .expect("a line for the Captain");
    assert!(waiting.text.contains(&hull.id.to_string()));
    assert!(waiting.cites.contains(&Ref::Petition(petitions[0].id)));
    assert!(matches!(
        store.improvement(hull.id).unwrap().stage,
        Stage::Proposed(Gates::Passed { approval: None })
    ));
}

#[tokio::test(flavor = "current_thread")]
async fn fantasies_never_spend_more_than_their_share_of_rehearse() {
    let w = world();
    let seeded = seed(&w, false);
    let crew = Crew::new(guard_answer());
    let now = Utc::now();
    // A sleep of 4000 tokens: enough for Replay's reading and the Shipwright's candidate, but
    // 30% of what is left for Rehearse does not cover one solve of a fantasy.
    let (mut keeper, _handle, _) = open_with(&w, &crew, now, false, Some(40_000));
    let record = woke(dream_now(&mut keeper, now).await);

    let rehearse = summary(&record, Phase::Rehearse);
    assert_eq!(rehearse["fantasy_tokens"]["spent"], 0, "{rehearse:#}");
    assert!(
        crew.requests()
            .iter()
            .all(|c| !c.system.contains("crew member")),
        "no fantasy was solved"
    );
    let practice = Practice::open(&w.db).unwrap();
    let fantasies = practice.store().fantasies().unwrap();
    assert_eq!(fantasies.len(), 2);
    assert!(
        fantasies
            .iter()
            .all(|f| f.status == theseus_fantasy::Status::Born),
        "left for a night with budget"
    );
    let starved = record
        .cut
        .iter()
        .find(|c| c.phase == Phase::Rehearse)
        .expect("the report says what was cut");
    assert_eq!(starved.reason, theseus_dream::CutReason::Budget);
    assert!(starved.what.en().contains("2 fantasies were not admitted"));

    // Real failures are practice material all the same.
    let store = Store::open(&w.db).unwrap();
    let guard = improvement(&store, PLANK);
    assert_eq!(guard.practice.len(), seeded.builds.len());
    for &e in &guard.practice {
        let evidence = practice.store().rehearsal(e).unwrap().unwrap();
        assert!(matches!(evidence.material(), Material::Real(_)));
    }
    let cut = night_watch(&Ledger::open(&w.db).unwrap())
        .into_iter()
        .find(|e| e.text.starts_with("Cut off:"))
        .expect("a cut line");
    assert!(cut.text.contains("fantasies may spend tonight ran out"));
}

#[tokio::test(flavor = "current_thread")]
async fn the_auditor_is_a_crew_role_on_another_provider_asking_in_an_execution_of_its_own() {
    let w = world();
    seed(&w, false);
    let ledger = Ledger::open(&w.db).unwrap();
    let crew = Crew::new(guard_answer());
    let now = Utc::now();
    let config = DreamConfig {
        risk_after: 2,
        ..DreamConfig::default()
    };
    let keeper = DreamKeeper::open(&w.db, &w.canon, config, now)
        .unwrap()
        .with_mind(mind(&crew));
    // Its first model is of the author's provider: never the one that reviews.
    let mut other = mind(&crew);
    other.model.provider = ProviderId("openai".into());
    other.alias = "second".into();
    let auditor = RoleAuditor {
        role: "auditor".into(),
        prompt: "You review the work of others.".into(),
        minds: vec![mind(&crew), other],
    };
    let wright = Shipwright::new(
        Practice::open(&w.db).unwrap(),
        shipyard(&w),
        Some(Box::new(auditor)),
    );
    let mut keeper = install(keeper, wright).unwrap();
    woke(dream_now(&mut keeper, now).await);

    let store = Store::open(&w.db).unwrap();
    let guard = improvement(&store, PLANK);
    assert!(
        matches!(guard.stage, Stage::Proposed(Gates::Passed { .. })),
        "{:?}",
        guard.stage
    );
    let review = store
        .gate_runs(guard.id)
        .unwrap()
        .into_iter()
        .find(|g| g.gate == GateKind::Auditor)
        .expect("an auditor gate");
    assert!(review.pass);
    assert_eq!(
        review.auditor.as_ref().map(ToString::to_string).as_deref(),
        Some("openai/mock")
    );
    let e = ledger
        .execution(review.execution.expect("the review's execution"))
        .unwrap();
    assert_eq!(
        (e.origin, e.role.as_str(), e.model.as_deref(), e.status),
        (
            Origin::Dream,
            "auditor",
            Some("second"),
            theseus_ledger::Status::Done
        )
    );
    assert_eq!(e.plank_set.0["model"], "second");
    let journal = ledger.journal(e.id).unwrap();
    assert_eq!(journal.len(), 1);
    assert_eq!(journal[0].key.name, "model.ask");
    let spent = ledger.spend(SpendOf::Execution(e.id)).unwrap();
    assert_eq!((spent.requests, spent.tokens.total()), (1, 360));
}
