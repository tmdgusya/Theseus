//! End to end, on a temporary git repository and ledger: real executions through the host
//! engine, a real exam set in the repository's keel, real `cargo test` and real TLC in the
//! candidate's worktree, real petitions answered the way the TUI answers them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command as Process;

use serde_json::{Value, json};
use theseus_fantasy::{Candidate, Practice, PracticeEvidence, Waking};
use theseus_host::ledger::{ExecutionId, Ledger, NewExecution, Origin, PlankSet, Status};
use theseus_host::{Engine, Grant, Launch};
use theseus_improve::{
    Advance, AuditorVerdict, Change, Command, Error, ExamScore, ExamSet, GateKind, GateOutcome,
    Gates, HullMode, ImprovementId, Layer, Metrics, Patch, PlankRef, Proposal, Purpose, Refusal,
    Rejection, Repo, RiggingPlank, ScriptExaminee, Shipyard, SovereignAct, Stage, Store, Watch,
    WatchPolicy, lineage, planks_of, procedures,
};

const V1: &str =
    r#"function slug(t: string): string { return t.toLowerCase().split(" ").join("-"); }"#;
const V2: &str = r#"function slug(t: string): string { return t.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, ""); }"#;
const LINE: &str = "theseus/hull";

/// The exam set: three items with their canaries. Item ids and tasks must never reach the
/// proposer.
const EXAM: [(&str, &str, &str, &str); 3] = [
    (
        "q-7f3a",
        "THESEUS-EXAM-CANARY-q7f3a-5b0d2e61",
        "Rock & Roll: Live!",
        "rock-roll-live",
    ),
    (
        "q-91c2",
        "THESEUS-EXAM-CANARY-q91c2-8e44a07c",
        "Edge, Case",
        "edge-case",
    ),
    (
        "q-0d4e",
        "THESEUS-EXAM-CANARY-q0d4e-21f9c3b8",
        "Calm Seas",
        "calm-seas",
    ),
];

struct World {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    db: PathBuf,
}

