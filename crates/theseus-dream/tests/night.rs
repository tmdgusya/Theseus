//! A whole night on a real ledger file and a real World directory: waking and dream executions
//! seeded side by side, a dream run start to finish with a mock model, then what it left behind
//! read back from the ledger and the `dream_*` tables.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use theseus_ai::{Client, MockApi, MockTurn, Usage};
use theseus_dream::spec::{Action, Mode, Phase};
use theseus_dream::{
    Allowance, Applier, Cut, CutReason, Cx, Done, DreamConfig, DreamError, DreamKeeper,
    DreamRecord, KeeperHandle, Mind, Order, Outcome, Sailor, Step, StepEnd, StepFuture, Stepped,
    Store, TEND,
};
use theseus_host::script::ScriptError;
use theseus_host::{Completion, Report, ReportStatus, RunOutcome};
use theseus_ledger::{
    Budgets, CallKey, Cap, Decider, EntryKind, ExecutionId, Grade, Ledger, NewExecution,
    NewProposal, NewRun, NewSpend, NewTask, Origin, PlankSet, ProposalAuthor, Ref, RunId,
    RunStatus, SpendGroup, SpendOf, Spender, Status, TaskId, TaskStatus, Tokens, Verdict,
};

/// Text only dream-origin records carry. No model request may ever contain it.
const DREAM_ONLY: &str = "DREAM-ONLY";

const GOAL: &str = "goals/voyage.md";

fn world(root: &Path) -> PathBuf {
    let world = root.join("world");
    std::fs::create_dir_all(world.join("goals")).unwrap();
    std::fs::write(
        world.join("world.md"),
        "---\ntype: World\ntitle: Test World\ndescription: A World for dreams.\nstatus: stable\ntheseus:\n  vision: Sail on.\n---\n\nThe test World.\n",
    )
    .unwrap();
    std::fs::write(
        world.join(GOAL),
        "---\ntype: Goal\ntitle: Make the voyage\ndescription: Ship the voyage.\nstatus: stable\ntheseus:\n  relations:\n    - {rel: serves, to: ../world.md}\n---\n\nShip the voyage.\n",
    )
    .unwrap();
    world
}

fn files(dir: &Path) -> BTreeSet<(PathBuf, String)> {
    let mut out = BTreeSet::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(files(&path));
        } else {
            out.insert((path.clone(), std::fs::read_to_string(&path).unwrap()));
        }
    }
    out
}

/// A script the crew runs often, with the literals that vary between runs.
fn habit(query: &str, note: &str) -> String {
    format!(
        "const hits = await canon.search({query:?});\nawait log.write({{ kind: \"note\", text: {note:?} + hits.length }});\nreturn hits.length;\n"
    )
}

struct Seeder<'l> {
    ledger: &'l Ledger,
    run: RunId,
    origin: Origin,
    calls: u32,
}

impl Seeder<'_> {
    fn new<'l>(ledger: &'l Ledger, task: TaskId, origin: Origin) -> Seeder<'l> {
        let run = ledger
            .create_run(&NewRun {
                task,
                origin,
                role: "pilot".into(),
                model: "mock".into(),
                plank_set: PlankSet::default(),
                world: None,
            })
            .unwrap();
        Seeder {
            ledger,
            run,
            origin,
            calls: 0,
        }
    }

    fn execution(&mut self, code: &str) -> ExecutionId {
        self.calls += 1;
        self.ledger
            .create_call_execution(
                self.run,
                &format!("call-{}", self.calls),
                &NewExecution {
                    run_id: None,
                    code: code.into(),
                    origin: self.origin,
                    plank_set: PlankSet::default(),
                    role: "pilot".into(),
                    model: Some("mock".into()),
                },
            )
            .unwrap()
    }

    fn failed_call(&self, e: ExecutionId, seq: u32, name: &str, error: &str, message: &str) {
        let key = CallKey {
            name: name.into(),
            args_hash: format!("{e}-{seq}"),
        };
        self.ledger
            .commit_intent(e, seq, &key, Grade::Once)
            .unwrap();
        self.ledger
            .commit_done(
                e,
                seq,
                &json!({ "err": { "name": error, "message": message } }),
            )
            .unwrap();
    }

    fn finish(&self, e: ExecutionId, outcome: RunOutcome) {
        let status = match outcome {
            RunOutcome::Failed { .. } => Status::Failed,
            _ => Status::Done,
        };
        self.ledger
            .finish(e, status, &serde_json::to_value(outcome).unwrap())
            .unwrap();
    }

    fn reported_failure(&mut self, message: &str) -> ExecutionId {
        let e = self.execution("await sh(\"cargo build\");\n");
        self.failed_call(e, 1, "sh", "Timeout", message);
        self.finish(
            e,
            RunOutcome::Done {
                completion: Completion::Report(Report {
                    status: ReportStatus::Failed,
                    summary: format!("the build never finished: {message}"),
                    evidence: Vec::new(),
                }),
                console: Vec::new(),
            },
        );
        e
    }

    /// A host call failed, and the script went on without it.
    fn caught(&mut self, name: &str, error: &str, message: &str) -> ExecutionId {
        let e = self.execution("try { await act(); } catch {}\nreturn 3;\n");
        self.failed_call(e, 1, name, error, message);
        self.finish(
            e,
            RunOutcome::Done {
                completion: Completion::Return(json!(3)),
                console: Vec::new(),
            },
        );
        e
    }

    fn threw(&mut self, message: &str) -> ExecutionId {
        let e = self.execution("const hits = undefined;\nreturn hits.length;\n");
        self.finish(
            e,
            RunOutcome::Failed {
                error: ScriptError::new("TypeError", message),
                console: Vec::new(),
            },
        );
        e
    }

    fn success(&mut self, code: &str) -> ExecutionId {
        let e = self.execution(code);
        self.finish(
            e,
            RunOutcome::Done {
                completion: Completion::Return(json!(3)),
                console: Vec::new(),
            },
        );
        e
    }
}

