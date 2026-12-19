//! How knowledge matures and stays navigable: verification, index upkeep, relation warnings, and
//! sealing under contention. Every write goes to a temporary git repository.

mod common;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Barrier};
use std::thread;

use common::{git, read, real_world, world_repo, write};
use theseus_canon::{
    Approver, Author, Bundle, Canon, Change, ConceptId, Error, Status, Verifier, Warning,
};

fn id(s: &str) -> ConceptId {
    ConceptId::new(s).unwrap()
}

fn head(repo: &Path) -> String {
    git(repo, &["rev-parse", "HEAD"]).trim().to_owned()
}

fn owner() -> Verifier {
    Verifier::Human("owner".into())
}

fn tlc() -> Verifier {
    Verifier::Process("tlc".into())
}

/// Proposes, approves, and inscribes `change`, returning the commit.
fn inscribe(canon: &mut Canon, change: Change, by: Author, approver: Approver) -> String {
    let p = canon.propose(change, "Test change", by).unwrap();
    canon.approve(p, approver).unwrap();
    canon.inscribe(p).unwrap()
}

/// The concept's text as a new draft: changed content, so earlier verifications no longer count.
fn redraft(root: &Path, target: &ConceptId) -> Change {
    let text =
        read(root, target.as_str()).replacen("status: stable", "status: draft", 1) + "\nRevised.\n";
    Change::Update {
        id: target.clone(),
        text,
    }
}

fn status(canon: &Canon, target: &ConceptId) -> Option<Status> {
    canon.bundle().read(target.as_str()).unwrap().status
}

const DECISION: &str = "---\ntype: Decision\ntitle: Verify before trusting\nstatus: draft\ntheseus:\n  relations:\n    - {rel: embodies, to: ../philosophy/ship-of-theseus.md}\n---\n\n# Verify before trusting\n\nEmbodies the [Ship](../philosophy/ship-of-theseus.md).\n";

const PRINCIPLE: &str =
    "---\ntype: Principle\ntitle: Proofs are planks\nstatus: draft\n---\n\n# Proofs are planks\n";

#[test]
fn a_human_verification_makes_a_draft_stable_in_one_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let target = id("decisions/2026-12-20-verify.md");
    let created = inscribe(
        &mut canon,
        Change::Create {
            id: target.clone(),
            text: DECISION.into(),
        },
        Author::Crew,
        Approver::Captain,
    );
    assert_eq!(status(&canon, &target), Some(Status::Draft));

    let hash = canon.verify(&target, owner()).unwrap();

    assert_eq!(head(tmp.path()), hash);
    assert_eq!(
        git(
            tmp.path(),
            &["rev-list", "--count", &format!("{created}..{hash}")]
        )
        .trim(),
        "1"
    );
    assert_eq!(
        git(tmp.path(), &["show", "--name-status", "--format=", "HEAD"]),
        format!("M\tworld/{target}\nM\tworld/log.md\n")
    );
    assert_eq!(
        git(tmp.path(), &["log", "-1", "--format=%B"]),
        format!("canon: verify {target}\n\nVerified-by: human:owner\n\n")
    );
    let diff = git(
        tmp.path(),
        &[
            "show",
            "--format=",
            "-U0",
            "HEAD",
            "--",
            &format!("world/{target}"),
        ],
    );
    let changed: Vec<&str> = diff
        .lines()
        .filter(|l| l.starts_with(['+', '-']) && !l.starts_with("+++") && !l.starts_with("---"))
        .collect();
    assert_eq!(
        changed[..3],
        ["-status: draft", "+status: stable", "+verified:"]
    );
    assert!(
        changed[3].starts_with("+  - {by: \"human:owner\", at: \"") && changed.len() == 4,
        "{changed:?}"
    );
    assert_eq!(git(tmp.path(), &["status", "--porcelain"]), "");

    let concept = canon.bundle().read(target.as_str()).unwrap();
    assert_eq!(concept.status, Some(Status::Stable));
    assert_eq!(concept.verified.len(), 1);
    assert_eq!(concept.verified[0].by, "human:owner");
    assert!(
        chrono::DateTime::parse_from_rfc3339(&concept.verified[0].at).is_ok(),
        "{}",
        concept.verified[0].at
    );
    let log = read(&root, "log.md");
    assert!(log.contains("- Verification: [Verify before trusting](decisions/2026-12-20-verify.md) — by human:owner; now stable\n"), "{log}");
    assert!(canon.bundle().diagnostics().is_empty());
}

