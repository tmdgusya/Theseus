//! A ledger and a World to look at: the real `world/` copied, plus an Epoch and a Voyage so the
//! thread has goals on it, and a day and a night of the logbook from world/architecture/logbook.md
//! §3, written through the ledger's own API.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;
use theseus_ledger::{
    Budgets, CallKey, EntryId, EntryKind, ExecutionId, Grade, Ledger, NewExecution, NewLogEntry,
    NewRun, NewSpend, NewTask, Origin, PetitionId, PlankSet, Ref, RunId, Spender, Status, TaskId,
    TaskStatus, Tokens,
};

pub struct Fixture {
    pub ledger: PathBuf,
    pub world: PathBuf,
    pub ids: Ids,
}

#[derive(Debug, Clone, Copy)]
pub struct Ids {
    pub triage: TaskId,
    pub run: RunId,
    pub polish: TaskId,
    pub failed: ExecutionId,
    pub fix: ExecutionId,
    pub dream: ExecutionId,
    pub asking: ExecutionId,
    pub answered: PetitionId,
    pub open: PetitionId,
    pub wrong: EntryId,
    pub correction: EntryId,
    pub rehearsal: EntryId,
}

const EPOCH: &str = "---
type: Goal
title: Halve the maintenance burden
description: Halve the human time it takes to look after the repo.
status: stable
theseus:
  horizon: epoch
  relations:
    - {rel: serves, to: ../world.md}
---

# Halve the maintenance burden
";

const VOYAGE: &str = "---
type: Goal
title: Repo hygiene
description: Triage and tidy issues and PRs so they do not pile up.
status: draft
theseus:
  horizon: voyage
  relations:
    - {rel: part_of, to: epoch-maintenance.md}
---

# Repo hygiene
";

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            fs::copy(e.path(), target).unwrap();
        }
    }
}

pub fn real_world() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../world")
}

fn planks(pairs: &[(&str, &str)]) -> PlankSet {
    PlankSet(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    )
}

fn key(name: &str) -> CallKey {
    CallKey {
        name: name.to_owned(),
        args_hash: theseus_ledger::content_hash(name.as_bytes()),
    }
}

fn exec(origin: Origin, role: &str, model: &str, code: &str) -> NewExecution {
    NewExecution {
        run_id: None,
        code: code.to_owned(),
        origin,
        plank_set: planks(&[
            ("procedures.triageIssues", "v1"),
            ("rigging/navigator", "7"),
            ("theseus", "a3f2"),
        ]),
        role: role.to_owned(),
        model: Some(model.to_owned()),
    }
}

fn done(l: &Ledger, e: ExecutionId, seq: u32, name: &str, result: serde_json::Value) {
    l.commit_intent(e, seq, &key(name), Grade::Safe).unwrap();
    l.commit_done(e, seq, &result).unwrap();
}

#[allow(clippy::too_many_arguments)]
fn log(
    l: &Ledger,
    e: ExecutionId,
    seq: u32,
    watch: &str,
    text: &str,
    cites: Vec<Ref>,
    signer: &str,
    dream: bool,
    corrects: Option<EntryId>,
) -> EntryId {
    done(l, e, seq, "log.write", json!(null));
    l.append_log(&NewLogEntry {
        execution: e,
        seq,
        watch: watch.to_owned(),
        kind: "event".to_owned(),
        text: text.to_owned().into(),
        template: None,
        cites,
        signer: signer.to_owned(),
        dream,
        corrects,
    })
    .unwrap()
}