fn another_voyage(ledger: &Ledger) -> TaskId {
    ledger
        .create_task(&NewTask {
            title: "Sail another voyage".into(),
            serves: GOAL.into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap()
}

/// The two errors of [`seed`] in two more Tasks: each has come back in three then.
fn recur(ledger: &Ledger) -> Vec<ExecutionId> {
    (0..2)
        .flat_map(|_| {
            let mut awake = Seeder::new(ledger, another_voyage(ledger), Origin::Waking);
            [
                awake.caught("sh", "Timeout", "cargo build timed out after 600s"),
                awake.threw("cannot read properties of undefined (reading 'length')"),
            ]
        })
        .collect()
}

struct Seeded {
    waking: Vec<ExecutionId>,
    dream: Vec<ExecutionId>,
    /// The waking scripts that share one shape.
    habits: Vec<ExecutionId>,
    /// A Task ready to sail next.
    next: TaskId,
}

/// Six finished waking executions and one still running, six dream executions with the same
/// failures and habits (and one failure only dreams have), and a Task waiting to sail.
fn seed(ledger: &Ledger) -> Seeded {
    let voyage = ledger
        .create_task(&NewTask {
            title: "Chart the voyage".into(),
            serves: GOAL.into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    let drill = ledger
        .create_task(&NewTask {
            title: "Fantasy drill".into(),
            serves: GOAL.into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    let next = ledger
        .create_task(&NewTask {
            title: "Map the reef".into(),
            serves: GOAL.into(),
            status: TaskStatus::Proposed,
            parent: None,
            created_by: None,
        })
        .unwrap();

    let mut awake = Seeder::new(ledger, voyage, Origin::Waking);
    let mut waking = vec![
        awake.reported_failure("cargo build timed out after 600s"),
        awake.reported_failure("cargo build timed out after 600s again"),
        awake.threw("cannot read properties of undefined (reading 'length')"),
    ];
    let habits = vec![
        awake.success(&habit("reef charts", "charts found: ")),
        awake.success(&habit("tide tables", "tables found: ")),
        awake.success(&habit("harbour maps", "maps found: ")),
    ];
    waking.extend(&habits);
    // Still sailing: not finished, so not experience yet.
    awake.execution("await sh(\"sleep 1000\");\n");

    let mut dreaming = Seeder::new(ledger, drill, Origin::Dream);
    let mut dream = vec![
        dreaming.reported_failure(&format!("{DREAM_ONLY} rehearsed timeout")),
        dreaming.threw(&format!("{DREAM_ONLY} rehearsed type error")),
    ];
    let only = dreaming.execution("await fs.write(\"/etc/passwd\", \"x\");\n");
    dreaming.failed_call(only, 1, "fs.write", "PermissionDenied", DREAM_ONLY);
    dreaming.finish(
        only,
        RunOutcome::Done {
            completion: Completion::Return(json!(null)),
            console: Vec::new(),
        },
    );
    dream.push(only);
    for (q, n) in [("dream a", "a: "), ("dream b", "b: "), ("dream c", "c: ")] {
        dream.push(dreaming.success(&habit(q, n)));
    }
    Seeded {
        waking,
        dream,
        habits,
        next,
    }
}

fn mock_mind(turns: usize) -> (Arc<MockApi>, Mind) {
    let mock = MockApi::new((0..turns).map(|i| {
        MockTurn::new()
            .text(format!(
                "Reading {i}: the build step keeps running out of time; give it a smaller target and a longer timeout."
            ))
            .usage(Usage {
                input: 300,
                output: 40,
                ..Usage::default()
            })
    }));
    let mind = Mind {
        client: Client::new().with(mock.clone()),
        model: MockApi::model(),
        alias: "mock".into(),
    };
    (mock, mind)
}

fn config(daily_budget: u64) -> DreamConfig {
    DreamConfig {
        daily_budget: Some(daily_budget),
        risk_after: 2,
        ..DreamConfig::default()
    }
}

struct Proposal {
    execution: ExecutionId,
    target: String,
    change: Value,
}

fn proposals(path: &Path) -> Vec<Proposal> {
    let conn = rusqlite::Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare("SELECT execution_id, target, change FROM proposals ORDER BY id")
        .unwrap();
    stmt.query_map([], |r| {
        Ok(Proposal {
            execution: ExecutionId(r.get(0)?),
            target: r.get(1)?,
            change: serde_json::from_str(&r.get::<_, String>(2)?).unwrap(),
        })
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

fn executions_of(ledger: &Ledger, run: RunId) -> BTreeSet<ExecutionId> {
    Phase::ALL
        .into_iter()
        .filter_map(|p| ledger.call_execution(run, p.as_str()).unwrap())
        .collect()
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

#[tokio::test(flavor = "current_thread")]
async fn a_night_digests_only_waking_experience_and_ends_with_a_morning_report() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(dir.path());
    let canon_before = files(&world);
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path).unwrap();
    let seeded = seed(&ledger);
    let (mock, mind) = mock_mind(8);
    let now = Utc::now();
    let mut keeper = DreamKeeper::open(&path, &world, config(2_000_000), now)
        .unwrap()
        .with_mind(mind);
    let handle = keeper.handle();
    assert!(
        !theseus_dream::should_sleep(&handle.clock(), now),
        "the user is aboard"
    );

    let record = woke(dream_now(&mut keeper, now).await);

    // Replay saw exactly the finished waking executions.
    let mut waking = seeded.waking.clone();
    waking.sort();
    assert_eq!(record.digested, waking);
    assert!(record.digested.iter().all(|e| !seeded.dream.contains(e)));
    assert_eq!(record.outcome, Outcome::Complete, "{:?}", record.cut);
    assert!(record.cut.is_empty());
    assert_eq!(
        record.phases.iter().map(|p| p.phase).collect::<Vec<_>>(),
        [
            Phase::Replay,
            Phase::Abstract,
            Phase::Rehearse,
            Phase::Anticipate
        ]
    );
    assert!(record.cap.is_some_and(|cap| record.spent <= cap));
    assert_eq!(
        record.spent,
        record.phases.iter().map(|p| p.cost).sum::<u64>()
    );

    // No model request carried anything a dream produced.
    let requests = mock.requests();
    assert_eq!(requests.len(), 1, "errors of one Task alone are not read");
    for r in &requests {
        assert!(
            !format!("{r:?}").contains(DREAM_ONLY),
            "a dream leaked into Replay: {r:?}"
        );
    }

    // The dream is a run of origin dream under the standing Task, and it ended.
    let run = ledger.run(record.run).unwrap();
    assert_eq!(run.origin, Origin::Dream);
    assert_eq!(run.status, RunStatus::Ended);
    assert_eq!(ledger.task(run.task).unwrap().title, TEND);
    let night = executions_of(&ledger, record.run);
    assert_eq!(night.len(), 5, "one execution per phase");
    for e in &night {
        assert_eq!(ledger.execution(*e).unwrap().origin, Origin::Dream);
    }
    let session = ledger.session(record.run).unwrap();
    assert_eq!(session.last().unwrap().kind, EntryKind::End);

    // What it writes in the logbook stands there in every language of the bridge.
    let conn = rusqlite::Connection::open(&path).unwrap();
    let sql = "SELECT text FROM logbook WHERE dream AND words IS NULL";
    let mut stmt = conn.prepare(sql).unwrap();
    let plain = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
    assert_eq!(plain.map(Result::unwrap).collect::<Vec<_>>(), [""; 0]);

    // Proposals: incremental drafts, proposed by the dream, with waking provenance only.
    let proposals = proposals(&path);
    assert_eq!(proposals.len(), 1, "what the Tasks reported, no error");
    for p in &proposals {
        assert!(
            night.contains(&p.execution),
            "proposed by a phase of this dream"
        );
        assert_eq!(p.change["op"], "create", "never a rewrite");
        assert!(p.target.starts_with("observations/dream-"), "{}", p.target);
        let text = p.change["text"].as_str().unwrap();
        assert!(text.contains("status: draft"));
        let provenance = p.change["provenance"].as_array().unwrap();
        assert!(!provenance.is_empty());
        for r in provenance {
            let r: Ref = r.as_str().unwrap().parse().unwrap();
            assert_eq!(ledger.origin_of(&r).unwrap(), Some(Origin::Waking), "{r}");
        }
        assert!(!text.contains(DREAM_ONLY));
    }
    assert!(
        proposals
            .iter()
            .any(|p| p.change["text"].as_str().unwrap().contains("type: Risk")),
        "a failure seen twice is a Risk"
    );
    assert!(!proposals.iter().any(|p| p.target.contains("permission")));
    assert_eq!(
        files(&world),
        canon_before,
        "a dream proposes; it never writes the Canon"
    );

    // Abstract: one procedure from the three waking habits, not from the dream's three.
    let procedures = keeper.store().procedures(record.run).unwrap();
    assert_eq!(procedures.len(), 1, "{procedures:#?}");
    let procedure = &procedures[0];
    let mut from: Vec<String> = seeded
        .habits
        .iter()
        .map(|e| Ref::Exec(*e).to_string())
        .collect();
    from.sort();
    assert_eq!(procedure["derived_from_runs"], json!(from));
    assert_eq!(procedure["name"], "canonSearchThenLogWrite");
    let source = procedure["source"].as_str().unwrap();
    assert!(
        source.contains("async function canonSearchThenLogWrite(p1: string, p2: string)"),
        "{source}"
    );
    assert!(source.contains("canon.search(p1)"), "{source}");

    // The morning report: night-watch entries, marked as dreams, citing this dream's executions.
    let entries: Vec<_> = ledger
        .logbook(None)
        .unwrap()
        .into_iter()
        .filter(|e| e.watch == "night")
        .collect();
    assert!(entries.len() >= 7, "{entries:#?}");
    for e in &entries {
        assert!(e.dream, "night entries carry the dream mark: {e:?}");
        assert!(
            e.cites
                .iter()
                .any(|c| matches!(c, Ref::Exec(x) if night.contains(x))),
            "{e:?} cites this dream"
        );
        assert!(e.signer.ends_with("(mock)"), "{}", e.signer);
    }
    let texts: Vec<&str> = entries.iter().map(|e| e.text.as_str()).collect();
    assert!(
        texts[0].starts_with("Fell asleep. 6 waking executions"),
        "{texts:#?}"
    );
    assert!(texts.iter().any(|t| t.starts_with("Last night's dream")));
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("Digested 6 waking executions"))
    );
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("Habits: 1 procedure candidate"))
    );
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("Anticipated: a briefing is ready for task/"))
    );
    assert!(texts.last().unwrap().starts_with("Woke at"));
    let summary = entries
        .iter()
        .find(|e| e.text.starts_with("Last night's dream"))
        .unwrap();
    assert_eq!(summary.signer, "herald (mock)");
    for e in &night {
        assert!(
            summary.cites.contains(&Ref::Exec(*e)),
            "the summary cites every phase"
        );
    }

    // Nobody aboard: the next tick applies what the dream staged, and the briefing goes live.
    assert!(
        keeper.store().briefing(seeded.next).unwrap().is_none(),
        "not before it is applied"
    );
    assert_eq!(keeper.step(now).await.unwrap(), Stepped::Awake);
    assert_eq!(keeper.store().staged().unwrap(), None);
    let briefing = keeper.store().briefing(seeded.next).unwrap().unwrap();
    assert_eq!(briefing["serves"], GOAL);
    assert!(
        briefing["why"].to_string().contains("world.md"),
        "{briefing:#}"
    );
    assert!(!briefing["proposals"].as_array().unwrap().is_empty());
    let clock = handle.clock();
    assert!(!clock.vars.staged && clock.vars.plank, "applied once");

    // The next sleep reads only what happened since.
    std::thread::sleep(std::time::Duration::from_millis(5));
    let mut later = Seeder::new(&ledger, ledger.task(run.task).unwrap().id, Origin::Waking);
    let fresh = later.success("return 1;\n");
    let now = Utc::now();
    assert_eq!(
        keeper.step(now).await.unwrap(),
        Stepped::Awake,
        "the user stepped away but it is not time"
    );
    let second = woke(dream_now(&mut keeper, now).await);
    assert_eq!(second.digested, vec![fresh]);
    assert_ne!(second.run, record.run);
    assert_eq!(
        mock.requests().len(),
        1,
        "nothing new went wrong, so nothing to read"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_tiny_budget_still_ends_in_a_report_that_lists_what_was_cut() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(dir.path());
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path).unwrap();
    let seeded = seed(&ledger);
    let (mock, mind) = mock_mind(8);
    let now = Utc::now();
    // 10% of 10 tokens: a cap of 1.
    let mut keeper = DreamKeeper::open(&path, &world, config(10), now)
        .unwrap()
        .with_mind(mind);

    let record = woke(dream_now(&mut keeper, now).await);
    assert_eq!(record.cap, Some(1));
    assert_eq!(record.spent, 1);
    assert_eq!(record.outcome, Outcome::Cut);
    assert!(
        mock.requests().is_empty(),
        "no reading fits a budget of one token"
    );
    let skipped: Vec<&Cut> = record
        .cut
        .iter()
        .filter(|c| c.what.en().ends_with("did not run"))
        .collect();
    assert_eq!(
        skipped.iter().map(|c| c.phase).collect::<Vec<_>>(),
        [Phase::Abstract, Phase::Rehearse, Phase::Anticipate]
    );
    assert!(skipped.iter().all(|c| c.reason == CutReason::Budget));
    let deferred: Vec<&Cut> = record
        .cut
        .iter()
        .filter(|c| c.phase == Phase::Replay)
        .collect();
    assert_eq!(
        deferred.len(),
        1,
        "each group of evidence deferred: {:#?}",
        record.cut
    );
    assert!(deferred.iter().all(
        |c| c.reason == CutReason::Budget && c.what.en().contains("deferred to the next sleep")
    ));
    // The quiet executions were digested, the one with a one-off error among them; the ones with
    // evidence wait for the next sleep.
    assert_eq!(record.digested, seeded.waking[2..]);
    assert_eq!(record.phases.len(), 1);
    // The record is on file, and the morning report names the cuts.
    assert_eq!(
        keeper.store().record(record.run).unwrap().as_ref(),
        Some(&record)
    );
    let cut_line = ledger
        .logbook(None)
        .unwrap()
        .into_iter()
        .find(|e| e.text.starts_with("Cut off:"))
        .expect("the report says what was cut");
    assert!(
        cut_line.text.contains("abstract did not run (budget)"),
        "{}",
        cut_line.text
    );
    assert!(
        cut_line.text.starts_with("Cut off: Tasks reported failed"),
        "night order: {}",
        cut_line.text
    );
    assert!(cut_line.dream && cut_line.watch == "night");

    // A later, roomier sleep picks up what was deferred.
    drop(keeper);
    std::thread::sleep(std::time::Duration::from_millis(5));
    let task = ledger.run(record.run).unwrap().task;
    let fresh = Seeder::new(&ledger, task, Origin::Waking).success("return 2;\n");
    let (_, mind) = mock_mind(8);
    let now = Utc::now();
    let mut keeper = DreamKeeper::open(&path, &world, config(2_000_000), now)
        .unwrap()
        .with_mind(mind);
    let second = woke(dream_now(&mut keeper, now).await);
    let mut expected: Vec<ExecutionId> = seeded.waking[..2].to_vec();
    expected.push(fresh);
    expected.sort();
    assert_eq!(second.digested, expected);
    assert_eq!(second.outcome, Outcome::Complete);
}

#[tokio::test(flavor = "current_thread")]
async fn dreams_spend_from_the_ledger_within_their_share_of_the_day_and_stop_when_it_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(dir.path());
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path).unwrap();
    seed(&ledger);
    // The day's budget in force caps 20,000 tokens: dreams may spend 10% of it, 2,000.
    let daily = Budgets {
        daily: Cap {
            tokens: Some(20_000),
            cost: None,
        },
        ..Budgets::default()
    };
    ledger.set_budgets(&daily, "test").unwrap();
    let (mock, mind) = mock_mind(8);
    let now = Utc::now();
    let mut keeper = DreamKeeper::open(&path, &world, config(2_000_000), now)
        .unwrap()
        .with_mind(mind.clone());

    let first = woke(dream_now(&mut keeper, now).await);
    assert_eq!(
        first.cap,
        Some(2_000),
        "dreamt within the share of [budget], not dreaming.daily_budget"
    );
    // Every request it made is a spend row of origin `dream`, a call of one of its phases.
    let asked = mock.requests().len() as u64;
    assert!(asked > 0);
    let by_origin = ledger.spend_by(None, SpendGroup::Origin).unwrap();
    let dreamt = by_origin
        .iter()
        .find(|(o, _)| o == "dream")
        .map(|(_, s)| *s)
        .unwrap();
    assert_eq!(
        (dreamt.requests, dreamt.tokens.total()),
        (asked, 340 * asked)
    );
    let phases = executions_of(&ledger, first.run);
    for row in ledger.spend_rows(SpendOf::Day(None)).unwrap() {
        let Spender::Call { execution, .. } = row.by else {
            panic!("a dream spends by its calls: {row:?}");
        };
        assert!(phases.contains(&execution), "{execution}");
        assert_eq!((row.origin, row.run), (Origin::Dream, Some(first.run)));
    }
    let allowance = Allowance::today(&ledger, &config(2_000_000)).unwrap();
    assert_eq!(allowance.left(), Some(2_000 - 340 * asked));

    // Applied, and fresh experience: the second sleep of the day gets what the first left.
    assert_eq!(keeper.step(now).await.unwrap(), Stepped::Awake);
    let task = ledger.run(first.run).unwrap().task;
    Seeder::new(&ledger, task, Origin::Waking).success("return 2;\n");
    assert_eq!(keeper.step(Utc::now()).await.unwrap(), Stepped::Awake);
    let second = woke(dream_now(&mut keeper, Utc::now()).await);
    assert_eq!(second.cap, Some(2_000 - 340 * asked));

    // The crew overran the day's budget: the next sleep spends nothing and says why.
    assert_eq!(keeper.step(Utc::now()).await.unwrap(), Stepped::Awake);
    let crew = ledger
        .create_run(&NewRun {
            task,
            origin: Origin::Waking,
            role: "crew".into(),
            model: "mock".into(),
            plank_set: PlankSet::default(),
            world: None,
        })
        .unwrap();
    ledger
        .record_spend(&NewSpend {
            by: Spender::Turn { run: crew, turn: 1 },
            model: "mock/mock".into(),
            tokens: Tokens {
                input: 20_000,
                ..Tokens::default()
            },
            cost: None,
        })
        .unwrap();
    Seeder::new(&ledger, task, Origin::Waking).success("return 3;\n");
    assert_eq!(keeper.step(Utc::now()).await.unwrap(), Stepped::Awake);
    let before = mock.requests().len();
    let third = woke(dream_now(&mut keeper, Utc::now()).await);
    assert_eq!((third.cap, third.spent), (Some(0), 0));
    assert_eq!(
        mock.requests().len(),
        before,
        "nothing asked once the day ran out"
    );
    assert!(
        third
            .cut
            .iter()
            .any(|c| c.phase == Phase::Replay && c.reason == CutReason::Budget)
    );
}

