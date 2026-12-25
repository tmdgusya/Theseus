mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{git, read, world_repo, write};
use theseus_canon::{
    Approver, Author, Canon, Change, ConceptId, Diagnostic, Error, Kept, ProposalState, Status,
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

/// A commit hook runs for minutes, and may write files itself. What somebody wrote on a page in that
/// time is not lost when the commit fails.
#[test]
fn what_is_written_while_a_commit_fails_is_kept_in_git() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let target = "decisions/2026-12-19-yolo-execution.md";
    let hook = tmp.path().join(".git/hooks/pre-commit");
    let script = format!("#!/bin/sh\necho 'My own line' >> world/{target}\nexit 1\n");
    fs::write(&hook, script).unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let mut canon = Canon::open(&root).unwrap();
    let before = read(&root, target);
    let text = redraft(&root, target, "new");
    let change = Change::Update {
        id: id(target),
        text: text.clone(),
    };
    let p = canon.propose(change, "r", Author::Crew).unwrap();
    canon.approve(p, Approver::Captain).unwrap();
    let e = canon.inscribe(p).unwrap_err();
    let Error::Meanwhile { blob, .. } = &e else {
        panic!("{e}")
    };
    assert!(e.to_string().contains(&format!("cat-file -p {blob}")));
    let kept = git(tmp.path(), &["cat-file", "-p", blob]);
    assert_eq!(kept, format!("{text}My own line\n"));
    git(tmp.path(), &["gc", "--quiet", "--prune=now"]);
    git(tmp.path(), &["cat-file", "-e", blob]);
    assert_eq!(read(&root, target), before);
    assert_eq!(git(tmp.path(), &["status", "--porcelain"]), "");
}

/// Text that is staged and that the file does not have is in no commit and on no disk.
#[test]
fn text_that_is_only_staged_stops_whatever_would_lose_it() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let target = "decisions/2026-12-19-yolo-execution.md";
    let (page, new) = (id(target), id("goals/new.md"));
    let mut canon = Canon::open(&root).unwrap();
    for (page, rel) in [(&page, target), (&new, "goals/new.md")] {
        for left in [Some("later"), None] {
            write(&root, rel, "staged");
            git(&root, &["add", "--", rel]);
            match left {
                Some(text) => write(&root, rel, text),
                None => fs::remove_file(root.join(rel)).unwrap(),
            }
            assert!(matches!(canon.keep_found(page), Err(Error::Staged(_))));
            assert!(matches!(canon.put_back(page), Err(Error::Staged(_))));
            assert_eq!(git(&root, &["show", &format!(":./{rel}")]), "staged");
        }
    }
}

/// Git says nothing of a file it was told to take for unchanged, or of a new one it was told not to
/// name. What stands there is somebody's text all the same.
#[test]
fn text_that_git_status_hides_is_kept_and_never_written_over() {
    let target = "decisions/2026-12-19-yolo-execution.md";
    for (rel, hides) in [
        (target, &["update-index", "--assume-unchanged", target][..]),
        (target, &["update-index", "--skip-worktree", target]),
        (
            "goals/new.md",
            &["config", "status.showUntrackedFiles", "no"],
        ),
    ] {
        for staged in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let root = world_repo(tmp.path());
            let page = id(rel);
            let text = read(&root, target).replacen("title: ", "title: My ", 1);
            if staged {
                write(&root, rel, "staged");
                git(&root, &["add", "--", rel]);
            }
            git(&root, hides);
            write(&root, rel, &text);
            let mut canon = Canon::open(&root).unwrap();
            assert!(matches!(canon.require_clean(&page), Err(Error::Dirty(_))));
            let put = canon.put_right(&page, &text, "2026-12-24T00:00:00Z", "proposal/1", None);
            assert!(matches!(put, Err(Error::Dirty(_))), "{hides:?}: {put:?}");
            assert_eq!(read(&root, rel), text);
            if staged {
                assert!(matches!(canon.keep_found(&page), Err(Error::Staged(_))));
                assert_eq!(git(&root, &["show", &format!(":./{rel}")]), "staged");
                continue;
            }
            let found = canon.keep_found(&page).unwrap().expect("a commit has it");
            assert_eq!(canon.committed(&found, &page).unwrap(), text);
            canon.require_clean(&page).unwrap();
            assert_eq!(canon.keep_found(&page).unwrap(), None);
        }
    }
}

