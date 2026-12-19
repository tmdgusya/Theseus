mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::{git, read, world_repo, write};
use theseus_canon::{
    Approver, Author, Canon, Change, ConceptId, Diagnostic, Error, ProposalState, Status,
};

fn id(s: &str) -> ConceptId {
    ConceptId::new(s).unwrap()
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// The concept's current text as an unverified draft with one more paragraph.
fn redraft(root: &Path, rel: &str, paragraph: &str) -> String {
    read(root, rel).replacen("status: stable", "status: draft", 1) + "\n" + paragraph + "\n"
}

#[test]
fn inscribe_writes_the_file_logs_it_and_commits_both() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let target = "decisions/2026-12-19-yolo-execution.md";
    let mut canon = Canon::open(&root).unwrap();
    let text = redraft(&root, target, "More grounds: a test paragraph.");

    let p = canon
        .propose(
            Change::Update {
                id: id(target),
                text: text.clone(),
            },
            "Strengthen the grounds",
            Author::Crew,
        )
        .unwrap();
    assert_eq!(
        read(&root, target),
        common::read(&root, target),
        "propose does not write"
    );
    assert!(matches!(canon.inscribe(p), Err(Error::NotApproved(_))));
    canon.approve(p, Approver::Captain).unwrap();
    let hash = canon.inscribe(p).unwrap();

    assert_eq!(git(tmp.path(), &["rev-parse", "HEAD"]).trim(), hash);
    let message = git(tmp.path(), &["log", "-1", "--format=%B"]);
    assert!(
        message.starts_with(&format!(
            "canon: update {target}\n\nStrengthen the grounds\n"
        )),
        "{message}"
    );
    assert!(
        message.contains("Proposed-by: crew\nApproved-by: captain"),
        "{message}"
    );
    let files = git(tmp.path(), &["show", "--name-status", "--format=", "HEAD"]);
    assert_eq!(files, format!("M\tworld/{target}\nM\tworld/log.md\n"));
    assert_eq!(git(tmp.path(), &["status", "--porcelain"]), "");

    assert_eq!(read(&root, target), text);
    let log = read(&root, "log.md");
    let title = canon.bundle().read(target).unwrap().title.clone().unwrap();
    let entry = format!(
        "## {}\n\n- Update: [{title}]({target}) — Strengthen the grounds\n",
        today()
    );
    assert!(log.contains(&entry), "{log}");
    println!(
        "log.md head:\n{}",
        log.lines().take(5).collect::<Vec<_>>().join("\n")
    );

    assert_eq!(
        canon.bundle().read(target).unwrap().status,
        Some(Status::Draft)
    );
    assert!(canon.bundle().diagnostics().is_empty());
    assert_eq!(canon.history(&id(target)).unwrap()[0].hash, hash);
    assert!(matches!(
        canon.proposal(p).unwrap().state,
        ProposalState::Applied {
            approver: Approver::Captain,
            ..
        }
    ));
}

#[test]
fn philosophy_and_vision_need_a_human() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let charter = Change::Update {
        id: id("philosophy/charter.md"),
        text: redraft(&root, "philosophy/charter.md", "Draft of Article 9."),
    };
    let p = canon
        .propose(charter, "Propose a new article", Author::Crew)
        .unwrap();

    assert!(matches!(
        canon.approve(p, Approver::Captain),
        Err(Error::NeedsHuman(_))
    ));
    assert_eq!(canon.proposal(p).unwrap().state, ProposalState::Open);
    canon.approve(p, Approver::Human).unwrap();
    canon.inscribe(p).unwrap();
    assert!(git(tmp.path(), &["log", "-1", "--format=%B"]).contains("Approved-by: human"));

    let vision = Change::Update {
        id: id("world.md"),
        text: redraft(&root, "world.md", "Strengthen the vision."),
    };
    let p = canon
        .propose(vision, "Revise the vision", Author::Crew)
        .unwrap();
    assert!(matches!(
        canon.approve(p, Approver::Captain),
        Err(Error::NeedsHuman(_))
    ));

    let new_principle =
        "---\ntype: Principle\ntitle: New principle\nstatus: draft\n---\n\n# New principle\n";
    let create = Change::Create {
        id: id("philosophy/new.md"),
        text: new_principle.into(),
    };
    let p = canon
        .propose(create, "New principle", Author::Crew)
        .unwrap();
    assert!(matches!(
        canon.approve(p, Approver::Captain),
        Err(Error::NeedsHuman(_))
    ));

    let retyped = redraft(&root, "decisions/2026-12-19-yolo-execution.md", "").replacen(
        "type: Decision",
        "type: Principle",
        1,
    );
    let p = canon
        .propose(
            Change::Update {
                id: id("decisions/2026-12-19-yolo-execution.md"),
                text: retyped,
            },
            "Promote",
            Author::Crew,
        )
        .unwrap();
    assert!(matches!(
        canon.approve(p, Approver::Captain),
        Err(Error::NeedsHuman(_))
    ));
}