/// A Rehearse step that lets the user aboard the first time it runs.
struct Intruder {
    handle: KeeperHandle,
    at: DateTime<Utc>,
    runs: Cell<u32>,
}

impl Step for Intruder {
    fn phase(&self) -> Phase {
        Phase::Rehearse
    }

    fn role(&self) -> &str {
        "shipwright"
    }

    fn run<'a>(&'a self, cx: &'a mut theseus_dream::Cx<'_>) -> StepFuture<'a> {
        Box::pin(async move {
            self.runs.set(self.runs.get() + 1);
            if self.runs.get() == 1 {
                self.handle.act(self.at, Action::UserArrive).unwrap();
                assert!(cx.preempted());
                return Ok(StepEnd::Yielded);
            }
            Ok(StepEnd::Done(theseus_dream::Done {
                summary: json!({ "line": "Rehearse: one drill, rehearsed after the captain left." }),
                cut: Vec::new(),
            }))
        })
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_dream_yields_to_the_user_and_resumes_at_the_same_phase() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(dir.path());
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path).unwrap();
    seed(&ledger);
    let (mock, mind) = mock_mind(8);
    let now = Utc::now();
    let keeper = DreamKeeper::open(&path, &world, config(2_000_000), now)
        .unwrap()
        .with_mind(mind);
    let handle = keeper.handle();
    let intruder = Box::new(Intruder {
        handle: handle.clone(),
        at: now,
        runs: Cell::new(0),
    });
    let mut keeper = keeper.with_step(intruder).unwrap();

    assert_eq!(
        dream_now(&mut keeper, now).await,
        Stepped::Yielded(Phase::Rehearse)
    );
    let clock = handle.clock();
    assert_eq!(clock.vars.mode, Mode::Awake);
    assert!(clock.vars.user);
    assert_eq!(clock.vars.phase, Some(Phase::Rehearse), "the phase is kept");
    let spent = clock.vars.spent;
    assert!(spent >= 2);
    let asked = mock.requests().len();
    assert!(
        keeper.handle().crew_start().is_ok(),
        "a dream that gave way does not block the crew"
    );
    handle.act(now, Action::CrewEnd).unwrap();

    // The keeper restarts in between: the dream's place survives in the ledger.
    drop(keeper);
    let (_, mind) = mock_mind(8);
    let keeper = DreamKeeper::open(&path, &world, config(2_000_000), now)
        .unwrap()
        .with_mind(mind);
    let handle = keeper.handle();
    assert_eq!(handle.clock().vars.phase, Some(Phase::Rehearse));
    assert_eq!(handle.clock().vars.spent, spent);
    let intruder = Box::new(Intruder {
        handle: handle.clone(),
        at: now,
        runs: Cell::new(1),
    });
    let mut keeper = keeper.with_step(intruder).unwrap();
    let record = woke(dream_now(&mut keeper, now).await);

    assert_eq!(record.yields.len(), 1);
    assert_eq!(record.yields[0].phase, Phase::Rehearse);
    assert_eq!(record.yields[0].to, Sailor::User);
    assert_eq!(record.phases.len(), 4);
    assert_eq!(mock.requests().len(), asked, "Replay did not run again");
    let asleep = ledger
        .logbook(None)
        .unwrap()
        .into_iter()
        .filter(|e| e.text.starts_with("Fell asleep"))
        .count();
    assert_eq!(asleep, 1);
    let gave_way = ledger
        .logbook(None)
        .unwrap()
        .into_iter()
        .find(|e| e.text.starts_with("Gave way"))
        .expect("the report says it gave way");
    assert!(
        gave_way.text.contains("the captain during rehearse"),
        "{}",
        gave_way.text
    );
}