#[test]
fn only_committed_live_content_can_be_verified() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let target = id("decisions/2026-12-20-verify.md");
    inscribe(
        &mut canon,
        Change::Create {
            id: target.clone(),
            text: DECISION.into(),
        },
        Author::Crew,
        Approver::Captain,
    );
    let before = head(tmp.path());

    write(
        &root,
        target.as_str(),
        &(DECISION.to_owned() + "An edit nobody committed.\n"),
    );
    assert!(matches!(
        canon.verify(&target, owner()),
        Err(Error::Uncommitted(_))
    ));
    write(&root, target.as_str(), DECISION);
    assert!(matches!(
        canon.verify(&id("decisions/none.md"), owner()),
        Err(Error::Missing(_))
    ));
    assert!(matches!(
        canon.verify(&id("index.md"), owner()),
        Err(Error::NoStatus(_))
    ));
    let page =
        "---\ntype: Logbook\ntitle: Logbook 2026-12-20\nstatus: stable\n---\n\n# 2026-12-20\n";
    let sealed = canon
        .seal_logbook("2026-12-20".parse().unwrap(), page)
        .unwrap();
    assert!(matches!(
        canon.verify(&id("logbook/2026-12-20.md"), owner()),
        Err(Error::Sealed(_))
    ));

    assert_eq!(head(tmp.path()), sealed);
    assert_eq!(
        git(
            tmp.path(),
            &["rev-list", "--count", &format!("{before}..HEAD")]
        )
        .trim(),
        "1",
        "only the seal committed"
    );
    assert_eq!(git(tmp.path(), &["status", "--porcelain"]), "");
    assert_eq!(status(&canon, &target), Some(Status::Draft));
}

#[test]
fn an_author_cannot_verify_their_own_content() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let target = id("decisions/2026-12-20-verify.md");
    inscribe(
        &mut canon,
        Change::Create {
            id: target.clone(),
            text: DECISION.into(),
        },
        Author::Captain,
        Approver::Human,
    );
    let before = head(tmp.path());

    assert!(
        matches!(canon.verify(&target, Verifier::Captain), Err(Error::SelfVerification(ref at)) if *at == target)
    );
    assert_eq!(head(tmp.path()), before);
    assert_eq!(git(tmp.path(), &["status", "--porcelain"]), "");
    assert_eq!(status(&canon, &target), Some(Status::Draft));

    canon.verify(&target, Verifier::Auditor).unwrap();
    assert_eq!(status(&canon, &target), Some(Status::Stable));
    assert!(matches!(
        canon.verify(&target, Verifier::Auditor),
        Err(Error::AlreadyVerified(_, Verifier::Auditor))
    ));

    // New content by the Crew: the Auditor's verification was for the old content, and the
    // Captain is no longer the author.
    inscribe(
        &mut canon,
        redraft(&root, &target),
        Author::Crew,
        Approver::Captain,
    );
    assert_eq!(status(&canon, &target), Some(Status::Draft));
    canon.verify(&target, Verifier::Auditor).unwrap();
    canon.verify(&target, Verifier::Captain).unwrap();
    let by: Vec<&str> = canon
        .bundle()
        .read(target.as_str())
        .unwrap()
        .verified
        .iter()
        .map(|v| v.by.as_str())
        .collect();
    assert_eq!(by, ["auditor", "auditor", "captain"]);
}

#[test]
fn a_process_alone_cannot_make_philosophy_stable() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let target = id("philosophy/proofs.md");
    inscribe(
        &mut canon,
        Change::Create {
            id: target.clone(),
            text: PRINCIPLE.into(),
        },
        Author::Crew,
        Approver::Human,
    );

    let hash = canon.verify(&target, tlc()).unwrap();
    assert_eq!(
        head(tmp.path()),
        hash,
        "the verification is committed even though it does not promote"
    );
    assert_eq!(status(&canon, &target), Some(Status::Draft));
    assert_eq!(
        canon.bundle().read(target.as_str()).unwrap().verified[0].by,
        "process:tlc"
    );
    assert!(
        read(&root, "log.md").contains(
            "- Verification: [Proofs are planks](philosophy/proofs.md) — by process:tlc\n"
        )
    );
    assert!(matches!(
        canon.verify(&target, tlc()),
        Err(Error::AlreadyVerified(..))
    ));

    canon.verify(&target, owner()).unwrap();
    assert_eq!(status(&canon, &target), Some(Status::Stable));

    // The file still lists the human, but that verification was for the old content.
    inscribe(
        &mut canon,
        redraft(&root, &target),
        Author::Crew,
        Approver::Human,
    );
    canon.verify(&target, tlc()).unwrap();
    let concept = canon.bundle().read(target.as_str()).unwrap();
    assert!(concept.verified.iter().any(|v| v.by == "human:owner"));
    assert_eq!(concept.status, Some(Status::Draft));
}

