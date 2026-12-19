//! A ledger and a World to look at: the real `world/` copied, plus an Epoch and a Voyage so the
//! thread has goals on it, and a day and a night of the logbook from world/architecture/logbook.md
//! §3, written through the ledger's own API.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;
use theseus_ledger::{
    CallKey, EntryId, ExecutionId, Grade, Ledger, NewExecution, NewLogEntry, NewRun, NewTask,
    Origin, PetitionId, PlankSet, Ref, Status, TaskId, TaskStatus,
};

pub struct Fixture {
    pub ledger: PathBuf,
    pub world: PathBuf,
    pub ids: Ids,
}

#[derive(Debug, Clone, Copy)]
pub struct Ids {
    pub triage: TaskId,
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
title: 유지보수 부담 절반
description: 레포를 돌보는 데 드는 사람의 시간을 절반으로 줄인다.
status: stable
theseus:
  horizon: epoch
  relations:
    - {rel: serves, to: ../world.md}
---

# 유지보수 부담 절반
";

const VOYAGE: &str = "---
type: Goal
title: 레포 위생
description: 이슈와 PR이 쌓이지 않게 분류하고 정리한다.
status: draft
theseus:
  horizon: voyage
  relations:
    - {rel: part_of, to: epoch-maintenance.md}
---

# 레포 위생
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
        text: text.to_owned(),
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
    fs::create_dir_all(world.join("goals")).unwrap();
    fs::write(world.join("goals/epoch-maintenance.md"), EPOCH).unwrap();
    fs::write(world.join("goals/voyage-hygiene.md"), VOYAGE).unwrap();

    let path = dir.join("ledger.db");
    let l = Ledger::open(&path).unwrap();
    let triage = l
        .create_task(&NewTask {
            title: "이슈 분류".into(),
            serves: "goals/voyage-hygiene.md".into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    let polish = l
        .create_task(&NewTask {
            title: "일지 뷰 다듬기".into(),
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
        "gh가 빈 응답을 돌려줌. 실패로 보고하고 재시도 Petition.",
        vec![Ref::Call(failed, 1)],
        "navigator (opus-5.5)",
        false,
        None,
    );
    let answered = l
        .park(
            failed,
            3,
            "재시도할까요?",
            Some((&key("petition.ask"), Grade::Park)),
        )
        .unwrap();
    l.answer(answered, "승인", &json!("승인")).unwrap();
    l.finish(
        failed,
        Status::Failed,
        &json!({"completion": {"report": {"status": "failed", "summary": "빈 응답"}}}),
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
        "원인은 빈 응답이 아니라 토큰 만료였음.",
        vec![Ref::Call(fix, 1)],
        "scout (sonnet-5.5)",
        false,
        Some(wrong),
    );
    l.finish(
        fix,
        Status::Done,
        &json!({"completion": {"report": {"status": "done", "summary": "토큰 만료 확인"}}}),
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
        "공상 12개로 triageIssues 후보를 연습. 저널 섭동 9, 절차 경계 3.",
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
            "가격 실험안이 '단순함' 원칙과 충돌합니다. 진행할까요?",
            None,
        )
        .unwrap();

    Fixture {
        ledger: path,
        world,
        ids: Ids {
            triage,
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