/// Where the user set no limit: each phase runs once, whatever that takes, and the sleep ends.
#[tokio::test(flavor = "current_thread")]
async fn with_no_limit_set_a_sleep_does_all_its_work_and_ends_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(dir.path());
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path).unwrap();
    let seeded = seed(&ledger);
    let again = recur(&ledger);
    // More evidence of one failure than the tenth of 2,000,000 tokens that was the default once.
    let mut awake = Seeder::new(&ledger, another_voyage(&ledger), Origin::Waking);
    awake.reported_failure(&"the linker ran out of memory; ".repeat(10_000));
    let mock = MockApi::new((0..12).map(|i| {
        MockTurn::new().text(format!("Reading {i}.")).usage(Usage {
            input: 900_000,
            output: 100,
            ..Usage::default()
        })
    }));
    let mind = Mind {
        client: Client::new().with(mock.clone()),
        model: MockApi::model(),
        alias: "mock".into(),
    };
    let unlimited = DreamConfig {
        risk_after: 2,
        ..DreamConfig::default()
    };
    let now = Utc::now();
    let mut keeper = DreamKeeper::open(&path, &world, unlimited.clone(), now)
        .unwrap()
        .with_mind(mind);

    let first = woke(dream_now(&mut keeper, now).await);
    assert_eq!((first.cap, first.outcome), (None, Outcome::Complete));
    assert!(first.cut.is_empty(), "{:#?}", first.cut);
    assert_eq!(first.phases.len(), 4, "each phase once");
    assert_eq!(first.digested.len(), seeded.waking.len() + again.len() + 1);
    // Three kinds of failure, three readings: that is what ends it.
    assert_eq!(mock.requests().len(), 3);
    assert!(first.spent >= 3 * 900_100, "{}", first.spent);
    let asked = format!("{:?}", mock.requests());
    assert!(asked.len() > 300_000, "it read all of the evidence");
    let said = |text: &str| {
        (ledger.logbook(None).unwrap().into_iter()).any(|e| e.dream && e.text.contains(text))
    };
    assert!(said(&format!(
        "spent {} tokens; no limit is set.",
        theseus_lang::grouped(first.spent)
    )));
    assert!(!said("budget"));
    let brief = format!("{:?}", ledger.session(first.run).unwrap()[0].body);
    assert!(
        brief.contains("digest waking experience that ended by then, and end"),
        "{brief}"
    );
    let allowance = Allowance::today(&ledger, &unlimited).unwrap();
    assert!(allowance.unlimited() && !allowance.exhausted());
    assert_eq!(allowance.left(), None);
    assert_eq!(keeper.store().record(first.run).unwrap(), Some(first));

    // The day's second sleep is not cut either.
    assert_eq!(keeper.step(now).await.unwrap(), Stepped::Awake);
    awake.reported_failure("the linker ran out of memory");
    assert_eq!(keeper.step(Utc::now()).await.unwrap(), Stepped::Awake);
    let second = woke(dream_now(&mut keeper, Utc::now()).await);
    assert_eq!((second.cap, second.outcome), (None, Outcome::Complete));
    assert_eq!(mock.requests().len(), 4);
}