#[test]
fn an_author_cannot_approve_their_own_proposal() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let target = "decisions/2026-12-19-yolo-execution.md";
    let p = canon
        .propose(
            Change::Update {
                id: id(target),
                text: redraft(&root, target, "x"),
            },
            "x",
            Author::Captain,
        )
        .unwrap();
    assert!(matches!(
        canon.approve(p, Approver::Captain),
        Err(Error::SelfApproval(_))
    ));
    canon.approve(p, Approver::Human).unwrap();
    assert!(matches!(
        canon.approve(p, Approver::Human),
        Err(Error::NotOpen(_))
    ));
}

const PAGE: &str = "---\ntype: Logbook\ntitle: Logbook 2026-12-20\nstatus: stable\ntheseus:\n  date: 2026-12-20\n---\n\n# 2026-12-20\n\n- First watch.\n";

#[test]
fn a_sealed_logbook_page_never_reopens() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let date = "2026-12-20".parse().unwrap();

    let hash = canon.seal_logbook(date, PAGE).unwrap();
    assert_eq!(read(&root, "logbook/2026-12-20.md"), PAGE);
    assert_eq!(git(tmp.path(), &["rev-parse", "HEAD"]).trim(), hash);
    assert_eq!(
        git(tmp.path(), &["log", "-1", "--format=%s"]).trim(),
        "canon: seal logbook 2026-12-20"
    );
    assert!(
        read(&root, "log.md").contains("- Seal: [Logbook 2026-12-20](logbook/2026-12-20.md)\n")
    );

    let again = canon.seal_logbook(date, &PAGE.replace("First watch", "Rewritten watch"));
    assert!(matches!(again, Err(Error::Sealed(ref at)) if at.as_str() == "logbook/2026-12-20.md"));
    assert_eq!(read(&root, "logbook/2026-12-20.md"), PAGE);

    let page = id("logbook/2026-12-20.md");
    let edit = Change::Update {
        id: page.clone(),
        text: PAGE.replace("status: stable", "status: draft"),
    };
    assert!(matches!(
        canon.propose(edit, "Correction", Author::Captain),
        Err(Error::Sealed(_))
    ));
    let retire = Change::Deprecate {
        id: page,
        superseded_by: id("world.md"),
    };
    assert!(matches!(
        canon.propose(retire, "Clear away", Author::Captain),
        Err(Error::Sealed(_))
    ));

    let other = "2026-12-21".parse().unwrap();
    assert!(matches!(
        canon.seal_logbook(other, "# not a logbook\n"),
        Err(Error::NotLogbook(_))
    ));
    assert!(!root.join("logbook/2026-12-21.md").exists());
    assert!(matches!(
        "2026-13-01".parse::<theseus_canon::LogDate>(),
        Err(Error::BadDate(_))
    ));
}

