mod common;

use std::fs;
use std::path::Path;

use common::{copy_world, read, real_world, write};
use theseus_canon::{Bundle, Canon, ConceptId, Diagnostic, Hop, ThreadEnd};

fn id(s: &str) -> ConceptId {
    ConceptId::new(s).unwrap()
}

fn markdown_with_frontmatter(dir: &Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|path| match path.is_dir() {
            true => markdown_with_frontmatter(&path),
            false => {
                let md = path.extension().is_some_and(|ext| ext == "md");
                usize::from(md && fs::read_to_string(&path).unwrap().starts_with("---\n"))
            }
        })
        .sum()
}

#[test]
fn the_real_world_loads_clean() {
    let world = Bundle::load(real_world()).unwrap();
    let diagnostics = world.diagnostics();
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    let concepts = world.concepts().count();
    let expected = markdown_with_frontmatter(&real_world());
    println!(
        "real world: {concepts} concepts, {expected} .md files with frontmatter, 0 diagnostics"
    );
    assert_eq!(concepts, expected);
    let charter = world.read("philosophy/charter.md").unwrap();
    assert_eq!(charter.ty.as_deref(), Some("Charter"));
    assert_eq!(charter.verified[0].by, "human:owner");
    let heading = charter
        .body()
        .strip_prefix("\n# ")
        .and_then(|b| b.lines().next())
        .unwrap_or_default();
    assert!(heading.contains("Theseus"), "{}", charter.body());
}

#[test]
fn a_broken_copy_reports_each_break() {
    let tmp = tempfile::tempdir().unwrap();
    let root = copy_world(tmp.path());
    let tui = read(&root, "architecture/tui.md").replacen("type: Design\n", "", 1);
    write(&root, "architecture/tui.md", &tui);
    let logbook = read(&root, "decisions/2026-12-19-logbook.md").replacen(
        "  relations:\n",
        "  relations:\n    - {rel: embodies, to: ../philosophy/nope.md}\n",
        1,
    );
    write(&root, "decisions/2026-12-19-logbook.md", &logbook);
    let relations = read(&root, "ontology/relations.md")
        + "\n[gone](gone.md) [spec](../../spec/Gone.tla#x) `[code](not-a-link.md)`\n";
    write(&root, "ontology/relations.md", &relations);
    let log = read(&root, "log.md") + "\n- [missing page](missing.html)\n";
    write(&root, "log.md", &log);
    write(&root, "notes/plain.md", "# no frontmatter\n");
    write(&root, "notes/bad.md", "---\ntype: [unclosed\n---\n");

    let diagnostics = Bundle::load(&root).unwrap().diagnostics();

    let expected = vec![
        Diagnostic::BadFrontmatter {
            id: id("notes/bad.md"),
            error: "".into(),
        },
        Diagnostic::MissingType {
            id: id("architecture/tui.md"),
        },
        Diagnostic::MissingType {
            id: id("notes/plain.md"),
        },
        Diagnostic::DanglingRelation {
            id: id("decisions/2026-12-19-logbook.md"),
            rel: "embodies".into(),
            to: "philosophy/nope.md".into(),
        },
        Diagnostic::BrokenLink {
            id: id("log.md"),
            target: "missing.html".into(),
        },
        Diagnostic::BrokenLink {
            id: id("ontology/relations.md"),
            target: "../../spec/Gone.tla#x".into(),
        },
        Diagnostic::BrokenLink {
            id: id("ontology/relations.md"),
            target: "gone.md".into(),
        },
    ];
    let mut got = diagnostics.clone();
    for d in &mut got {
        if let Diagnostic::BadFrontmatter { error, .. } = d {
            *error = "".into();
        }
    }
    got.sort();
    let mut expected = expected;
    expected.sort();
    for d in &diagnostics {
        println!("{d}");
    }
    assert_eq!(got, expected);
}

#[test]
fn why_on_the_real_world_climbs_to_the_top_of_the_thread() {
    let world = Bundle::load(real_world()).unwrap();
    for start in [
        "architecture/fantasy-tasks.md",
        "architecture/crew-swarm.md",
        "ontology/relations.md",
    ] {
        let why = world.why(start).unwrap();
        println!("why {why}");
        assert_eq!(
            why.end,
            ThreadEnd::Unreached,
            "world.md holds the Vision but no thread reaches it"
        );
        let top = world.read(why.top().as_str()).unwrap();
        assert!(top.is_type("Principle"), "{why}");
        assert!(
            world.why(top.id.as_str()).unwrap().hops.is_empty(),
            "the top has nothing above it"
        );
    }
    let why = world.why("architecture/crew-swarm.md").unwrap();
    assert_eq!(
        why.hops,
        [
            Hop {
                rel: "embodies".into(),
                to: id("philosophy/charter.md")
            },
            Hop {
                rel: "derived_from".into(),
                to: id("philosophy/ship-of-theseus.md")
            },
        ]
    );
    assert!(world.why("no/such.md").is_none());
}