/// Evidence longer than the model can take is read from both ends, not put off night after night.
#[tokio::test(flavor = "current_thread")]
async fn evidence_past_the_models_window_is_read_as_far_as_it_fits() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(dir.path());
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path).unwrap();
    let seeded = seed(&ledger);
    let again = recur(&ledger);
    let mut awake = Seeder::new(&ledger, another_voyage(&ledger), Origin::Waking);
    for i in 0..400 {
        awake.threw(&format!(
            "{i}: das Mädchen hat einen ungültigen Wert übergeben ⚓"
        ));
    }
    let (mock, mut mind) = mock_mind(8);
    mind.model.context_window = 8_000;
    let now = Utc::now();
    let mut keeper = DreamKeeper::open(&path, &world, DreamConfig::default(), now)
        .unwrap()
        .with_mind(mind);
    let record = woke(dream_now(&mut keeper, now).await);
    assert_eq!(record.outcome, Outcome::Complete, "{:#?}", record.cut);
    assert_eq!(
        record.digested.len(),
        seeded.waking.len() + again.len() + 400
    );
    let long: Vec<String> = (mock.requests().iter())
        .map(|r| json!(r.messages[0]).to_string())
        .filter(|t| t.contains("are left out"))
        .collect();
    let [long] = &long[..] else {
        panic!("one prompt is too long, not {}", long.len());
    };
    assert!(long.len() <= 2 * 8_000, "{}", long.len());
    assert!(long.contains(" 0: das Mädchen") && long.contains(" 399: das Mädchen"));
    assert!(!long.contains(" 200: das Mädchen"));
}