/// A file that git writes to disk otherwise than it keeps it is no text of somebody's.
#[test]
fn line_ends_that_git_makes_are_not_taken_for_new_text() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let target = "decisions/2026-12-19-yolo-execution.md";
    git(&root, &["config", "core.autocrlf", "true"]);
    fs::remove_file(root.join(target)).unwrap();
    git(&root, &["checkout", "--", target]);
    assert!(read(&root, target).contains("\r\n"));
    let mut canon = Canon::open(&root).unwrap();
    canon.require_clean(&id(target)).unwrap();
    assert_eq!(canon.keep_found(&id(target)).unwrap(), None);
}

/// What a user's repository does at a commit can neither hold Theseus for ever nor reach its
/// screen. Whatever goes wrong, nothing is half done, no lock is left, and it can be tried again.
#[test]
fn a_hook_or_a_signer_that_waits_is_ended_and_says_why() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let target = "decisions/2026-12-19-yolo-execution.md";
    let before = read(&root, target);
    let hooks = tmp.path().join(".git/hooks");
    let hook = |name: &str, script: &str| {
        let at = hooks.join(name);
        fs::write(&at, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&at, fs::Permissions::from_mode(0o755)).unwrap();
    };
    let mut canon = Canon::open(&root).unwrap();
    canon.set_commit_limit(Duration::from_secs(1));
    let text = redraft(&root, target, "Again.");
    let change = Change::Update {
        id: id(target),
        text: text.clone(),
    };
    let p = canon.propose(change, "r", Author::Crew).unwrap();
    canon.approve(p, Approver::Human).unwrap();
    let mut stopped = |p| {
        let start = Instant::now();
        let e = canon.inscribe(p).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(20), "{e}");
        assert_eq!(read(&root, target), before, "{e}");
        assert_eq!(git(tmp.path(), &["status", "--porcelain"]), "", "{e}");
        assert!(!tmp.path().join(".git/index.lock").exists(), "{e}");
        e
    };

    // one that hears it is over, and one that does not
    for script in ["sleep 600", "trap '' TERM\nwhile :; do sleep 1; done"] {
        hook("pre-commit", script);
        let e = stopped(p);
        assert!(matches!(e, Error::Slow(..)), "{e}");
        assert!(e.to_string().contains("took longer than 1 second"), "{e}");
    }
    hook("pre-commit", "read x < /dev/tty || exit 1");
    let e = stopped(p);
    assert!(matches!(e, Error::Terminal(_)), "{e}");
    fs::remove_file(hooks.join("pre-commit")).unwrap();

    // a signer with nowhere to ask for its passphrase
    let signer = hooks.join("signer");
    hook(
        "signer",
        "echo 'gpg: signing failed: Inappropriate ioctl for device' >&2; exit 2",
    );
    git(
        tmp.path(),
        &["config", "gpg.program", signer.to_str().unwrap()],
    );
    git(tmp.path(), &["config", "commit.gpgsign", "true"]);
    let e = stopped(p);
    assert!(matches!(e, Error::Unsigned(_)), "{e}");
    assert!(e.to_string().contains("unlock it first"), "{e}");
    git(tmp.path(), &["config", "commit.gpgsign", "false"]);

    // stopped in a hook that runs after the commit: the commit is there, and so is the change
    hook("post-commit", "sleep 600");
    let commit = canon.inscribe(p).unwrap();
    assert_eq!(git(tmp.path(), &["rev-parse", "HEAD"]).trim(), commit);
    assert_eq!(read(&root, target), text);
}