#[test]
fn a_verifier_is_one_of_four_kinds_and_its_name_cannot_smuggle_a_trailer() {
    assert_eq!("human:owner".parse::<Verifier>().unwrap(), owner());
    assert_eq!(
        "process:tlc".parse::<Verifier>().unwrap().to_string(),
        "process:tlc"
    );
    assert_eq!("auditor".parse::<Verifier>().unwrap(), Verifier::Auditor);
    for bad in [
        "crew",
        "human:",
        "robot:x",
        "human:a b",
        "process:tlc\nVerified-by: human:owner",
    ] {
        assert!(
            matches!(bad.parse::<Verifier>(), Err(Error::BadVerifier(_))),
            "{bad:?}"
        );
    }

    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let target = id("philosophy/proofs.md");
    inscribe(
        &mut canon,
        Change::Create {
            id: target.clone(),
            text: PRINCIPLE.into(),
        },
        Author::Crew,
        Approver::Human,
    );
    let before = head(tmp.path());
    let smuggler = Verifier::Process("tlc\n\nVerified-by: human:owner".into());
    assert!(matches!(
        canon.verify(&target, smuggler),
        Err(Error::BadVerifier(_))
    ));
    assert_eq!(head(tmp.path()), before);
}

#[test]
fn a_creation_joins_its_directorys_index_in_the_same_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let target = id("decisions/2026-12-20-verify.md");
    let index = read(&root, "decisions/index.md");

    inscribe(
        &mut canon,
        Change::Create {
            id: target.clone(),
            text: DECISION.into(),
        },
        Author::Crew,
        Approver::Captain,
    );
    assert_eq!(
        git(tmp.path(), &["show", "--name-status", "--format=", "HEAD"]),
        format!("A\tworld/{target}\nM\tworld/decisions/index.md\nM\tworld/log.md\n")
    );
    assert_eq!(
        read(&root, "decisions/index.md"),
        index + "- [2026-12-20-verify.md](2026-12-20-verify.md) — Verify before trusting\n"
    );
    assert!(canon.bundle().diagnostics().is_empty());

    inscribe(
        &mut canon,
        redraft(&root, &target),
        Author::Crew,
        Approver::Captain,
    );
    assert_eq!(
        git(tmp.path(), &["show", "--name-status", "--format=", "HEAD"]),
        format!("M\tworld/{target}\nM\tworld/log.md\n")
    );

    // The bundle root's index has OKF frontmatter; the entry still goes under the last one.
    let glossary = "---\ntype: Observation\ntitle: Glossary\nstatus: draft\n---\n\n# Glossary\n";
    let root_index = read(&root, "index.md");
    inscribe(
        &mut canon,
        Change::Create {
            id: id("glossary.md"),
            text: glossary.into(),
        },
        Author::Crew,
        Approver::Captain,
    );
    assert_eq!(
        read(&root, "index.md"),
        root_index + "- [glossary.md](glossary.md) — Glossary\n"
    );

    let first = "---\ntype: Observation\ntitle: First\nstatus: draft\n---\n";
    inscribe(
        &mut canon,
        Change::Create {
            id: id("observations/first.md"),
            text: first.into(),
        },
        Author::Crew,
        Approver::Captain,
    );
    assert!(
        !root.join("observations/index.md").exists(),
        "a directory without an index does not get one"
    );
    assert_eq!(git(tmp.path(), &["status", "--porcelain"]), "");
}

const PAGE: &str = "---\ntype: Logbook\ntitle: Logbook 2026-12-20\nstatus: stable\n---\n\n# 2026-12-20\n\n- First watch.\n";