/// A limit on the day's money alone holds dreams to their share of the money, and to no number of
/// tokens that nobody set.
#[tokio::test(flavor = "current_thread")]
async fn a_limit_in_money_alone_stops_dreams_at_their_share_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(dir.path());
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path).unwrap();
    seed(&ledger);
    recur(&ledger);
    let daily = Budgets {
        daily: Cap {
            tokens: None,
            cost: Some(1.0),
        },
        ..Budgets::default()
    };
    ledger.set_budgets(&daily, "test").unwrap();
    let (mock, mut mind) = mock_mind(8);
    // 340 tokens a reading: 6 cents, of the 10 dreams may spend.
    mind.model.pricing.input = 200.0;
    let config = DreamConfig::default();
    let now = Utc::now();
    let mut keeper = DreamKeeper::open(&path, &world, config.clone(), now)
        .unwrap()
        .with_mind(mind);
    let before = Allowance::today(&ledger, &config).unwrap();
    assert_eq!((before.tokens, before.cost), (None, Some(0.1)));
    assert!(!before.unlimited());

    let record = woke(dream_now(&mut keeper, now).await);
    assert_eq!(mock.requests().len(), 2, "the second went past the share");
    assert!(Allowance::today(&ledger, &config).unwrap().exhausted());
    assert_eq!(record.outcome, Outcome::Cut);
    assert_eq!(record.cap, Some(record.spent), "nothing after that");
    assert!(record.cut.iter().all(|c| c.reason == CutReason::Budget));
}

/// A dream that gave way goes on under the limit there is when it goes on: with none if there is
/// none any more, and within one that was set in between.
#[tokio::test(flavor = "current_thread")]
async fn a_dream_that_gave_way_goes_on_under_the_limit_there_is_now() {
    let night = |then: DreamConfig, now_set: DreamConfig| async move {
        let dir = tempfile::tempdir().unwrap();
        let world = world(dir.path());
        let path = dir.path().join("ledger.db");
        seed(&Ledger::open(&path).unwrap());
        let now = Utc::now();
        let mut runs = 0;
        for config in [then, now_set] {
            let (_, mind) = mock_mind(8);
            let keeper = DreamKeeper::open(&path, &world, config, now)
                .unwrap()
                .with_mind(mind);
            let handle = keeper.handle();
            if runs == 1 {
                handle.act(now, Action::UserLeave).ok();
            }
            let intruder = Box::new(Intruder {
                handle,
                at: now,
                runs: Cell::new(runs),
            });
            let mut keeper = keeper.with_step(intruder).unwrap();
            match dream_now(&mut keeper, now).await {
                Stepped::Woke(record) => return *record,
                _ => runs = 1,
            }
        }
        panic!("the dream never woke")
    };
    // What stood in every ledger before: 200,000 tokens that nobody had set.
    let freed = night(config(2_000_000), DreamConfig::default()).await;
    assert_eq!((freed.cap, freed.outcome), (None, Outcome::Complete));
    assert_eq!(freed.phases.len(), 4);

    let limited = night(DreamConfig::default(), config(10)).await;
    assert_eq!(limited.cap, Some(limited.spent));
    assert_eq!(limited.outcome, Outcome::Cut);
    assert_eq!(
        (limited.cut.iter()).map(|c| c.phase).collect::<Vec<_>>(),
        [Phase::Rehearse, Phase::Anticipate]
    );
}

/// An Abstract step during which the sovereign types `/dream off`.
struct Switch {
    handle: KeeperHandle,
    at: DateTime<Utc>,
}

impl Step for Switch {
    fn phase(&self) -> Phase {
        Phase::Abstract
    }

    fn role(&self) -> &str {
        "shipwright"
    }

    fn run<'a>(&'a self, _: &'a mut theseus_dream::Cx<'_>) -> StepFuture<'a> {
        Box::pin(async move {
            self.handle.act(self.at, Action::Off).unwrap();
            Ok(StepEnd::Done(theseus_dream::Done {
                summary: json!({ "line": "Habits: interrupted by /dream off." }),
                cut: Vec::new(),
            }))
        })
    }
}

/// An applier the yard floods under once: it journals the landing, then fails the first time.
struct Flaky {
    tries: Rc<Cell<u32>>,
    landed: Rc<Cell<u32>>,
}

impl Applier for Flaky {
    fn role(&self) -> &str {
        "shipwright"
    }

    fn apply(&mut self, cx: &mut Cx<'_>, _: &DreamRecord) -> Result<Done, DreamError> {
        let landed = self.landed.clone();
        cx.call("yard.land", &json!({}), |_| {
            landed.set(landed.get() + 1);
            Ok(json!(true))
        })?;
        self.tries.set(self.tries.get() + 1);
        if self.tries.get() == 1 {
            return Err(DreamError::Call("the yard is flooded".into()));
        }
        Ok(Done {
            summary: json!({ "line": "Landed what the dream staged." }),
            cut: Vec::new(),
        })
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_apply_that_fails_runs_again_and_does_nothing_twice() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(dir.path());
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path).unwrap();
    seed(&ledger);
    let (_, mind) = mock_mind(8);
    let now = Utc::now();
    let tries = Rc::new(Cell::new(0));
    let landed = Rc::new(Cell::new(0));
    let mut keeper = DreamKeeper::open(&path, &world, config(2_000_000), now)
        .unwrap()
        .with_mind(mind)
        .with_applier(Box::new(Flaky {
            tries: tries.clone(),
            landed: landed.clone(),
        }));
    let record = woke(dream_now(&mut keeper, now).await);