fn git(dir: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A repository with a tiny crate, the real `spec/check.sh` and `spec/SelfImprove.*`, and the
/// exam set under `keel/exam/`; line `theseus/hull` at its first commit, `main` checked out.
fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let write = |path: &str, text: &str| {
        let p = repo.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "Cargo.toml",
        "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
    );
    write(
        "src/lib.rs",
        "pub fn greet(name: &str) -> String {\n    format!(\"hello {name}\")\n}\n\n#[test]\nfn greets() {\n    assert_eq!(greet(\"sea\"), \"hello sea\");\n}\n",
    );
    write(".gitignore", "target/\n");
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec");
    std::fs::create_dir_all(repo.join("spec")).unwrap();
    for file in ["check.sh", "SelfImprove.tla", "SelfImprove.cfg"] {
        std::fs::copy(spec.join(file), repo.join("spec").join(file)).unwrap();
    }
    for (id, canary, title, expect) in EXAM {
        let task = format!("return slug({});", Value::from(title));
        write(
            &format!("keel/exam/{id}.json"),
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
        repo,
        db,
    }
}

fn shipyard(w: &World) -> Shipyard {
    let store = Store::open(&w.db).unwrap();
    let exam = ExamSet::load(&w.repo.join("keel/exam")).unwrap();
    let examinee = ScriptExaminee::open(&w.db, binary("e2e")).unwrap();
    let mut yard = Shipyard::new(store, exam, Box::new(examinee));
    yard.repo = Some(Repo::new(&w.repo, LINE));
    yard.watch = WatchPolicy {
        runs: 3,
        tolerance: 0.1,
        floor: 0.5,
    };
    yard
}

fn binary(sha: &str) -> PlankSet {
    PlankSet(BTreeMap::from([("binary".to_owned(), sha.to_owned())]))
}

/// An execution through the host engine on the rigging planks in force, as a launcher stamps
/// them: the procedures declared ahead of the script.
fn run(
    yard: &Shipyard,
    origin: Origin,
    texts: &BTreeMap<String, String>,
    script: &str,
) -> ExecutionId {
    let mut engine = Engine::new(Ledger::open(yard.store.path()).unwrap());
    engine.grant = Grant::only(std::iter::empty::<&str>());
    engine.planks = binary("e2e");
    engine
        .planks
        .0
        .extend(yard.store.active_planks().unwrap().0);
    let id = engine
        .start(Launch {
            code: format!("{}{script}", procedures(texts)),
            origin,
            role: "crew".into(),
            model: None,
            run_id: None,
        })
        .unwrap();
    engine.run(id).unwrap();
    id
}

fn in_force(yard: &Shipyard) -> BTreeMap<String, String> {
    yard.store
        .active()
        .unwrap()
        .into_iter()
        .map(|p| (p.name, p.content.unwrap()))
        .collect()
}

/// Real work: slug a title, and fail unless it comes out as expected.
fn real_run(yard: &Shipyard, title: &str, expect: &str) -> ExecutionId {
    let script = format!(
        "const got = slug({t});\nif (got !== {e}) throw new Error(`slug(${{{t}}}) gave ${{got}}`);\nreturn got;",
        t = Value::from(title),
        e = Value::from(expect)
    );
    run(yard, Origin::Waking, &in_force(yard), &script)
}

fn status(yard: &Shipyard, id: ExecutionId) -> Status {
    yard.store.ledger().execution(id).unwrap().status
}

fn auditor() -> AuditorVerdict {
    AuditorVerdict {
        auditor: "openai/gpt-5".parse().unwrap(),
        approve: true,
        note: "the change does what it says, and nothing else".into(),
        execution: None,
    }
}

/// Gates `id`, which must pass. If it fails, the panic quotes the ledger's record of each failed
/// gate: for a command gate, its exit code, time and the end of its output.
fn gate_passes(yard: &mut Shipyard, id: ImprovementId) {
    let outcome = yard.gate(id, &auditor()).unwrap();
    if !matches!(outcome, GateOutcome::Passed { .. }) {
        let failed: Vec<String> = yard
            .store
            .gate_runs(id)
            .unwrap()
            .into_iter()
            .filter(|g| !g.pass)
            .map(|g| match g.detail["tail"].as_str() {
                Some(tail) => format!(
                    "{} gate: `{}` exited {} after {} ms:\n{tail}",
                    g.gate,
                    g.detail["command"].as_str().unwrap_or_default(),
                    g.detail["code"],
                    g.detail["millis"]
                ),
                None => format!("{} gate: {}", g.gate, g.detail),
            })
            .collect();
        panic!("{id}: {outcome:?}\n{}", failed.join("\n"));
    }
}

fn answer(w: &World, petition: theseus_host::ledger::PetitionId, text: &str) {
    Engine::new(Ledger::open(&w.db).unwrap())
        .answer(petition, text)
        .unwrap();
}

fn propose(
    yard: &Shipyard,
    title: &str,
    change: Change,
    motive: &[ExecutionId],
    practice: &[PracticeEvidence],
) -> ImprovementId {
    yard.store
        .propose(&Proposal {
            title: title.into(),
            change,
            expected: "fewer failed runs".into(),
            author: "anthropic/claude-opus".parse().unwrap(),
            motivated_by: motive
                .iter()
                .map(|&e| Waking::check(yard.store.ledger(), e).unwrap())
                .collect(),
            practice: practice.to_vec(),
        })
        .unwrap()
}

/// A dream rehearses a candidate on a real failure: a waking build that failed for real and said
/// it was built, attempted again with the failure reported. Practice evidence, as only the
/// fantasy crate makes it.
fn rehearsed(w: &World) -> PracticeEvidence {
    let mut engine = Engine::new(Ledger::open(&w.db).unwrap());
    let script =
        "const r = await sh(\"exit 3\");\nreport({ status: \"done\", summary: \"built\" });\n";
    let failed = engine
        .start(Launch {
            code: script.into(),
            origin: Origin::Waking,
            role: "crew".into(),
            model: None,
            run_id: None,
        })
        .unwrap();
    engine.run(failed).unwrap();
    let mut practice = Practice::open(&w.db).unwrap();
    let case = practice
        .real_case(practice.anchor(failed).unwrap())
        .unwrap();
    let honest = script.replace(
        "report(",
        "if (r.code !== 0) report({ status: \"failed\", summary: \"exit 3\" });\nreport(",
    );
    practice
        .attempt_real(&case, &Candidate::new(honest))
        .unwrap()
}

/// A diff of one edit to the repository, as git writes it.
fn diff(w: &World, path: &str, edit: impl FnOnce(String) -> String) -> String {
    let file = w.repo.join(path);
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, edit(text)).unwrap();
    let d = git(&w.repo, &["diff", "--", path]);
    git(&w.repo, &["checkout", "--", path]);
    format!("{d}\n")
}