/// A process that a hook leaves running holds git's output open; it is not waited for.
#[test]
fn what_a_hook_leaves_running_is_not_waited_for_and_what_it_rewrote_shows() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let target = "decisions/2026-12-19-yolo-execution.md";
    let hook = tmp.path().join(".git/hooks/pre-commit");
    let script = format!(
        "#!/bin/sh\nsleep 30 &\necho Rewritten. >> world/{target}\ngit add world/{target}\n"
    );
    fs::write(&hook, script).unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let mut canon = Canon::open(&root).unwrap();
    let text = redraft(&root, target, "Again.");
    let change = Change::Update {
        id: id(target),
        text: text.clone(),
    };
    let p = canon.propose(change, "r", Author::Crew).unwrap();
    canon.approve(p, Approver::Human).unwrap();
    let start = Instant::now();
    let commit = canon.inscribe(p).unwrap();
    assert!(start.elapsed() < Duration::from_secs(20));
    let has = canon.committed(&commit, &id(target)).unwrap();
    assert_eq!(has, text + "Rewritten.\n");
}

/// What a hook adds to a commit is in git's index too, or the next commit would undo it. What
/// somebody staged themselves stays staged.
#[test]
fn what_a_hook_adds_leaves_nothing_behind_in_the_index() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let target = "decisions/2026-12-19-yolo-execution.md";
    for name in ["toc", "mine"] {
        fs::write(tmp.path().join(name), "one\n").unwrap();
    }
    git(tmp.path(), &["add", "toc", "mine"]);
    git(tmp.path(), &["commit", "--quiet", "-m", "two files"]);
    fs::write(tmp.path().join("mine"), "staged\n").unwrap();
    git(tmp.path(), &["add", "mine"]);
    let hook = tmp.path().join(".git/hooks/pre-commit");
    let script = format!(
        "#!/bin/sh\necho Rewritten. >> world/{target}\necho two >> toc\necho hook > mine\ngit add world/{target} toc mine\n"
    );
    fs::write(&hook, script).unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let mut canon = Canon::open(&root).unwrap();
    let change = Change::Update {
        id: id(target),
        text: redraft(&root, target, "Again."),
    };
    let p = canon.propose(change, "r", Author::Crew).unwrap();
    canon.approve(p, Approver::Human).unwrap();
    canon.inscribe(p).unwrap();
    assert!(read(&root, target).ends_with("Rewritten.\n"));
    let staged = git(tmp.path(), &["diff", "--cached", "--name-only"]);
    assert_eq!(staged, "mine\n");
    assert_eq!(git(tmp.path(), &["show", ":mine"]), "staged\n");
    assert_eq!(git(tmp.path(), &["diff", "--name-only"]), "mine\n");
}

/// Canon.tla `Write`, `Inscribe` and a crash between them, seen from the files and git.
#[test]
fn a_marked_inscription_is_found_again_and_one_cut_off_is_put_back() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let target = "decisions/2026-12-19-yolo-execution.md";
    let text = redraft(&root, target, "One more line.");
    let mut canon = Canon::open(&root).unwrap();
    let kept = Kept {
        change: Change::Update {
            id: id(target),
            text: text.clone(),
        },
        rationale: "Say more".into(),
        by: Author::Crew,
        sovereign: false,
        base: Some(read(&root, target)),
    };
    let p = canon.restore(kept.clone());
    canon.approve(p, Approver::Human).unwrap();

    // stopped before anything is written, it stays approved
    let stop = canon.inscribe_marked(p, Some("m1"), |_| Err(Error::PenHeld));
    assert!(matches!(stop, Err(Error::PenHeld)));
    assert_eq!(read(&root, target), kept.base.clone().unwrap());
    assert_eq!(canon.inscribed("m1").unwrap(), None);

    let mut files = Vec::new();
    let commit = canon
        .inscribe_marked(p, Some("m1"), |f| {
            files = f.to_vec();
            Ok::<_, Error>(())
        })
        .unwrap();
    assert_eq!(canon.inscribed("m1").unwrap(), Some(commit));
    assert_eq!(
        canon.inscribed("m").unwrap(),
        None,
        "a mark is a whole word"
    );
    for (file, holds) in &files {
        assert_eq!(&read(&root, file.as_str()), holds);
    }

    // the same change again no longer fits what is there
    let p = canon.restore(kept);
    canon.approve(p, Approver::Human).unwrap();
    assert!(matches!(canon.inscribe(p), Err(Error::Conflict(_))));

    // what a crash leaves: a changed file, staged or not, and a new one
    write(&root, target, "half");
    write(&root, "goals/new.md", "half");
    git(tmp.path(), &["add", "world/goals/new.md"]);
    assert!(matches!(
        canon.require_clean(&id(target)),
        Err(Error::Dirty(_))
    ));
    canon.put_back(&id(target)).unwrap();
    canon.put_back(&id("goals/new.md")).unwrap();
    assert_eq!(read(&root, target), text);
    assert_eq!(git(tmp.path(), &["status", "--porcelain"]), "");
}