    assert!(keeper.step(now).await.is_err());
    assert_eq!(keeper.store().staged().unwrap(), Some(record.run));
    let apply = ledger.call_execution(record.run, "apply").unwrap().unwrap();
    assert_eq!(ledger.execution(apply).unwrap().status, Status::Running);

    assert_eq!(keeper.step(now).await.unwrap(), Stepped::Awake);
    assert_eq!(keeper.store().staged().unwrap(), None);
    assert_eq!((tries.get(), landed.get()), (2, 1));
    let x = ledger.execution(apply).unwrap();
    assert_eq!((x.status, x.origin), (Status::Done, Origin::Dream));
    let line = ledger
        .logbook(None)
        .unwrap()
        .into_iter()
        .find(|e| e.text == "Landed what the dream staged.")
        .expect("the applier's line is in the night watch");
    assert!(line.dream && line.cites.contains(&Ref::Exec(apply)));
}

#[tokio::test(flavor = "current_thread")]
async fn dream_off_sends_the_dream_to_its_report_and_keeps_it_off() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(dir.path());
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path).unwrap();
    seed(&ledger);
    let (_, mind) = mock_mind(8);
    let now = Utc::now();
    let keeper = DreamKeeper::open(&path, &world, config(2_000_000), now)
        .unwrap()
        .with_mind(mind);
    let handle = keeper.handle();
    let switch = Box::new(Switch {
        handle: handle.clone(),
        at: now,
    });
    let mut keeper = keeper.with_step(switch).unwrap();

    let record = woke(dream_now(&mut keeper, now).await);
    assert_eq!(record.outcome, Outcome::Cut);
    let off: Vec<Phase> = record
        .cut
        .iter()
        .filter(|c| c.reason == CutReason::Off)
        .map(|c| c.phase)
        .collect();
    assert_eq!(
        off,
        [Phase::Rehearse, Phase::Anticipate],
        "{:#?}",
        record.cut
    );
    assert_eq!(record.phases.len(), 2, "Replay and Abstract ran");
    assert_eq!(handle.dream_now_at(now), Err(theseus_dream::NotNow::Off));

    // /dream off outlives the keeper, until /dream on.
    keeper.step(now).await.unwrap();
    drop(keeper);
    let keeper = DreamKeeper::open(&path, &world, config(2_000_000), now).unwrap();
    assert!(keeper.handle().clock().vars.off);
    keeper.handle().dream_on();
    assert!(!keeper.handle().clock().vars.off);
}

/// A Rehearse step that breaks.
struct Broken;

impl Step for Broken {
    fn phase(&self) -> Phase {
        Phase::Rehearse
    }

    fn role(&self) -> &str {
        "shipwright"
    }

    fn run<'a>(&'a self, _: &'a mut theseus_dream::Cx<'_>) -> StepFuture<'a> {
        Box::pin(async { Err(theseus_dream::DreamError::Call("the drill sank".into())) })
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_broken_step_is_cut_and_the_night_still_reports() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(dir.path());
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path).unwrap();
    seed(&ledger);
    let (_, mind) = mock_mind(8);
    let now = Utc::now();
    let mut keeper = DreamKeeper::open(&path, &world, config(2_000_000), now)
        .unwrap()
        .with_mind(mind)
        .with_step(Box::new(Broken))
        .unwrap();
    let record = woke(dream_now(&mut keeper, now).await);
    assert_eq!(record.outcome, Outcome::Cut);
    let failed: Vec<&Cut> = record
        .cut
        .iter()
        .filter(|c| c.reason == CutReason::Failed)
        .collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].phase, Phase::Rehearse);
    assert!(
        failed[0].what.en().contains("the drill sank"),
        "{}",
        failed[0].what.en()
    );
    assert_eq!(record.phases.len(), 4, "Anticipate still ran");
    assert!(ledger.logbook(None).unwrap().iter().any(|e| {
        e.text
            .starts_with("rehearse: rehearse failed: the drill sank")
    }));
}

#[test]
fn the_keeper_loop_dreams_on_request_and_stops() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(dir.path());
    let path = dir.path().join("ledger.db");
    let ledger = Ledger::open(&path).unwrap();
    seed(&ledger);
    let config = DreamConfig {
        tick: std::time::Duration::from_millis(10),
        ..config(2_000_000)
    };
    let keeper = DreamKeeper::open(&path, &world, config, Utc::now()).unwrap();
    let handle = keeper.handle();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let records = runtime.block_on(async {
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let looping = tokio::task::spawn_local(keeper.run());
                handle.dream_now().unwrap();
                let store = Store::open(&path).unwrap();
                let mut records = Vec::new();
                for _ in 0..500 {
                    records = store.records().unwrap();
                    if !records.is_empty() {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
                handle.stop();
                looping.await.unwrap().unwrap();
                records
            })
            .await
    });
    assert_eq!(records.len(), 1);
    // Without a model, Replay still files the evidence, unread.
    assert_eq!(records[0].outcome, Outcome::Complete);
    assert!(
        ledger
            .logbook(None)
            .unwrap()
            .iter()
            .all(|e| e.watch != "night" || !e.signer.contains('(')),
        "with no model, entries are signed by the role alone"
    );
}

/// `/dream off` and `/dream on` are in force in the ledger by the time they are answered, so a
/// reader in another process never sees the answer with the old switch.
#[test]
fn an_answered_switch_is_already_in_the_ledger() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(dir.path());
    let path = dir.path().join("ledger.db");
    Ledger::open(&path).unwrap();
    let keeper = DreamKeeper::open(&path, &world, config(2_000_000), Utc::now()).unwrap();
    let store = theseus_dream::Store::open(&path).unwrap();
    assert_eq!(
        keeper.handle().obey(Order::Off).unwrap().en(),
        "Dreaming is off. I do not look back over finished work while you are away."
    );
    assert!(store.off().unwrap());
    assert_eq!(
        keeper.handle().obey(Order::On).unwrap().en(),
        "Dreaming is on. While you are away I look back over finished work."
    );
    assert!(!store.off().unwrap());
}

/// A World of its own to fail in, one Task after another, with a sleep whenever asked for.
struct Port {
    _dir: tempfile::TempDir,
    world: PathBuf,
    path: PathBuf,
    ledger: Ledger,
}

impl Port {
    fn new() -> Port {
        let dir = tempfile::tempdir().unwrap();
        let world = world(dir.path());
        let path = dir.path().join("ledger.db");
        let ledger = Ledger::open(&path).unwrap();
        Port {
            _dir: dir,
            world,
            path,
            ledger,
        }
    }