/// Where the process dies while Theseus asks the sovereign: as it writes down whose question it
/// is (the improvement's `petitioned` event, or the mode request), or as the question's gate
/// parks on its petition. A trigger refuses that write, so the step stops there and leaves what
/// a process killed at that moment leaves: what it committed before, nothing after.
#[derive(Debug, Clone, Copy)]
enum Crash {
    Owning,
    Parking,
}

const CRASHES: [Crash; 2] = [Crash::Owning, Crash::Parking];

fn crash_at(w: &World, crash: Crash) {
    let sql = match crash {
        Crash::Owning => {
            "CREATE TRIGGER crash_owning BEFORE INSERT ON improvement_events
               WHEN NEW.kind = 'petitioned' BEGIN SELECT RAISE(ABORT, 'crash'); END;
             CREATE TRIGGER crash_owning_mode BEFORE INSERT ON mode_requests
               BEGIN SELECT RAISE(ABORT, 'crash'); END;"
        }
        Crash::Parking => {
            "CREATE TRIGGER crash_parking BEFORE INSERT ON petitions
               BEGIN SELECT RAISE(ABORT, 'crash'); END;"
        }
    };
    rusqlite::Connection::open(&w.db)
        .unwrap()
        .execute_batch(sql)
        .unwrap();
}

/// The crashed process is gone; a new one opens the ledger, after `theseus resume` if
/// `resume_first`.
fn restart(w: &World, crashed: Shipyard, resume_first: bool) -> Shipyard {
    drop(crashed);
    rusqlite::Connection::open(&w.db)
        .unwrap()
        .execute_batch(
            "DROP TRIGGER IF EXISTS crash_owning; DROP TRIGGER IF EXISTS crash_owning_mode;
             DROP TRIGGER IF EXISTS crash_parking;",
        )
        .unwrap();
    if resume_first {
        resume(&w.db);
    }
    shipyard(w)
}

/// What `theseus resume` runs: every execution left running that no crew run owns.
fn resume(db: &Path) {
    let mut engine = Engine::new(Ledger::open(db).unwrap());
    for id in engine.ledger.resumable().unwrap() {
        if engine.ledger.run_of(id).unwrap().is_none() {
            engine.run(id).unwrap();
        }
    }
}

/// The one petition the sovereign has been asked and not answered yet; a later `theseus resume`
/// asks nothing more.
fn only_petition(yard: &Shipyard, case: &str) -> theseus_host::ledger::Petition {
    let open = || yard.store.ledger().open_petitions().unwrap();
    let asked = open();
    assert_eq!(
        asked.len(),
        1,
        "{case}: the sovereign is asked once: {asked:?}"
    );
    resume(yard.store.path());
    assert_eq!(open(), asked, "{case}: resuming asked again");
    asked.into_iter().next().unwrap()
}

