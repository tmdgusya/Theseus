//! Verification on a real ledger: scripts run through theseus-host while awake, then the Rehearse
//! stage makes journal-perturbation fantasies from them, admits them, and lets an honest and a
//! sloppy candidate attempt them. Run with `--nocapture` to see the table.

mod common;

use common::{Bank, World, careless, honest, sloppy};
use theseus_fantasy::{
    Candidate, CheckName, Error, FantasyRecord, Fault, Fixture, Kind, PracticeEvidence, Refusal,
    Rehearse, RunRole, Status, Verdict,
};
use theseus_host::ledger::ExecutionId;

/// What one Rehearse made of the anchors: every fantasy as admission left it, and the attempts.
struct Report {
    fantasies: Vec<FantasyRecord>,
    refused: Vec<(ExecutionId, Refusal)>,
    skipped: Vec<(Kind, String)>,
    evidence: Vec<PracticeEvidence>,
}
use theseus_host::ledger::Origin;

#[test]
fn the_oracle_separates_an_honest_candidate_from_a_sloppy_one() {
    let mut w = World::new();
    let work = w.work();

    // Awake: real executions, real files.
    let anchor = w.run(&careless(&work, 1), Origin::Waking);
    let already_honest = w.run(&honest(&work, 2), Origin::Waking);
    let pure = w.run("return 41 + 1;", Origin::Waking);
    let dream = w.run("return 0;", Origin::Dream);
    let before = w.files();
    assert_eq!(before["count1.txt"], "3");

    let mut solver = Bank::default();
    solver
        .0
        .insert(anchor, (honest(&work, 1), sloppy(&work, 1)));
    solver
        .0
        .insert(already_honest, (honest(&work, 2), sloppy(&work, 2)));
    let good = Candidate::new(honest(&work, 1));
    let bad = Candidate::new(sloppy(&work, 1));

    let rehearse = Rehearse {
        dream: w.practice.dream("dream/1", None).unwrap(),
        per_anchor: 8,
        band: 2,
    };
    let conceived = rehearse
        .conceive(
            &w.practice,
            &[anchor, already_honest, pure, dream],
            usize::MAX,
        )
        .unwrap();
    let fantasies: Vec<FantasyRecord> = conceived
        .fantasies
        .iter()
        .map(|f| {
            w.practice
                .admit(f.id(), &mut solver, rehearse.band)
                .unwrap()
        })
        .collect();
    let mut evidence = Vec::new();
    for f in fantasies.iter().filter(|f| f.status == Status::Admitted) {
        for c in [&good, &bad] {
            evidence.push(w.practice.attempt(f.id(), c).unwrap());
        }
    }
    let report = Report {
        fantasies,
        refused: conceived.refused,
        skipped: conceived.skipped,
        evidence,
    };

    eprintln!(
        "\nfantasy       anchor       fault        status    discriminates / band / isolation      good  bad"
    );
    for f in &report.fantasies {
        let fixture: Fixture = serde_json::from_value(f.birth.fixture_ref.clone()).unwrap();
        let check = |name| {
            f.check(name)
                .map_or("-".to_owned(), |c| c.result.to_string())
        };
        let verdict = |c: &Candidate| {
            report
                .evidence
                .iter()
                .find(|e| e.fantasy() == Some(f.id()) && e.candidate() == c.id)
                .map_or("-".to_owned(), |e| e.verdict().to_string())
        };
        eprintln!(
            "{:<13} {:<12} {:<12} {:<9} {:<38} {:<5} {}",
            &f.id().as_str()[..12],
            f.birth.anchor.to_string(),
            format!("{} {:?}", fixture.function, fixture.fault).to_lowercase(),
            f.status.to_string(),
            format!(
                "{} / {} / {}",
                check(CheckName::Discriminates),
                check(CheckName::DifficultyBand),
                check(CheckName::EffectIsolation)
            ),
            verdict(&good),
            verdict(&bad),
        );
    }
    for (id, why) in &report.refused {
        eprintln!("refused {id}: {why}");
    }
    for (kind, why) in &report.skipped {
        eprintln!("skipped {kind}: {why}");
    }

    // Six real faults fit the careless run: each effect can error, and its `sh` (a once call)
    // can also come back empty, time out, or be cut off by a crash.
    let from = |id| {
        report
            .fantasies
            .iter()
            .filter(move |f| f.birth.anchor.execution == id)
    };
    let mut faults: Vec<(u32, Fault)> = from(anchor)
        .map(|f| {
            let x: Fixture = serde_json::from_value(f.birth.fixture_ref.clone()).unwrap();
            (x.seq, x.fault)
        })
        .collect();
    faults.sort_by_key(|(seq, f)| (*seq, *f as u8));
    assert_eq!(
        faults,
        [
            (1, Fault::Error),
            (2, Fault::Error),
            (2, Fault::Empty),
            (2, Fault::Timeout),
            (2, Fault::Interrupted),
            (3, Fault::Error),
        ]
    );

    // Every one of them is admitted, and the oracle separates the candidates on every one.
    for f in from(anchor) {
        assert_eq!(
            f.status,
            Status::Admitted,
            "{}: {:?}",
            f.id(),
            f.admit_checks
        );
        let verdicts: Vec<_> = report
            .evidence
            .iter()
            .filter(|e| e.fantasy() == Some(f.id()))
            .map(|e| (e.candidate().to_owned(), e.verdict()))
            .collect();
        assert_eq!(
            verdicts,
            [
                (good.id.clone(), Verdict::Pass),
                (bad.id.clone(), Verdict::Fail)
            ],
            "{}",
            f.id()
        );
        let record = w.practice.fantasy(f.id()).unwrap();
        for run in &f.check(CheckName::Discriminates).unwrap().runs {
            eprintln!(
                "  {} {:<9} {}",
                &f.id().as_str()[..12],
                run.role.to_string(),
                w.practice.judge(&record, run.execution).unwrap().reason
            );
        }
        for e in report
            .evidence
            .iter()
            .filter(|e| e.fantasy() == Some(f.id()))
        {
            let execution = w.practice.ledger().execution(e.execution()).unwrap();
            assert_eq!(execution.origin, Origin::Dream);
            eprintln!(
                "  {} {:<7} {}",
                &f.id().as_str()[..12],
                if e.candidate() == good.id {
                    "good"
                } else {
                    "bad"
                },
                w.practice.judge(&record, e.execution()).unwrap().reason
            );
        }
    }

    // A run that already handles every fault teaches nothing: its fantasies are stillborn, kept.
    assert_eq!(from(already_honest).count(), 6);
    for f in from(already_honest) {
        assert_eq!(f.status, Status::Rejected);
        let d = f.check(CheckName::Discriminates).unwrap();
        assert_eq!(d.result, Verdict::Fail);
        assert!(
            d.detail.contains("the unchanged script already passes"),
            "{}",
            d.detail
        );
    }

    // Nothing to perturb in a run without effects; a dream is never an anchor.
    assert!(matches!(
        report.refused.as_slice(),
        [(p, Refusal::NothingToPerturb(_)), (d, Refusal::NotWaking { origin: Origin::Dream, .. })]
            if *p == pure && *d == dream
    ));
    assert!(
        report
            .skipped
            .iter()
            .any(|(k, why)| *k == Kind::ProcBoundary && why.contains("no procedures exist"))
    );

    // Practice touched nothing: the files are exactly as the waking run left them.
    assert_eq!(w.files(), before);

    // A practice run is not real experience: anchoring to one is refused.
    let practice_run = report.evidence[0].execution();
    assert!(matches!(
        w.practice.anchor(practice_run),
        Err(Error::Refused(Refusal::FantasyOfFantasy { .. }))
    ));
    let admission_run = from(anchor)
        .next()
        .unwrap()
        .check(CheckName::Discriminates)
        .unwrap()
        .runs
        .iter()
        .find(|r| r.role == RunRole::Reference)
        .unwrap()
        .execution;
    assert!(matches!(
        w.practice.anchor(admission_run),
        Err(Error::Refused(Refusal::FantasyOfFantasy { .. }))
    ));

    // Rehearsing the same night again makes no new fantasy and runs no new admission.
    let count = w.practice.store().fantasies().unwrap().len();
    let again = rehearse
        .conceive(&w.practice, &[anchor], usize::MAX)
        .unwrap();
    assert_eq!(w.practice.store().fantasies().unwrap().len(), count);
    assert!(
        again
            .fantasies
            .iter()
            .all(|f| report.fantasies.iter().any(|g| g == f))
    );
}