    fn voyage(&self) -> Seeder<'_> {
        Seeder::new(&self.ledger, another_voyage(&self.ledger), Origin::Waking)
    }

    /// Looks back over what is new. The model gives these answers and is asked for no more.
    async fn sleep(&self, answers: &[&str]) -> DreamRecord {
        let mock = MockApi::new(answers.iter().map(|a| MockTurn::new().text(*a)));
        let mind = Mind {
            client: Client::new().with(mock.clone()),
            model: MockApi::model(),
            alias: "mock".into(),
        };
        let now = Utc::now();
        let mut keeper = DreamKeeper::open(&self.path, &self.world, DreamConfig::default(), now)
            .unwrap()
            .with_mind(mind);
        let record = woke(dream_now(&mut keeper, now).await);
        assert_eq!(record.outcome, Outcome::Complete, "{:#?}", record.cut);
        assert_eq!(mock.requests().len(), answers.len());
        std::thread::sleep(std::time::Duration::from_millis(5));
        record
    }
}

const NO_DIR: &str = "/tmp/a/b.cfg: No such file or directory (os error 2)";

/// What the sovereign was asked about once: tool and script errors that happened one time.
#[tokio::test(flavor = "current_thread")]
async fn an_error_that_happened_once_stays_in_the_ledger_and_asks_nothing() {
    let port = Port::new();
    let mut awake = port.voyage();
    let failed = awake.caught("fs.write", "IoError", NO_DIR);
    awake.caught("sh", "Interrupted", "cut off by a crash");
    awake.threw("cannot read properties of undefined");
    // Often, but in one Task: it did not come back.
    for _ in 0..5 {
        awake.caught("sh", "IoError", "no such directory");
    }
    let record = port.sleep(&[]).await;
    assert_eq!(record.digested.len(), 8);
    assert_eq!(proposals(&port.path).len(), 0);
    let journal = port.ledger.journal(failed).unwrap();
    assert_eq!(
        journal[0].result.as_ref().unwrap()["err"]["message"],
        NO_DIR
    );
}

#[tokio::test(flavor = "current_thread")]
async fn errors_that_came_back_over_several_nights_are_one_proposal_asked_once() {
    let port = Port::new();
    for night in 0..2 {
        let mut awake = port.voyage();
        awake.caught("fs.write", "IoError", NO_DIR);
        awake.threw("cannot read properties of undefined");
        port.sleep(&[]).await;
        assert_eq!(proposals(&port.path).len(), 0, "night {night}");
    }
    let mut awake = port.voyage();
    let last = awake.caught("fs.write", "IoError", NO_DIR);
    awake.threw("cannot read properties of undefined");
    awake.caught("fs.read", "IoError", NO_DIR);
    port.sleep(&["Make the directory first.", "Check for a result first."])
        .await;

    let asked = proposals(&port.path);
    let [sheet] = &asked[..] else {
        panic!("one proposal, not {}", asked.len());
    };
    assert!(sheet.target.ends_with("-lessons.md"), "{}", sheet.target);
    let text = sheet.change["text"].as_str().unwrap();
    for part in [
        "title: \"Lessons from errors that keep coming back\"",
        "## `fs.write` failed with IoError\n\nMake the directory first.\n\nSeen 3 times in 3 different tasks.",
        "## Scripts threw TypeError\n\nCheck for a result first.",
        &format!("- `{last}#1` {NO_DIR}"),
    ] {
        assert!(text.contains(part), "{part}\n--\n{text}");
    }
    assert!(!text.contains("fs.read"), "that one happened once");
    assert_eq!(sheet.change["provenance"].as_array().unwrap().len(), 6);

    // While it waits, the same errors are no new question, and nobody answers it but the sovereign.
    port.voyage().caught("fs.write", "IoError", NO_DIR);
    port.sleep(&[]).await;
    let all = port.ledger.proposals().unwrap();
    assert_eq!(all.len(), 1);
    assert!(all[0].decision.is_none());
}

#[tokio::test(flavor = "current_thread")]
async fn an_error_that_came_back_without_a_lesson_is_not_proposed() {
    let port = Port::new();
    for _ in 0..3 {
        port.voyage().caught("fs.write", "IoError", NO_DIR);
    }
    port.sleep(&["None."]).await;
    assert_eq!(proposals(&port.path).len(), 0);
}

/// A call that failed and took its script down is one error, not two.
#[tokio::test(flavor = "current_thread")]
async fn an_uncaught_call_error_is_one_lesson() {
    let port = Port::new();
    for _ in 0..3 {
        let mut awake = port.voyage();
        let e = awake.execution("await fs.write(p, t);\n");
        awake.failed_call(e, 1, "fs.write", "IoError", NO_DIR);
        let error = ScriptError::new("IoError", NO_DIR);
        let console = Vec::new();
        awake.finish(e, RunOutcome::Failed { error, console });
    }
    port.sleep(&["Make the directory first."]).await;
    assert_eq!(proposals(&port.path).len(), 1);
}

/// Proposals of the time when each kind of error had its own count as well.
#[tokio::test(flavor = "current_thread")]
async fn a_kind_of_error_the_sovereign_rejected_is_not_asked_about_again() {
    let port = Port::new();
    let failed = port.voyage().caught("fs.write", "IoError", NO_DIR);
    let drill = another_voyage(&port.ledger);
    let dreamt = Seeder::new(&port.ledger, drill, Origin::Dream).execution("// replay\n");
    let rejected = port
        .ledger
        .record_proposal(&NewProposal {
            execution: dreamt,
            seq: 1,
            target: "observations/dream-44-call-fs-write-ioerror.md".into(),
            change: json!({ "op": "create", "provenance": [format!("{failed}#1")] }),
            rationale: "seen".into(),
            sovereign: false,
            author: ProposalAuthor::Crew,
            base: None,
        })
        .unwrap();
    port.ledger
        .decide_proposal(rejected, Verdict::Rejected, Decider::Human, None)
        .unwrap();
    for _ in 0..3 {
        let mut awake = port.voyage();
        awake.caught("fs.write", "IoError", NO_DIR);
        awake.caught("sh", "Timeout", "600s");
    }
    let record = port.sleep(&["Give a build more time."]).await;
    let asked = proposals(&port.path);
    assert_eq!(asked.len(), 2, "the rejected one and tonight's");
    let text = asked[1].change["text"].as_str().unwrap();
    assert!(text.contains("`sh` failed with Timeout") && !text.contains("fs.write"));
    // Nor does a change to Theseus come of it.
    let failures = record.phases[0].summary["failures"].as_array().unwrap();
    assert_eq!(failures.len(), 1);
}