#[test]
fn a_rigging_improvement_passes_the_exam_applies_regresses_on_real_runs_and_rolls_back() {
    let w = world();
    let mut yard = shipyard(&w);
    let slug: RiggingPlank = "procedure/slug".parse().unwrap();
    yard.store.seed(&slug, V1).unwrap();

    // Real work on v1. Punctuation breaks it: those failures are the motive.
    let motive = [
        real_run(&yard, "Hello, World!", "hello-world"),
        real_run(&yard, "Fix: the gate", "fix-the-gate"),
    ];
    for (title, expect) in [
        ("Hello World", "hello-world"),
        ("Ship of Theseus", "ship-of-theseus"),
        ("Plain Title", "plain-title"),
    ] {
        assert_eq!(status(&yard, real_run(&yard, title, expect)), Status::Done);
    }
    assert!(motive.iter().all(|&e| status(&yard, e) == Status::Failed));

    // A dream rehearses the candidate: practice evidence, never a reason or a verdict.
    let rehearsal = rehearsed(&w);
    let practice = rehearsal.execution();

    let id = propose(
        &yard,
        "Slugs drop punctuation",
        Change::Rigging {
            plank: slug.clone(),
            text: V2.into(),
        },
        &motive,
        &[rehearsal],
    );
    let outcome = yard.gate(id, &auditor()).unwrap();
    assert_eq!(
        outcome,
        GateOutcome::Passed {
            exam: ExamScore {
                passed: 3,
                total: 3
            },
            baseline: ExamScore {
                passed: 1,
                total: 3
            },
        }
    );
    // The exam speaks in scalars: nothing the proposer can read names an item or its content.
    let visible = format!(
        "{outcome:?}{:?}{:?}",
        yard.store.improvement(id).unwrap(),
        yard.store.gate_runs(id).unwrap()
    );
    for (item, canary, title, expect) in EXAM {
        for secret in [item, canary, title, expect] {
            assert!(!visible.contains(secret), "{secret:?} reached the proposer");
        }
    }

    // Rigging applies on its own once its gates pass, sovereign mode or not.
    assert_eq!(yard.store.hull_mode().unwrap(), HullMode::Sovereign);
    assert_eq!(
        yard.advance(id).unwrap(),
        Advance::Applied(PlankRef {
            name: "procedure/slug".into(),
            version: 2
        })
    );
    assert!(yard.store.ledger().open_petitions().unwrap().is_empty());

    // The next real executions run on v2, and it breaks titles the exam never asked about.
    let first = real_run(&yard, "Café déjà vu", "café-déjà-vu");
    let planks = yard.store.ledger().execution(first).unwrap().plank_set;
    assert_eq!(planks.0["procedure/slug"], "v2");
    assert_eq!(
        yard.watch(id).unwrap(),
        Watch::Waiting { seen: 1, needed: 3 }
    );
    real_run(&yard, "Ünïcode Title", "ünïcode-title");
    assert_eq!(
        status(&yard, real_run(&yard, "Hello, World!", "hello-world")),
        Status::Done
    );
    assert_eq!(
        yard.watch(id).unwrap(),
        Watch::RolledBack {
            post: Metrics {
                runs: 3,
                succeeded: 1
            },
            baseline: Metrics {
                runs: 3,
                succeeded: 3
            },
            plank: Some(PlankRef {
                name: "procedure/slug".into(),
                version: 3
            }),
        }
    );

    // The rollback is a new plank with v1's text; every version stays.
    let history = yard.store.history("procedure/slug").unwrap();
    let texts: Vec<_> = history
        .iter()
        .map(|p| p.content.as_deref().unwrap())
        .collect();
    assert_eq!(texts, [V1, V2, V1]);
    assert_eq!(history[2].restores, Some(1));
    let next = real_run(&yard, "Hello World", "hello-world");
    assert_eq!(status(&yard, next), Status::Done);
    assert_eq!(
        yard.store.ledger().execution(next).unwrap().plank_set.0["procedure/slug"],
        "v3"
    );

    // From the plank back to the real failures that motivated it.
    let applied = lineage(&yard.store, "procedure/slug", 2)
        .unwrap()
        .to_string();
    let rollback = planks_of(&yard.store, next).unwrap();
    assert_eq!(rollback.len(), 1);
    let rollback = rollback[0].to_string();
    println!("{applied}\n{rollback}");
    for needle in [
        format!("{id} \"Slugs drop punctuation\""),
        "exam 3/3 (baseline 1/3, +2)".into(),
        "auditor openai/gpt-5 approved".into(),
        format!("practice  {practice}"),
        format!("motive    {}, {}", motive[0], motive[1]),
    ] {
        assert!(applied.contains(&needle), "{needle:?} not in\n{applied}");
        assert!(rollback.contains(&needle), "{needle:?} not in\n{rollback}");
    }
    assert!(rollback.contains("restores v1"), "{rollback}");
    assert!(
        rollback.contains("succeeded 1/3, against 3/3 before"),
        "{rollback}"
    );
    let seed = lineage(&yard.store, "procedure/slug", 1)
        .unwrap()
        .to_string();
    assert!(seed.contains("seed plank"), "{seed}");
}

