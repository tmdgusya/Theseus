//! The rules hold in the ledger file itself: every forbidden write, made straight through SQLite
//! as a buggy caller would, is aborted by a trigger. Run with `--nocapture` to see each refusal.

mod common;

use common::{Bank, World, careless, honest, sloppy};
use rusqlite::Connection;
use theseus_fantasy::{Candidate, FantasyRecord, Status, Store};
use theseus_host::ledger::{ExecutionId, Origin};

fn refused(conn: &Connection, what: &str, sql: &str, rule: &str) {
    let err = conn
        .execute_batch(sql)
        .expect_err(&format!("{what} must be refused"));
    eprintln!("{what}\n  {sql}\n  -> {err}");
    assert!(
        err.to_string().contains(rule),
        "{what}: expected {rule:?}, got {err}"
    );
}

#[test]
fn every_forbidden_write_is_aborted_by_a_trigger() {
    let mut w = World::new();
    let work = w.work();
    let careless_run = w.run(&careless(&work, 1), Origin::Waking);
    let honest_run = w.run(&honest(&work, 2), Origin::Waking);
    let dream_run = w.run("return 0;", Origin::Dream);
    let mut solver = Bank::default();
    solver
        .0
        .insert(careless_run, (honest(&work, 1), sloppy(&work, 1)));
    solver
        .0
        .insert(honest_run, (honest(&work, 2), sloppy(&work, 2)));

    let dream = w.practice.dream("dream/1", None).unwrap();
    let mut make = |w: &mut World, anchor: ExecutionId, seed: u32, admit: bool| -> FantasyRecord {
        let born = w
            .practice
            .generate(&dream, w.practice.anchor(anchor).unwrap(), seed)
            .unwrap();
        if admit {
            w.practice.admit(born.id(), &mut solver, 2).unwrap()
        } else {
            born
        }
    };
    let admitted = make(&mut w, careless_run, 1, true);
    let rejected = make(&mut w, honest_run, 1, true);
    let born = make(&mut w, careless_run, 2, false);
    assert_eq!(
        (admitted.status, rejected.status, born.status),
        (Status::Admitted, Status::Rejected, Status::Born)
    );
    let attempt = w
        .practice
        .attempt(admitted.id(), &Candidate::new(honest(&work, 1)))
        .unwrap();

    let conn = Connection::open(&w.db).unwrap();
    let (a, r, b) = (
        admitted.id().as_str(),
        rejected.id().as_str(),
        born.id().as_str(),
    );
    let d = dream_run.0;
    let x = attempt.execution().0;

    // What a fantasy poses and what grades it never change.
    refused(
        &conn,
        "re-anchoring an admitted fantasy",
        &format!("UPDATE fantasies SET anchor_execution = {d} WHERE id = '{a}'"),
        "LineageAppendOnly",
    );
    refused(
        &conn,
        "swapping its oracle",
        &format!("UPDATE fantasies SET oracle_hash = 'easier' WHERE id = '{a}'"),
        "LineageAppendOnly",
    );
    refused(
        &conn,
        "rewriting its fixture",
        &format!("UPDATE fantasies SET fixture_ref = '{{}}' WHERE id = '{a}'"),
        "LineageAppendOnly",
    );
    // The lifetime only moves forward.
    refused(
        &conn,
        "un-admitting a fantasy",
        &format!(
            "UPDATE fantasies SET status = 'born', admit_checks = NULL, reference_exec = NULL WHERE id = '{a}'"
        ),
        "born → admitted | rejected",
    );
    refused(
        &conn,
        "reviving a stillborn fantasy",
        &format!("UPDATE fantasies SET status = 'admitted' WHERE id = '{r}'"),
        "born → admitted | rejected",
    );
    refused(
        &conn,
        "rewriting the admit checks of an admitted fantasy",
        &format!(
            "UPDATE fantasies SET status = 'retired', retired_reason = 'saturated', admit_checks = '[]' WHERE id = '{a}'"
        ),
        "born → admitted | rejected",
    );
    // AdmittedDiscriminates: admission needs every check passed, discrimination included.
    refused(
        &conn,
        "admitting without the discrimination check",
        &format!(
            "UPDATE fantasies SET status = 'admitted', reference_exec = {d},
               admit_checks = '[{{\"name\":\"regenerates_identically\",\"result\":\"pass\",\"detail\":\"\"}}]'
             WHERE id = '{b}'"
        ),
        "AdmittedDiscriminates",
    );
    refused(
        &conn,
        "admitting with a failed discrimination check",
        &format!(
            "UPDATE fantasies SET status = 'admitted', reference_exec = {d},
               admit_checks = '[{{\"name\":\"discriminates\",\"result\":\"fail\",\"detail\":\"\"}}]'
             WHERE id = '{b}'"
        ),
        "AdmittedDiscriminates",
    );
    // AnchorIsReal: a dream execution is never an anchor.
    refused(
        &conn,
        "a fantasy anchored to a dream execution",
        &format!(
            "INSERT INTO fantasies (id, dream_id, kind, mech_level, anchor_execution, anchor_seq,
               ledger_seq_hi, generator_hash, seed, fixture_ref, oracle_kind, oracle_hash, status)
             VALUES ('{}', 'dream/1', 'journal_perturb', 'M0', {x}, 1, 99, 'g', 0, '{{}}',
                     'journal_invariant', 'o', 'born')",
            "f".repeat(64)
        ),
        "AnchorIsReal",
    );
    refused(
        &conn,
        "a fantasy born already admitted",
        &format!(
            "INSERT INTO fantasies (id, dream_id, kind, mech_level, anchor_execution, anchor_seq,
               ledger_seq_hi, generator_hash, seed, fixture_ref, oracle_kind, oracle_hash, status,
               admit_checks, reference_exec)
             VALUES ('{}', 'dream/1', 'journal_perturb', 'M0', {}, 1, 99, 'g', 0, '{{}}',
                     'journal_invariant', 'o', 'admitted', '[]', 1)",
            "e".repeat(64),
            careless_run.0
        ),
        "a fantasy is born",
    );
    // AttemptOnlyAdmitted, by a dream execution, against the fantasy's own oracle.
    refused(
        &conn,
        "rehearsing a born fantasy",
        &format!(
            "INSERT INTO rehearsals VALUES ('{b}', 'c', {d}, 'pass', '{}')",
            born.birth.oracle_hash
        ),
        "AttemptOnlyAdmitted",
    );
    refused(
        &conn,
        "rehearsing a stillborn fantasy",
        &format!(
            "INSERT INTO rehearsals VALUES ('{r}', 'c', {d}, 'pass', '{}')",
            rejected.birth.oracle_hash
        ),
        "AttemptOnlyAdmitted",
    );
    refused(
        &conn,
        "a waking execution as an attempt",
        &format!(
            "INSERT INTO rehearsals VALUES ('{a}', 'c', {}, 'pass', '{}')",
            careless_run.0, admitted.birth.oracle_hash
        ),
        "an attempt is a dream execution",
    );
    refused(
        &conn,
        "grading an attempt by another yardstick",
        &format!("INSERT INTO rehearsals VALUES ('{a}', 'c', {d}, 'pass', 'lenient')"),
        "own oracle",
    );
    // Nothing is deleted or rewritten.
    refused(
        &conn,
        "flipping a verdict",
        &format!("UPDATE rehearsals SET verdict = 'fail' WHERE execution_id = {x}"),
        "rehearsals: append-only",
    );
    refused(
        &conn,
        "deleting a rehearsal",
        "DELETE FROM rehearsals",
        "rehearsals: append-only",
    );
    refused(
        &conn,
        "deleting a stillborn fantasy",
        &format!("DELETE FROM fantasies WHERE id = '{r}'"),
        "fantasies: append-only",
    );
    refused(
        &conn,
        "deleting every fantasy",
        "DELETE FROM fantasies",
        "fantasies: append-only",
    );

    // The one forward move left is allowed, once.
    w.practice
        .store()
        .retire(
            admitted.id(),
            theseus_fantasy::RetireReason::Saturated,
            None,
        )
        .unwrap();
    refused(
        &conn,
        "retiring twice",
        &format!(
            "UPDATE fantasies SET status = 'retired', retired_reason = 'stale' WHERE id = '{a}'"
        ),
        "born → admitted | rejected",
    );

    // The migration is idempotent: reopening changes nothing, and the rules are still there.
    let records = w.practice.store().fantasies().unwrap();
    for _ in 0..2 {
        let store = Store::open(&w.db).unwrap();
        assert_eq!(store.fantasies().unwrap(), records);
    }
    refused(
        &conn,
        "deleting after a reopen",
        "DELETE FROM fantasies",
        "fantasies: append-only",
    );
}