#[test]
fn of_two_concurrent_seals_of_one_day_exactly_one_lands() {
    for round in 0..24 {
        let tmp = tempfile::tempdir().unwrap();
        let root = world_repo(tmp.path());
        let start = Arc::new(Barrier::new(2));
        let racers: Vec<_> = (0..2)
            .map(|n| {
                let (root, start) = (root.clone(), Arc::clone(&start));
                let page = PAGE.replace("First watch", &format!("Watch kept by sealer {n}"));
                thread::spawn(move || {
                    let mut canon = Canon::open(&root).unwrap();
                    start.wait();
                    let sealed = canon.seal_logbook("2026-12-20".parse().unwrap(), &page);
                    (page, sealed)
                })
            })
            .collect();
        let results: Vec<(String, Result<String, Error>)> =
            racers.into_iter().map(|r| r.join().unwrap()).collect();

        let won: Vec<&(String, Result<String, Error>)> =
            results.iter().filter(|(_, r)| r.is_ok()).collect();
        assert_eq!(won.len(), 1, "round {round}: {results:?}");
        assert!(
            results
                .iter()
                .any(|(_, r)| matches!(r, Err(Error::Sealed(_)))),
            "round {round}: {results:?}"
        );
        let (page, Ok(hash)) = won[0] else {
            unreachable!()
        };
        assert_eq!(&read(&root, "logbook/2026-12-20.md"), page, "round {round}");
        assert_eq!(
            &git(tmp.path(), &["show", "HEAD:world/logbook/2026-12-20.md"]),
            page,
            "round {round}"
        );
        assert_eq!(&head(tmp.path()), hash, "round {round}");
        assert_eq!(
            git(tmp.path(), &["status", "--porcelain"]),
            "",
            "round {round}"
        );
        assert_eq!(
            read(&root, "log.md")
                .matches("- Seal: [Logbook 2026-12-20]")
                .count(),
            1,
            "round {round}"
        );
    }
}

#[test]
fn a_relation_outside_the_vocabulary_is_a_warning_that_blocks_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = world_repo(tmp.path());
    let mut canon = Canon::open(&root).unwrap();
    let hunch = id("observations/hunch.md");
    let text = "---\ntype: Observation\ntitle: Hunch\nstatus: draft\ntheseus:\n  relations:\n    - {rel: evidences, to: ../architecture/knowledge-store.md}\n    - {rel: inspired_by, to: ../philosophy/ship-of-theseus.md}\n---\n";
    inscribe(
        &mut canon,
        Change::Create {
            id: hunch.clone(),
            text: text.into(),
        },
        Author::Crew,
        Approver::Captain,
    );

    assert!(canon.bundle().diagnostics().is_empty());
    let mine = |bundle: &Bundle| -> Vec<Warning> {
        bundle
            .warnings()
            .into_iter()
            .filter(|w| matches!(w, Warning::UnknownRelation { id, .. } if *id == hunch))
            .collect()
    };
    let warnings = mine(canon.bundle());
    assert_eq!(
        warnings,
        [Warning::UnknownRelation {
            id: hunch.clone(),
            rel: "inspired_by".into()
        }]
    );
    assert_eq!(
        warnings[0].to_string(),
        "observations/hunch.md: relation `inspired_by` is not in the vocabulary"
    );

    // A World defines its own relations in a row of ontology/relations.md.
    let vocabulary = read(&root, "ontology/relations.md");
    let last_row = vocabulary.lines().rfind(|l| l.starts_with('|')).unwrap();
    let extended = vocabulary.replacen(
        last_row,
        &format!("{last_row}\n| `inspired_by` | * → * | Took the idea from | `inspired` |"),
        1,
    );
    write(&root, "ontology/relations.md", &extended);
    assert_eq!(mine(&Bundle::load(&root).unwrap()), []);
}

#[test]
fn the_real_world_stays_within_its_relation_vocabulary() {
    let warnings = Bundle::load(real_world()).unwrap().warnings();
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// A World without its own `ontology/relations.md` still knows every relation Theseus's World
/// defines there.
#[test]
fn the_core_vocabulary_is_the_one_theseus_world_defines() {
    let table = read(&real_world(), "ontology/relations.md");
    let names: BTreeSet<&str> = table
        .lines()
        .filter(|l| l.starts_with('|'))
        .flat_map(|row| {
            let cells: Vec<&str> = row.trim_matches('|').split('|').collect();
            [cells[0], cells[cells.len() - 1]]
        })
        .flat_map(|cell| cell.split('`').skip(1).step_by(2))
        .collect();
    assert!(
        names.contains("serves") && names.contains("formalized_by"),
        "{names:?}"
    );

    let tmp = tempfile::tempdir().unwrap();
    let relations: String = names
        .iter()
        .map(|rel| format!("    - {{rel: {rel}, to: b.md}}\n"))
        .collect();
    write(
        tmp.path(),
        "a.md",
        &format!("---\ntype: Observation\ntheseus:\n  relations:\n{relations}---\n"),
    );
    write(tmp.path(), "b.md", "---\ntype: Observation\n---\n");
    let bundle = Bundle::load(tmp.path()).unwrap();
    assert_eq!(bundle.related("a.md", None).len(), names.len());
    assert_eq!(bundle.warnings(), []);
}