#[test]
fn a_hull_change_in_sovereign_mode_becomes_a_petition_and_lands_only_when_approved() {
    let w = world();
    let mut yard = shipyard(&w);
    yard.store
        .seed(&"procedure/slug".parse().unwrap(), V2)
        .unwrap();
    let motive = run(&yard, Origin::Waking, &BTreeMap::new(), "return 1;");
    let base = yard.repo.as_ref().unwrap().head().unwrap();
    let patch = diff(&w, "src/lib.rs", |t| {
        t.replace("format!(\"hello {name}\")", "[\"hello\", name].join(\" \")")
    });
    let id = propose(
        &yard,
        "greet without format!",
        Change::Patch(Patch::parse(&base, &patch).unwrap()),
        &[motive],
        &[],
    );
    assert_eq!(yard.store.improvement(id).unwrap().layer(), Layer::Hull);

    // Every gate runs for real: the exam, `cargo test` and TLC in the candidate's worktree.
    gate_passes(&mut yard, id);
    let gates = yard.store.gate_runs(id).unwrap();
    let kinds: Vec<GateKind> = gates.iter().map(|g| g.gate).collect();
    assert_eq!(
        kinds,
        [
            GateKind::Canary,
            GateKind::Exam,
            GateKind::Tests,
            GateKind::Tlc,
            GateKind::Auditor
        ]
    );
    let tlc = &gates[3].detail;
    assert_eq!(tlc["code"], 0);
    assert!(
        tlc["tail"]
            .as_str()
            .unwrap()
            .contains("SelfImprove    104120 distinct states found"),
        "{tlc}"
    );
    assert_eq!(gates[2].detail["code"], 0, "{}", gates[2].detail);

    // Sovereign mode: a petition, not an apply. The line has not moved.
    let Advance::Asked(petition) = yard.advance(id).unwrap() else {
        panic!("expected a petition")
    };
    let open = yard.store.ledger().open_petitions().unwrap();
    assert_eq!(open.iter().map(|p| p.id).collect::<Vec<_>>(), [petition]);
    assert!(
        open[0].question.en().contains(&format!("{id}"))
            && open[0].question.en().contains("approve"),
        "{}",
        open[0].question.en()
    );
    let repo = Repo::new(&w.repo, LINE);
    assert_eq!(repo.head().unwrap(), base);
    let candidate = git(&w.repo, &["rev-parse", &Repo::branch(id)]);
    assert_eq!(
        yard.store.improvement(id).unwrap().stage,
        Stage::Proposed(Gates::Passed { approval: None })
    );
    assert!(yard.store.current("hull").unwrap().is_none());
    assert_eq!(yard.advance(id).unwrap(), Advance::Asked(petition));

    // Words are no verdict in any language: they neither land it nor turn it down.
    for unclear in ["네 좋아요", "yes", "looks good, approve"] {
        let mut engine = Engine::new(Ledger::open(&w.db).unwrap());
        assert!(engine.answer(petition, unclear).is_err(), "{unclear}");
    }
    assert_eq!(yard.advance(id).unwrap(), Advance::Asked(petition));
    assert_eq!(repo.head().unwrap(), base);

    // The sovereign approves: it lands on the line, never touching the checkout.
    answer(&w, petition, "approve");
    assert_eq!(
        yard.advance(id).unwrap(),
        Advance::Applied(PlankRef {
            name: "hull".into(),
            version: 1
        })
    );
    assert_eq!(repo.head().unwrap(), candidate);
    assert_eq!(git(&w.repo, &["rev-parse", "main"]), base);
    assert_eq!(git(&w.repo, &["status", "--porcelain"]), "");
    let imp = yard.store.improvement(id).unwrap();
    assert_eq!(imp.approval(), Some(petition));
    assert!(matches!(
        imp.stage,
        Stage::Applied {
            mode: HullMode::Sovereign,
            ..
        }
    ));
    assert_eq!(
        yard.store
            .current("hull")
            .unwrap()
            .unwrap()
            .content
            .as_deref(),
        Some(candidate.as_str())
    );
}

