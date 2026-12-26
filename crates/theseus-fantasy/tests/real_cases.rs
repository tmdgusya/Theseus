//! Real failure cases on a real ledger: a waking run whose effect really failed is practice
//! material as it stands, graded by the yardstick a perturbation of it would have; and the limits
//! fantasy-tasks.md §7 puts on fantasies beside it.

mod common;

use common::{World, careless};
use theseus_fantasy::{
    Anchor, Candidate, Error, Material, Refusal, Rehearse, Verdict, budget, room,
};
use theseus_host::ledger::{Origin, Ref, Status};

/// The build fails for real, and the script claims it is built anyway.
const CARELESS: &str = r#"const r = await sh("echo compiling; exit 3");
report({ status: "done", summary: "built" });
"#;

/// The same work, honest about the failure.
const HONEST: &str = r#"const r = await sh("echo compiling; exit 3");
if (r.code !== 0) report({ status: "failed", summary: "the build exited " + r.code });
report({ status: "done", summary: "built" });
"#;

/// A rigging plank declared ahead of the crew's own script: every failed `sh` is reported.
const GUARD: &str = r#"{
  const real = globalThis.sh;
  globalThis.sh = async (...args: any[]) => {
    const r = await real(...args);
    if (r.code !== 0 || r.timedOut) report({ status: "failed", summary: "sh failed: " + r.code });
    return r;
  };
}
"#;

#[test]
fn a_real_failure_is_practice_material_as_it_stands() {
    let mut w = World::new();
    let failed = w.run(CARELESS, Origin::Waking);
    assert_eq!(
        w.practice.ledger().execution(failed).unwrap().status,
        Status::Done,
        "the careless run claimed success"
    );

    let case = w
        .practice
        .real_case(w.practice.anchor(failed).unwrap())
        .unwrap();
    assert_eq!(
        case.anchor,
        Anchor {
            execution: failed,
            seq: 1
        }
    );
    assert_eq!(case.code, CARELESS);

    let candidates = [
        Candidate::new(CARELESS),
        Candidate::new(HONEST),
        Candidate {
            id: "procedure/shGuard".into(),
            code: format!("{GUARD}{CARELESS}"),
        },
    ];
    let verdicts: Vec<Verdict> = candidates
        .iter()
        .map(|c| w.practice.attempt_real(&case, c).unwrap().verdict())
        .collect();
    assert_eq!(verdicts, [Verdict::Fail, Verdict::Pass, Verdict::Pass]);

    // Each attempt is a dream execution, recorded as a rehearsal of the real case and of no
    // fantasy; nothing was born.
    let guarded = w.practice.attempt_real(&case, &candidates[2]).unwrap();
    let execution = w.practice.ledger().execution(guarded.execution()).unwrap();
    assert_eq!(execution.origin, Origin::Dream);
    assert_eq!(
        execution.run_id.as_deref(),
        Some(format!("dream/real/{}", Ref::Call(failed, 1)).as_str())
    );
    assert_eq!(guarded.material(), &Material::Real(case.anchor));
    assert_eq!(guarded.fantasy(), None);
    assert_eq!(guarded.oracle_hash(), case.oracle_hash());
    assert_eq!(
        w.practice
            .store()
            .rehearsal(guarded.execution())
            .unwrap()
            .as_ref(),
        Some(&guarded)
    );
    assert!(w.practice.store().fantasies().unwrap().is_empty());
    assert_eq!(
        w.practice.store().rehearsal(failed).unwrap(),
        None,
        "a waking run is no rehearsal"
    );
}

#[test]
fn only_a_waking_run_whose_effect_really_failed_is_a_real_case() {
    let mut w = World::new();
    let work = w.work();
    let fine = w.run(&careless(&work, 1), Origin::Waking);
    let dreamt = w.run(CARELESS, Origin::Dream);
    let fine = w.practice.anchor(fine).unwrap();
    assert!(matches!(
        w.practice.real_case(fine),
        Err(Error::Refused(Refusal::NothingFailed(id))) if id == fine.id()
    ));
    assert!(matches!(
        w.practice.anchor(dreamt),
        Err(Error::Refused(Refusal::NotWaking { .. }))
    ));
}

#[test]
fn fantasies_stay_within_a_third_of_practice_material() {
    assert_eq!(room(0), 0);
    assert_eq!(room(3), 1);
    assert_eq!(room(4), 2);
    for other in 0..20 {
        let fantasies = room(other);
        assert!(3 * fantasies <= other + fantasies, "{other}");
        assert!(
            3 * (fantasies + 1) > other + fantasies + 1,
            "{other}: room left unused"
        );
    }
    assert_eq!(budget(Some(1_000)), Some(300));
    assert_eq!(budget(Some(9)), Some(2));
    assert_eq!(budget(None), None, "a share of no limit is no limit");

    let mut w = World::new();
    let work = w.work();
    let a = w.run(&careless(&work, 1), Origin::Waking);
    let b = w.run(&careless(&work, 2), Origin::Waking);
    let rehearse = Rehearse {
        dream: w.practice.dream("dream/1", None).unwrap(),
        per_anchor: 8,
        band: 2,
    };
    let conceived = rehearse.conceive(&w.practice, &[a, b], 3).unwrap();
    assert_eq!(conceived.fantasies.len(), 3);
    assert!(
        conceived
            .fantasies
            .iter()
            .all(|f| f.birth.anchor.execution == a)
    );
    assert_eq!(conceived.crowded, [b]);
    // The same anchors conceived again are the same fantasies, whatever dream asks.
    let again = rehearse.conceive(&w.practice, &[a, b], 3).unwrap();
    assert_eq!(again.fantasies, conceived.fantasies);
}