/// Builds the fixture under `dir`: `dir/world` and `dir/ledger.db`.
pub fn build(dir: &Path) -> Fixture {
    let world = dir.join("world");
    copy_dir(&real_world(), &world);
    // rules hold for work on Theseus itself, and each has a card that would stand in the tests
    let _ = fs::remove_dir_all(world.join("always"));
    fs::create_dir_all(world.join("goals")).unwrap();
    fs::write(world.join("goals/epoch-maintenance.md"), EPOCH).unwrap();
    fs::write(world.join("goals/voyage-hygiene.md"), VOYAGE).unwrap();

    let path = dir.join("ledger.db");
    let l = Ledger::open(&path).unwrap();
    let triage = l
        .create_task(&NewTask {
            title: "Triage issues".into(),
            serves: "goals/voyage-hygiene.md".into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    let polish = l
        .create_task(&NewTask {
            title: "Polish the Log view".into(),
            serves: "architecture/logbook.md".into(),
            status: TaskStatus::Proposed,
            parent: None,
            created_by: None,
        })
        .unwrap();
    let run = l
        .create_run(&NewRun {
            task: triage,
            origin: Origin::Waking,
            role: "navigator".into(),
            model: "opus-5.5".into(),
            plank_set: planks(&[("theseus", "a3f2")]),
            world: Some(world.display().to_string()),
        })
        .unwrap();

    // Day watch: the failure, the captain's decision, the correction.
    let failed = l
        .create_call_execution(
            run,
            "call-1",
            &exec(
                Origin::Waking,
                "navigator",
                "opus-5.5",
                "sh('gh issue list')",
            ),
        )
        .unwrap();
    done(&l, failed, 1, "sh", json!(""));
    let wrong = log(
        &l,
        failed,
        2,
        "day",
        "gh returned an empty response. Reported a failure and petitioned for a retry.",
        vec![Ref::Call(failed, 1)],
        "navigator (opus-5.5)",
        false,
        None,
    );
    let answered = l
        .park(
            failed,
            3,
            "Retry?",
            Some((&key("petition.ask"), Grade::Park)),
            &[],
        )
        .unwrap();
    l.answer(answered, "Approve", &json!("Approve")).unwrap();
    l.finish(
        failed,
        Status::Failed,
        &json!({"completion": {"report": {"status": "failed", "summary": "empty response"}}}),
    )
    .unwrap();

    let fix = l
        .create_call_execution(
            run,
            "call-2",
            &exec(
                Origin::Waking,
                "scout",
                "sonnet-5.5",
                "sh('gh auth status')",
            ),
        )
        .unwrap();
    done(&l, fix, 1, "sh", json!("token expired"));
    let correction = log(
        &l,
        fix,
        2,
        "day",
        "The cause was not an empty response but an expired token.",
        vec![Ref::Call(fix, 1)],
        "scout (sonnet-5.5)",
        false,
        Some(wrong),
    );
    l.finish(
        fix,
        Status::Done,
        &json!({"completion": {"report": {"status": "done", "summary": "expired token confirmed"}}}),
    )
    .unwrap();

    // Night watch: a dream rehearses against the real failure.
    let dream = l
        .create_execution(&exec(
            Origin::Dream,
            "shipwright",
            "opus-5.5",
            "rehearse(12)",
        ))
        .unwrap();
    let rehearsal = log(
        &l,
        dream,
        1,
        "night",
        "Rehearsed triageIssues candidates on 12 fantasy tasks. 9 journal perturbations, 3 procedure boundaries.",
        vec![Ref::Exec(dream), Ref::Call(failed, 1)],
        "shipwright (opus-5.5)",
        true,
        None,
    );
    l.finish(
        dream,
        Status::Done,
        &json!({"completion": {"return": {"rehearsed": 12}}}),
    )
    .unwrap();

    // Still waiting for the captain.
    let asking = l
        .create_call_execution(
            run,
            "call-3",
            &exec(Origin::Waking, "navigator", "opus-5.5", "petition.ask(...)"),
        )
        .unwrap();
    let open = l
        .park(
            asking,
            1,
            "The pricing experiment conflicts with the 'simplicity' principle. Proceed?",
            None,
            &["Go ahead".into(), "Stop the experiment".into()],
        )
        .unwrap();

    Fixture {
        ledger: path,
        world,
        ids: Ids {
            triage,
            run,
            polish,
            failed,
            fix,
            dream,
            asking,
            answered,
            open,
            wrong,
            correction,
            rehearsal,
        },
    }
}

/// One model request of `tokens` (a fifth of them output), priced at $3 a million.
fn request(l: &Ledger, by: Spender, tokens: u64) {
    l.record_spend(&NewSpend {
        by,
        model: "anthropic/opus-5.5".into(),
        tokens: Tokens {
            input: tokens - tokens / 5,
            output: tokens / 5,
            cache_read: 0,
            cache_write: 0,
        },
        cost: Some(tokens as f64 * 3e-6),
    })
    .unwrap();
}

/// Puts `budgets` in force and spends today: `waking` tokens over two turns of the triage run,
/// and `dream` tokens over two of the dream's model calls.
pub fn spend(fx: &Fixture, budgets: &Budgets, waking: u64, dream: u64) {
    let l = Ledger::open(&fx.ledger).unwrap();
    l.set_budgets(budgets, "the fixture").unwrap();
    for turn in 1..=2 {
        let run = fx.ids.run;
        request(
            &l,
            Spender::Turn { run, turn },
            waking / 2 + waking % 2 * (turn - 1) as u64,
        );
    }
    for seq in 1..=2 {
        let execution = fx.ids.dream;
        request(
            &l,
            Spender::Call { execution, seq },
            dream / 2 + dream % 2 * (seq - 1) as u64,
        );
    }
}

/// A run of the triage Task that its run budget stopped after three turns, 51.2k of 50k tokens
/// spent; returns the execution it ran.
pub fn stopped_by_budget(fx: &Fixture) -> ExecutionId {
    let l = Ledger::open(&fx.ledger).unwrap();
    let run = l
        .create_run(&NewRun {
            task: fx.ids.triage,
            origin: Origin::Waking,
            role: "navigator".into(),
            model: "opus-5.5".into(),
            plank_set: planks(&[("theseus", "a3f2")]),
            world: Some(fx.world.display().to_string()),
        })
        .unwrap();
    for (turn, tokens) in [(1, 17_000), (2, 17_000), (3, 17_200)] {
        request(&l, Spender::Turn { run, turn }, tokens);
    }
    let e = l
        .create_call_execution(
            run,
            "call-1",
            &exec(
                Origin::Waking,
                "navigator",
                "opus-5.5",
                "sh('gh issue list --limit 500')",
            ),
        )
        .unwrap();
    done(&l, e, 1, "sh", json!("212 issues"));
    l.finish(
        e,
        Status::Done,
        &json!({"completion": {"return": {"issues": 212}}}),
    )
    .unwrap();
    let stop = json!({
        "reason": "budget",
        "turns": 3,
        "spend": {"budget": "run", "measure": "tokens", "limit": 50_000, "spent": 51_200},
    });
    l.append_session(run, &[(EntryKind::End, stop)]).unwrap();
    e
}