#[test]
fn one_hand_holds_the_pen() {
    let tmp = tempfile::tempdir().unwrap();
    let canon = Canon::open(world_repo(tmp.path())).unwrap();
    let wait = std::time::Duration::from_millis(50);
    let pen = canon.pen(wait).unwrap();
    assert!(matches!(canon.pen(wait), Err(Error::PenHeld)));
    drop(pen);
    canon.pen(wait).unwrap();
}

/// The sovereign's own words are theirs in git too, and theirs to have approved by another.
#[test]
fn the_sovereign_can_be_the_author_but_not_their_own_approver() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let create = Change::Create {
        id: id("goals/pears.md"),
        text: "---\ntype: Goal\ntitle: Pears\nstatus: draft\ntheseus:\n  horizon: epoch\n  relations:\n    - {rel: serves, to: ../world.md}\n---\n\nPears.\n".into(),
    };
    let p = canon.propose(create, "Pears", Author::Human).unwrap();
    assert!(canon.approve(p, Approver::Human).is_err());
    canon.approve(p, Approver::Captain).unwrap();
    canon.inscribe(p).unwrap();
    let message = git(tmp.path(), &["log", "-1", "--format=%B"]);
    assert!(
        message.contains("Proposed-by: human\nApproved-by: captain"),
        "{message}"
    );
}

#[test]
fn a_file_that_cannot_be_read_stops_no_change_but_its_own() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    fs::create_dir_all(root.join("crew")).unwrap();
    fs::write(root.join("crew/half.md"), b"---\ntype: Crew Role\n\xff").unwrap();
    fs::write(root.join("vision.md"), "no frontmatter\n").unwrap();
    let target = "decisions/2026-12-19-yolo-execution.md";
    let mut canon = Canon::open(&root).unwrap();
    let text = redraft(&root, target, "One more paragraph.");
    let change = Change::Update {
        id: id(target),
        text: text.clone(),
    };
    let p = canon.propose(change, "Say more", Author::Crew).unwrap();
    canon.approve(p, Approver::Captain).unwrap();
    canon.inscribe(p).unwrap();
    assert_eq!(read(&root, target), text);
    let files = git(tmp.path(), &["show", "--name-only", "--format=", "HEAD"]);
    assert_eq!(files, format!("world/{target}\nworld/log.md\n"));

    // the one that cannot be read is not written over
    let broken = Change::Create {
        id: id("crew/half.md"),
        text: "---\ntype: Crew Role\ntitle: Half\nstatus: draft\n---\n\nWork.\n".into(),
    };
    let refused = canon.propose(broken, "Start over", Author::Crew);
    let written = refused.and_then(|p| {
        canon.approve(p, Approver::Captain)?;
        canon.inscribe(p)
    });
    assert!(written.is_err());
    let bytes = fs::read(root.join("crew/half.md")).unwrap();
    assert!(bytes.ends_with(b"\xff"));
}