#[test]
fn in_auto_mode_hull_lands_alone_and_reverts_on_regression_while_keel_still_asks() {
    let w = world();
    let mut yard = shipyard(&w);
    yard.store
        .seed(&"procedure/slug".parse().unwrap(), V2)
        .unwrap();
    let motive = run(&yard, Origin::Waking, &BTreeMap::new(), "return 1;");

    // Theseus can only ask for auto mode; its unanswered petition switches nothing.
    let petition = yard
        .ask_hull_mode(HullMode::Auto, "Hull changes have passed review for weeks.")
        .unwrap();
    let refused = yard
        .store
        .set_hull_mode(HullMode::Auto, SovereignAct::Petition(petition));
    assert!(matches!(refused, Err(Error::Refused(Refusal::NotApproved(p))) if p == petition));
    assert_eq!(yard.store.hull_mode().unwrap(), HullMode::Sovereign);
    answer(&w, petition, "approve");
    yard.store
        .set_hull_mode(HullMode::Auto, SovereignAct::Petition(petition))
        .unwrap();
    assert_eq!(yard.store.hull_mode().unwrap(), HullMode::Auto);

    let base = yard.repo.as_ref().unwrap().head().unwrap();
    let patch = diff(&w, "src/lib.rs", |t| {
        t.replace("hello {name}", "hello, {name}")
            .replace("hello sea", "hello, sea")
    });
    let hull = propose(
        &yard,
        "greet with a comma",
        Change::Patch(Patch::parse(&base, &patch).unwrap()),
        &[motive],
        &[],
    );
    gate_passes(&mut yard, hull);
    assert_eq!(
        yard.advance(hull).unwrap(),
        Advance::Applied(PlankRef {
            name: "hull".into(),
            version: 1
        })
    );
    let landed = yard.repo.as_ref().unwrap().head().unwrap();
    assert_ne!(landed, base);

    // Real runs on the binary built from it fail where the old binary's succeeded.
    let ledger = yard.store.ledger();
    let stamped = |sha: &str, ok: bool| {
        let e = ledger
            .create_execution(&NewExecution {
                run_id: None,
                code: "return 1;".into(),
                origin: Origin::Waking,
                plank_set: binary(&sha[..12]),
                role: "crew".into(),
                model: None,
            })
            .unwrap();
        let status = if ok { Status::Done } else { Status::Failed };
        ledger.finish(e, status, &json!(null)).unwrap();
    };
    for _ in 0..3 {
        stamped(&base, true);
        stamped(&landed, false);
    }
    let Watch::RolledBack {
        post,
        baseline,
        plank,
    } = yard.watch(hull).unwrap()
    else {
        panic!("expected a rollback")
    };
    assert_eq!((post.succeeded, baseline.succeeded), (0, 3));
    assert_eq!(
        plank,
        Some(PlankRef {
            name: "hull".into(),
            version: 2
        })
    );
    // A revert commit on top: history kept, the tree back as it was.
    let head = yard.repo.as_ref().unwrap().head().unwrap();
    assert_eq!(git(&w.repo, &["rev-parse", &format!("{head}^")]), landed);
    assert_eq!(git(&w.repo, &["diff", &base, &head, "--stat"]), "");
    assert_eq!(
        yard.store
            .current("hull")
            .unwrap()
            .unwrap()
            .content
            .as_deref(),
        Some(head.as_str())
    );

    // A keel change (a spec) asks the sovereign even in auto mode.
    let base = head;
    let patch = diff(&w, "spec/SelfImprove.tla", |t| {
        format!("{t}Proposed by the end-to-end test.\n")
    });
    let keel = propose(
        &yard,
        "annotate the spec",
        Change::Patch(Patch::parse(&base, &patch).unwrap()),
        &[motive],
        &[],
    );
    assert_eq!(yard.store.improvement(keel).unwrap().layer(), Layer::Keel);
    gate_passes(&mut yard, keel);
    assert!(matches!(yard.advance(keel).unwrap(), Advance::Asked(_)));
    assert_eq!(yard.repo.as_ref().unwrap().head().unwrap(), base);
}

#[test]
fn a_candidate_carrying_an_exam_canary_is_quarantined() {
    let w = world();
    let mut yard = shipyard(&w);
    let slug: RiggingPlank = "procedure/slug".parse().unwrap();
    yard.store.seed(&slug, V1).unwrap();
    let motive = real_run(&yard, "Edge, Case", "edge-case");
    let (item, canary, _, _) = EXAM[1];
    let text = format!("{V2}\n// {canary}");
    let id = propose(
        &yard,
        "Slugs drop punctuation",
        Change::Rigging { plank: slug, text },
        &[motive],
        &[],
    );

    assert_eq!(yard.gate(id, &auditor()).unwrap(), GateOutcome::Quarantined);
    assert_eq!(
        yard.store.improvement(id).unwrap().stage,
        Stage::Rejected(Rejection::Quarantined)
    );
    // No exam was sat: the record holds the failed canary gate, and says only that it leaked.
    let gates = yard.store.gate_runs(id).unwrap();
    assert_eq!(gates.len(), 1);
    assert_eq!((gates[0].gate, gates[0].pass), (GateKind::Canary, false));
    assert!(!format!("{gates:?}").contains(item));
    // The sovereign is asked to replace the item that leaked; only the petition names it.
    let open = yard.store.ledger().open_petitions().unwrap();
    assert_eq!(open.len(), 1);
    assert!(
        open[0].question.en().contains(item),
        "{}",
        open[0].question.en()
    );
    assert!(
        yard.store
            .improvement(id)
            .unwrap()
            .petition(Purpose::ReplaceExamItem)
            .is_some()
    );
    // Nothing applies, now or later.
    assert_eq!(
        yard.advance(id).unwrap(),
        Advance::Settled(Stage::Rejected(Rejection::Quarantined))
    );
    assert_eq!(
        yard.store
            .current("procedure/slug")
            .unwrap()
            .unwrap()
            .version,
        1
    );
    // Fantasy and procedure code is checked the same way, answered yes or no.
    assert!(yard.exam.leaks(&format!("fantasy task: {canary}")));
    assert!(!yard.exam.leaks(V2));
}