#[test]
fn removal_is_deprecation_and_deprecation_is_final() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let old = id("decisions/2026-12-19-yolo-execution.md");
    let new = id("decisions/2026-12-19-tla-foundation.md");

    let p = canon
        .propose(
            Change::Deprecate {
                id: old.clone(),
                superseded_by: new.clone(),
            },
            "Superseded",
            Author::Crew,
        )
        .unwrap();
    canon.approve(p, Approver::Captain).unwrap();
    canon.inscribe(p).unwrap();

    let files = git(tmp.path(), &["show", "--name-status", "--format=", "HEAD"]);
    assert_eq!(
        files,
        format!("M\tworld/{old}\nM\tworld/log.md\n"),
        "the file stays; nothing is deleted"
    );
    let diff = git(
        tmp.path(),
        &[
            "show",
            "--format=",
            "-U0",
            "HEAD",
            "--",
            &format!("world/{old}"),
        ],
    );
    let changed: Vec<&str> = diff
        .lines()
        .filter(|l| l.starts_with(['+', '-']) && !l.starts_with("+++") && !l.starts_with("---"))
        .collect();
    assert_eq!(
        changed,
        [
            "-status: stable",
            "+status: deprecated",
            "+superseded_by: 2026-12-19-tla-foundation.md"
        ]
    );
    let deprecated = canon.bundle().read(old.as_str()).unwrap();
    assert_eq!(deprecated.status, Some(Status::Deprecated));
    assert_eq!(deprecated.superseded_by.as_ref(), Some(&new));
    assert!(canon.bundle().diagnostics().is_empty());

    let revive = Change::Update {
        id: old.clone(),
        text: read(&root, old.as_str()).replace("status: deprecated", "status: draft"),
    };
    assert!(matches!(
        canon.propose(revive, "Revive", Author::Captain),
        Err(Error::Deprecated(_))
    ));
    let twice = Change::Deprecate {
        id: old,
        superseded_by: new.clone(),
    };
    assert!(matches!(
        canon.propose(twice, "Again", Author::Captain),
        Err(Error::Deprecated(_))
    ));

    let erase = Change::Update {
        id: new.clone(),
        text: String::new(),
    };
    assert!(
        matches!(canon.propose(erase, "Erase", Author::Captain), Err(Error::Invalid(d)) if d == [Diagnostic::MissingType { id: new.clone() }])
    );
    let shortcut = Change::Update {
        id: new.clone(),
        text: read(&root, new.as_str()).replacen("status: stable", "status: deprecated", 1),
    };
    assert!(matches!(
        canon.propose(shortcut, "Bypass", Author::Captain),
        Err(Error::NotDraft(_))
    ));
    let dangling = Change::Deprecate {
        id: new,
        superseded_by: id("decisions/nowhere.md"),
    };
    assert!(matches!(
        canon.propose(dangling, "x", Author::Captain),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn changes_that_break_the_bundle_or_skip_review_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let target = "decisions/2026-12-19-yolo-execution.md";

    let broken = redraft(&root, target, "[missing doc](missing.md)");
    let err = canon
        .propose(
            Change::Update {
                id: id(target),
                text: broken,
            },
            "x",
            Author::Crew,
        )
        .unwrap_err();
    assert!(
        matches!(err, Error::Invalid(ref d) if d == &[Diagnostic::BrokenLink { id: id(target), target: "missing.md".into() }]),
        "{err}"
    );

    let stable = "---\ntype: Observation\nstatus: stable\n---\n";
    assert!(matches!(
        canon.propose(
            Change::Create {
                id: id("observations/o.md"),
                text: stable.into()
            },
            "x",
            Author::Crew
        ),
        Err(Error::NotDraft(_))
    ));
    let exists = Change::Create {
        id: id(target),
        text: "---\ntype: Decision\nstatus: draft\n---\n".into(),
    };
    assert!(matches!(
        canon.propose(exists, "x", Author::Crew),
        Err(Error::Exists(_))
    ));
    let missing = Change::Update {
        id: id("decisions/none.md"),
        text: "---\ntype: Decision\nstatus: draft\n---\n".into(),
    };
    assert!(matches!(
        canon.propose(missing, "x", Author::Crew),
        Err(Error::Missing(_))
    ));
    let not_md = Change::Create {
        id: id("observations/o.txt"),
        text: String::new(),
    };
    assert!(matches!(
        canon.propose(not_md, "x", Author::Crew),
        Err(Error::NotMarkdown(_))
    ));
    assert_eq!(
        git(tmp.path(), &["status", "--porcelain"]),
        "",
        "nothing was written"
    );
}

#[test]
fn a_create_lands_in_a_new_directory_with_a_log_link_relative_to_the_log() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let text = "---\ntype: Observation\ntitle: First observation\nstatus: draft\ntheseus:\n  relations:\n    - {rel: evidences, to: ../architecture/knowledge-store.md}\n---\n\n[store](../architecture/knowledge-store.md)\n";
    let p = canon
        .propose(
            Change::Create {
                id: id("observations/first.md"),
                text: text.into(),
            },
            "Record an observation",
            Author::Crew,
        )
        .unwrap();
    canon.approve(p, Approver::Captain).unwrap();
    canon.inscribe(p).unwrap();
    assert_eq!(read(&root, "observations/first.md"), text);
    assert!(read(&root, "log.md").contains(
        "- Creation: [First observation](observations/first.md) — Record an observation\n"
    ));
    assert_eq!(
        git(tmp.path(), &["show", "--name-status", "--format=", "HEAD"]),
        "M\tworld/log.md\nA\tworld/observations/first.md\n"
    );
    assert!(
        canon
            .bundle()
            .related("architecture/knowledge-store.md", Some("evidences"))
            .len()
            == 1
    );
}