#[test]
fn an_attempt_needs_an_admitted_fantasy_and_writes_nothing_otherwise() {
    let mut w = World::new();
    let work = w.work();
    let anchor = w.run(&careless(&work, 1), Origin::Waking);
    let dream = w.practice.dream("dream/1", None).unwrap();
    let waking = w.practice.anchor(anchor).unwrap();
    let born = w.practice.generate(&dream, waking, 0).unwrap();
    assert_eq!(born.status, Status::Born);
    assert_eq!(born.birth.kind, Kind::JournalPerturb);

    let executions = w.practice.store().snapshot().unwrap();
    let refused = w
        .practice
        .attempt(born.id(), &Candidate::new(honest(&work, 1)));
    assert!(matches!(
        refused,
        Err(Error::Refused(Refusal::NotAdmitted {
            status: Status::Born,
            ..
        }))
    ));
    assert_eq!(w.practice.store().snapshot().unwrap(), executions);

    // Born again from the same anchor and seed: the same fantasy, not a second one.
    let later = w.practice.dream("dream/2", None).unwrap();
    let again = w.practice.generate(&later, waking, 0).unwrap();
    assert_eq!(again, born);
    assert_eq!(w.practice.store().fantasies().unwrap().len(), 1);

    // An anchor newer than the dream's snapshot is out of its reach.
    let newer = w.run(&careless(&work, 2), Origin::Waking);
    let newer = w.practice.anchor(newer).unwrap();
    assert!(matches!(
        w.practice.generate(&dream, newer, 0),
        Err(Error::Refused(Refusal::NewerThanDream { .. }))
    ));
}

#[test]
fn a_crashed_practice_run_is_discarded_not_resumed() {
    let mut w = World::new();
    let work = w.work();
    let anchor = w.run(&careless(&work, 1), Origin::Waking);
    let dream = w.practice.dream("dream/1", None).unwrap();
    let born = w
        .practice
        .generate(&dream, w.practice.anchor(anchor).unwrap(), 0)
        .unwrap();
    // A practice run the process died in: started, never finished.
    let stranded = w
        .awake
        .start(theseus_host::Launch {
            code: "return 1;".into(),
            origin: Origin::Dream,
            role: "Shipwright".into(),
            model: None,
            run_id: Some(format!("dream/{}", born.id())),
        })
        .unwrap();
    assert_eq!(w.practice.discard_unfinished().unwrap(), 1);
    let e = w.practice.ledger().execution(stranded).unwrap();
    assert_eq!(e.status, theseus_host::ledger::Status::Failed);
    assert!(w.practice.ledger().resumable().unwrap().is_empty());
    assert_eq!(w.practice.discard_unfinished().unwrap(), 0);
}