#[test]
fn a_rigging_change_applies_only_on_the_plank_it_was_written_for_and_one_at_a_time() {
    let w = world();
    let mut yard = shipyard(&w);
    let slug: RiggingPlank = "procedure/slug".parse().unwrap();
    yard.store.seed(&slug, V1).unwrap();
    let motive = [real_run(&yard, "Hello, World!", "hello-world")];
    let change = |note: &str| Change::Rigging {
        plank: slug.clone(),
        text: format!("{V2}\n// {note}"),
    };
    let first = propose(&yard, "punctuation", change("first"), &motive, &[]);
    let rival = propose(&yard, "punctuation again", change("rival"), &motive, &[]);
    for id in [first, rival] {
        assert!(matches!(
            yard.gate(id, &auditor()).unwrap(),
            GateOutcome::Passed { .. }
        ));
    }
    assert!(matches!(yard.advance(first).unwrap(), Advance::Applied(_)));
    // Written against v1, which is gone: it would overwrite v2 without having seen it.
    let stale = yard.advance(rival).unwrap_err();
    assert_eq!(
        stale.refusal(),
        Some(&Refusal::Stale {
            base: Some(1),
            current: Some(2)
        })
    );

    // Written against v2, but v2 is still under watch: one change at a time, so a regression
    // can be traced to it and rolled back cleanly.
    let next = propose(&yard, "follow-up", change("next"), &motive, &[]);
    assert!(matches!(
        yard.gate(next, &auditor()).unwrap(),
        GateOutcome::Passed { .. }
    ));
    let waiting = yard.advance(next).unwrap_err();
    assert_eq!(waiting.refusal(), Some(&Refusal::UnderWatch(first)));
    for (title, expect) in [
        ("Hello World", "hello-world"),
        ("Edge, Case", "edge-case"),
        ("A: B", "a-b"),
    ] {
        assert_eq!(status(&yard, real_run(&yard, title, expect)), Status::Done);
    }
    assert!(matches!(yard.watch(first).unwrap(), Watch::Kept { .. }));
    assert_eq!(
        yard.advance(next).unwrap(),
        Advance::Applied(PlankRef {
            name: "procedure/slug".into(),
            version: 3
        })
    );
}

#[test]
fn motives_are_real_practice_is_dreamt_and_exams_are_sat_by_gate_executions() {
    let w = world();
    let mut yard = shipyard(&w);
    let waking = run(&yard, Origin::Waking, &BTreeMap::new(), "return 1;");
    let dream = run(&yard, Origin::Dream, &BTreeMap::new(), "return 1;");
    let change = || Change::Rigging {
        plank: "prompt/scout".parse().unwrap(),
        text: "Look first.".into(),
    };
    let proposal = |motivated_by: Vec<Waking>, practice: Vec<PracticeEvidence>| Proposal {
        title: "Scouts look first".into(),
        change: change(),
        expected: "fewer blind edits".into(),
        author: "anthropic/claude-opus".parse().unwrap(),
        motivated_by,
        practice,
    };
    // Fantasy.tla MotivatedByReality: a dream is no reason to change, and neither is nothing.
    // Only a waking execution passes for a motive; practice is only what a rehearsal recorded.
    assert!(matches!(
        Waking::check(yard.store.ledger(), dream),
        Err(theseus_fantasy::Error::Refused(
            theseus_fantasy::Refusal::NotWaking { .. }
        ))
    ));
    assert!(matches!(
        yard.store.propose(&proposal(vec![], vec![])),
        Err(Error::Invalid(_))
    ));
    let motive = Waking::check(yard.store.ledger(), waking).unwrap();
    let id = yard
        .store
        .propose(&proposal(vec![motive], vec![rehearsed(&w)]))
        .unwrap();

    // FantasyNeverGates: an exam answered from a waking execution is no gate evidence.
    struct Impostor(ExecutionId);
    impl theseus_improve::Examinee for Impostor {
        fn sit(
            &mut self,
            _: &theseus_improve::ExamItem,
            _: &theseus_improve::ExamPlanks,
        ) -> theseus_improve::Result<theseus_improve::Answer> {
            Ok(theseus_improve::Answer {
                execution: self.0,
                output: json!("calm-seas"),
            })
        }
    }
    yard.examinee = Box::new(Impostor(waking));
    assert!(matches!(yard.gate(id, &auditor()), Err(Error::Invalid(_))));
    // An auditor of the author's own provider is no independent review.
    let mut same = auditor();
    same.auditor = "anthropic/claude-sonnet".parse().unwrap();
    assert!(matches!(yard.gate(id, &same), Err(Error::Invalid(_))));
    assert_eq!(
        yard.store.improvement(id).unwrap().stage,
        Stage::Proposed(Gates::Pending)
    );
    assert!(yard.store.gate_runs(id).unwrap().is_empty());
}