const GOAL: &str =
    "---\ntype: Goal\nstatus: draft\ntheseus:\n  horizon: HORIZON\n  relations:\nRELS---\n";

fn goal(horizon: &str, rels: &str) -> String {
    GOAL.replace("HORIZON", horizon).replace("RELS", rels)
}

#[test]
fn why_follows_serves_to_the_vision_through_either_side_of_a_relation() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(
        root,
        "world.md",
        "---\ntype: World\ntheseus:\n  relations:\n    - {rel: grounded_in, to: philosophy/p.md}\n---\n",
    );
    write(root, "philosophy/p.md", "---\ntype: Principle\n---\n");
    write(
        root,
        "thread/epoch.md",
        &goal("epoch", "    - {rel: serves, to: ../world.md}\n"),
    );
    write(
        root,
        "thread/voyage.md",
        &goal("voyage", "    - {rel: serves, to: epoch.md}\n"),
    );
    write(
        root,
        "decisions/d.md",
        "---\ntype: Decision\ntheseus:\n  relations:\n    - {rel: produces, to: ../obs.md}\n    - {rel: embodies, to: ../philosophy/p.md}\n---\n",
    );
    write(
        root,
        "obs.md",
        "---\ntype: Observation\ntheseus:\n  relations:\n    - {rel: derived_from, to: thread/voyage.md}\n---\n",
    );

    let why = Bundle::load(root).unwrap().why("obs.md").unwrap();
    assert_eq!(why.end, ThreadEnd::Vision);
    assert_eq!(
        why.hops,
        [
            Hop {
                rel: "derived_from".into(),
                to: id("thread/voyage.md")
            },
            Hop {
                rel: "serves".into(),
                to: id("thread/epoch.md")
            },
            Hop {
                rel: "serves".into(),
                to: id("world.md")
            },
        ]
    );

    fs::remove_file(root.join("world.md")).unwrap();
    write(root, "thread/epoch.md", &goal("epoch", ""));
    let why = Bundle::load(root).unwrap().why("obs.md").unwrap();
    assert_eq!(why.end, ThreadEnd::NoVision);
    assert_eq!(why.top(), &id("thread/epoch.md"));
    let produced = Bundle::load(root).unwrap();
    let via_decision = produced.why("decisions/d.md").unwrap();
    assert_eq!(via_decision.top(), &id("philosophy/p.md"));
}

#[test]
fn search_is_case_insensitive_and_ranks_titles_first() {
    let world = Bundle::load(real_world()).unwrap();
    let ids = |q: &str| {
        world
            .search(q)
            .into_iter()
            .map(|c| c.id.to_string())
            .collect::<Vec<_>>()
    };
    assert!(ids("ledger").contains(&"architecture/knowledge-store.md".to_owned()));
    assert_eq!(ids("LEDGER"), ids("ledger"));
    // A word of the thread's own title, whatever language the World is written in.
    let thread = world.read("philosophy/ariadnes-thread.md").unwrap();
    let word = thread
        .title
        .as_deref()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_lowercase();
    let hits = world.search(&word);
    assert!(
        hits[0]
            .title
            .as_deref()
            .unwrap_or("")
            .to_lowercase()
            .contains(&word),
        "{word}: a title hit ranks first"
    );
    assert!(hits.iter().any(|c| c.id == thread.id), "{word}");
    assert!(ids("sqlite ledger").contains(&"architecture/knowledge-store.md".to_owned()));
    assert!(ids("zzzz-not-in-any-file").is_empty());
}

#[test]
fn related_returns_edges_in_both_directions() {
    let world = Bundle::load(real_world()).unwrap();
    let embodied = world.related("philosophy/charter.md", Some("embodies"));
    assert!(
        embodied
            .iter()
            .any(|e| e.from.as_str() == "architecture/crew-swarm.md"
                && e.to.as_str() == "philosophy/charter.md")
    );
    let all = world.related("philosophy/charter.md", None);
    assert!(
        all.iter()
            .any(|e| e.from.as_str() == "philosophy/charter.md" && e.rel == "derived_from")
    );
    assert!(all.len() > embodied.len());
}

#[test]
fn history_reads_git_log_for_a_concept() {
    let canon = Canon::open(real_world()).unwrap();
    let history = canon.history(&id("philosophy/charter.md")).unwrap();
    assert!(!history.is_empty());
    println!(
        "philosophy/charter.md: {} commits, newest {:?}",
        history.len(),
        history[0].subject
    );
}