#[test]
fn a_stale_proposal_is_rejected_instead_of_overwriting() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let target = "decisions/2026-12-19-yolo-execution.md";
    let first = canon
        .propose(
            Change::Update {
                id: id(target),
                text: redraft(&root, target, "first"),
            },
            "1",
            Author::Crew,
        )
        .unwrap();
    let second = canon
        .propose(
            Change::Update {
                id: id(target),
                text: redraft(&root, target, "second"),
            },
            "2",
            Author::Crew,
        )
        .unwrap();
    for p in [first, second] {
        canon.approve(p, Approver::Captain).unwrap();
    }
    canon.inscribe(first).unwrap();
    assert!(matches!(canon.inscribe(second), Err(Error::Conflict(_))));
    assert!(matches!(
        canon.proposal(second).unwrap().state,
        ProposalState::Rejected(_)
    ));
    assert!(read(&root, target).ends_with("first\n"));

    let third = canon
        .propose(
            Change::Update {
                id: id(target),
                text: redraft(&root, target, "third"),
            },
            "3",
            Author::Crew,
        )
        .unwrap();
    canon.approve(third, Approver::Captain).unwrap();
    write(
        &root,
        target,
        &(read(&root, target) + "A human fixed it by hand\n"),
    );
    assert!(
        matches!(canon.inscribe(third), Err(Error::Conflict(_))),
        "a human's edit on disk is not overwritten"
    );
    assert!(read(&root, target).ends_with("A human fixed it by hand\n"));
}

#[test]
fn a_failed_commit_restores_the_files_and_the_proposal_can_be_retried() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let hook = tmp.path().join(".git/hooks/pre-commit");
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let mut canon = Canon::open(&root).unwrap();
    let target = "decisions/2026-12-19-yolo-execution.md";
    let (before, log_before) = (read(&root, target), read(&root, "log.md"));
    let p = canon
        .propose(
            Change::Update {
                id: id(target),
                text: redraft(&root, target, "retry"),
            },
            "r",
            Author::Crew,
        )
        .unwrap();
    canon.approve(p, Approver::Captain).unwrap();

    assert!(matches!(canon.inscribe(p), Err(Error::Git(_))));
    assert_eq!(
        (read(&root, target), read(&root, "log.md")),
        (before, log_before)
    );
    assert_eq!(git(tmp.path(), &["status", "--porcelain"]), "");
    assert_eq!(
        canon.proposal(p).unwrap().state,
        ProposalState::Approved(Approver::Captain)
    );

    fs::remove_file(&hook).unwrap();
    canon.inscribe(p).unwrap();
    assert!(read(&root, target).ends_with("retry\n"));
}