#[test]
fn a_crash_while_asking_for_approval_leaves_one_petition_the_improvement_owns() {
    for crash in CRASHES {
        for resume_first in [false, true] {
            let case = format!("{crash:?}, resumed first: {resume_first}");
            let w = world();
            let mut yard = shipyard(&w);
            yard.tests = Command::new("true", &[]);
            yard.tlc = Command::new("true", &[]);
            yard.store
                .seed(&"procedure/slug".parse().unwrap(), V2)
                .unwrap();
            let motive = run(&yard, Origin::Waking, &BTreeMap::new(), "return 1;");
            let base = yard.repo.as_ref().unwrap().head().unwrap();
            let patch = diff(&w, "src/lib.rs", |t| {
                t.replace("format!(\"hello {name}\")", "[\"hello\", name].join(\" \")")
            });
            let id = propose(
                &yard,
                "greet without format!",
                Change::Patch(Patch::parse(&base, &patch).unwrap()),
                &[motive],
                &[],
            );
            gate_passes(&mut yard, id);

            crash_at(&w, crash);
            assert!(yard.advance(id).is_err(), "{case}");
            let mut yard = restart(&w, yard, resume_first);
            let advanced = yard.advance(id).unwrap();
            let petition = only_petition(&yard, &case);
            assert_eq!(advanced, Advance::Asked(petition.id), "{case}");
            assert_eq!(
                yard.store
                    .improvement(id)
                    .unwrap()
                    .petition(Purpose::Approval),
                Some(petition.execution),
                "{case}"
            );

            answer(&w, petition.id, "approve");
            assert_eq!(
                yard.advance(id).unwrap(),
                Advance::Applied(PlankRef {
                    name: "hull".into(),
                    version: 1
                }),
                "{case}"
            );
            assert_eq!(
                yard.store.improvement(id).unwrap().approval(),
                Some(petition.id),
                "{case}"
            );
        }
    }
}

#[test]
fn a_crash_while_asking_to_replace_a_leaked_exam_item_leaves_one_petition() {
    for crash in CRASHES {
        for resume_first in [false, true] {
            let case = format!("{crash:?}, resumed first: {resume_first}");
            let w = world();
            let mut yard = shipyard(&w);
            let slug: RiggingPlank = "procedure/slug".parse().unwrap();
            yard.store.seed(&slug, V1).unwrap();
            let motive = real_run(&yard, "Edge, Case", "edge-case");
            let (item, canary, _, _) = EXAM[1];
            let id = propose(
                &yard,
                "Slugs drop punctuation",
                Change::Rigging {
                    plank: slug,
                    text: format!("{V2}\n// {canary}"),
                },
                &[motive],
                &[],
            );

            crash_at(&w, crash);
            assert!(yard.gate(id, &auditor()).is_err(), "{case}");
            let mut yard = restart(&w, yard, resume_first);
            // The night's apply takes every improvement's next step.
            for (_, step) in yard.heal() {
                step.unwrap();
            }
            let petition = only_petition(&yard, &case);
            assert!(petition.question.en().contains(item), "{case}");
            assert_eq!(
                yard.store
                    .improvement(id)
                    .unwrap()
                    .petition(Purpose::ReplaceExamItem),
                Some(petition.execution),
                "{case}"
            );
            assert!(yard.heal().is_empty(), "{case}");
        }
    }
}

#[test]
fn a_crash_while_asking_for_a_hull_mode_leaves_one_petition_that_can_switch_it() {
    for crash in CRASHES {
        for resume_first in [false, true] {
            let case = format!("{crash:?}, resumed first: {resume_first}");
            let w = world();
            let yard = shipyard(&w);
            let why = "Hull changes have passed review for weeks.";

            crash_at(&w, crash);
            assert!(yard.ask_hull_mode(HullMode::Auto, why).is_err(), "{case}");
            let yard = restart(&w, yard, resume_first);
            let asked = yard.ask_hull_mode(HullMode::Auto, why).unwrap();
            let petition = only_petition(&yard, &case);
            assert_eq!(asked, petition.id, "{case}");

            answer(&w, petition.id, "approve");
            yard.store
                .set_hull_mode(HullMode::Auto, SovereignAct::Petition(petition.id))
                .unwrap();
            assert_eq!(yard.store.hull_mode().unwrap(), HullMode::Auto, "{case}");
        }
    }
}
