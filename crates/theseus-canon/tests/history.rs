//! What git remembers of a World, and what is said when it remembers nothing.

mod common;

use common::{git, write};
use theseus_canon::{Bundle, ConceptId, History, Measure};

fn id(s: &str) -> ConceptId {
    ConceptId::new(s).unwrap()
}

/// A repository with a World in `world/` and a file beside it: three commits touch the World,
/// one does not, and `goals/first.md` was `goals/old.md` before.
fn repo(d: &std::path::Path) -> History {
    let goal = "---\ntype: Goal\ntitle: First\n---\n\nTen customers.\n\nMore of the same.\n";
    write(d, "world/world.md", "---\ntype: World\ntitle: W\n---\n");
    write(d, "world/goals/old.md", goal);
    for args in [
        &["init", "--quiet", "--initial-branch=main"][..],
        &["config", "user.name", "Test"],
        &["config", "user.email", "test@example.invalid"],
        &["config", "commit.gpgsign", "false"],
    ] {
        git(d, args);
    }
    commit(d, "seed");
    std::fs::rename(d.join("world/goals/old.md"), d.join("world/goals/first.md")).unwrap();
    commit(d, "rename the goal");
    write(d, "src/main.rs", "fn main() {}\n");
    commit(d, "code");
    write(d, "world/goals/first.md", &goal.replace("Ten", "Twenty"));
    write(d, "README.md", "hello\n");
    commit(d, "canon: ask for more");
    History::new(d.join("world"))
}

fn commit(d: &std::path::Path, message: &str) {
    git(d, &["add", "."]);
    git(d, &["commit", "--quiet", "-m", message]);
}

#[test]
fn a_concepts_history_follows_its_renames_and_shows_each_change() {
    let tmp = tempfile::tempdir().unwrap();
    let h = repo(tmp.path());
    let commits = h.of(&id("goals/first.md")).unwrap();
    assert!(!commits.more);
    let said: Vec<_> = commits
        .list
        .iter()
        .map(|c| (c.subject.as_str(), c.paths.join(" ")))
        .collect();
    assert_eq!(
        said,
        [
            ("canon: ask for more", "goals/first.md".to_owned()),
            ("rename the goal", "goals/old.md goals/first.md".to_owned()),
            ("seed", "goals/old.md".to_owned()),
        ]
    );
    assert!(commits.list[0].utc().unwrap().ends_with('Z'));

    let diff = |i: usize| {
        let c = &commits.list[i];
        h.diff(&c.hash, &c.paths).unwrap().text
    };
    assert!(diff(0).contains("-Ten customers.\n+Twenty customers.\n"));
    assert!(diff(1).contains("rename from goals/old.md"), "{}", diff(1));
    assert!(diff(2).contains("+Ten customers."), "{}", diff(2));
    assert!(!diff(2).contains("world.md"), "only what was asked about");
}

#[test]
fn recent_changes_are_the_worlds_own() {
    let tmp = tempfile::tempdir().unwrap();
    let h = repo(tmp.path());
    let all = h.recent(10).unwrap();
    let subjects: Vec<_> = all.list.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(subjects, ["canon: ask for more", "rename the goal", "seed"]);
    let whole = h.diff(&all.list[0].hash, &[]).unwrap();
    assert!(whole.text.contains("+Twenty") && !whole.text.contains("README"));
    let some = h.recent(2).unwrap();
    assert!(some.list.len() == 2 && some.more && !all.more);
}

#[test]
fn head_moves_with_a_commit_and_only_then() {
    let tmp = tempfile::tempdir().unwrap();
    let h = repo(tmp.path());
    let before = h.head().unwrap();
    write(tmp.path(), "world/note.md", "a note\n");
    assert_eq!(h.head().as_ref(), Some(&before));
    commit(tmp.path(), "a note");
    let after = h.head().unwrap();
    assert_ne!(after, before);
    git(tmp.path(), &["pack-refs", "--all"]);
    assert_ne!(
        h.head().unwrap(),
        after,
        "a packed ref still stands somewhere"
    );
    // a linked worktree has a history of its own
    git(tmp.path(), &["worktree", "add", "--quiet", "side"]);
    let side = History::new(tmp.path().join("side/world"));
    assert!(side.head().is_some());
    assert_eq!(side.recent(10).unwrap().list.len(), 4);
}

#[test]
fn a_world_without_a_repository_or_a_commit_has_no_history() {
    let tmp = tempfile::tempdir().unwrap();
    let world = tmp.path().join("world");
    let h = History::new(&world);
    assert_eq!(h.head(), None, "no folder yet");
    write(tmp.path(), "world/world.md", "---\ntype: World\n---\n");
    assert_eq!(h.head(), None);
    assert!(h.recent(10).is_err());
    git(tmp.path(), &["init", "--quiet", "--initial-branch=main"]);
    assert!(h.head().is_some());
    assert_eq!(h.recent(10).unwrap().list, []);
    assert_eq!(h.of(&id("world.md")).unwrap().list, []);
}

#[test]
fn a_malformed_measure_does_not_break_the_world() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "goals/g.md",
        "---\ntype: Goal\ntheseus:\n  horizon: epoch\n  due: 2027-03-31\n  measures:\n    - {name: customers, current: 3, target: 10}\n    - {name: joy, current: lots}\n---\n",
    );
    let world = Bundle::load(tmp.path()).unwrap();
    assert_eq!(world.diagnostics(), []);
    let g = world.read("goals/g.md").unwrap();
    assert_eq!(g.due.as_deref(), Some("2027-03-31"));
    assert_eq!(g.measures[0].share(), Some(0.3));
    assert_eq!(
        g.measures[1],
        Measure::Text("name: joy, current: lots".into())
    );
}

/// What a page was called stands in the commit, whatever became of it since.
#[test]
fn a_page_is_named_as_it_was_at_a_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let h = repo(d);
    let rule = |said: &str| {
        format!("---\ntype: Way\ntitle: {said}\ntheseus:\n  said: {said}\n---\n\n> x\n")
    };
    let goal = |title: &str| {
        format!(
            "---\ntype: Goal\ntitle: {title}\ntheseus:\n  relations:\n    - {{rel: serves, to: ../world.md}}\n---\n"
        )
    };
    for (page, text, message) in [
        (
            "always/rule-1.md",
            rule("one emoji"),
            "canon: creation always/rule-1.md",
        ),
        (
            "goals/ship.md",
            goal("Ship it"),
            "canon: creation goals/ship.md",
        ),
        (
            "always/rule-1.md",
            rule("two emoji"),
            "canon: update always/rule-1.md",
        ),
        (
            "goals/ship.md",
            goal("Sell it"),
            "canon: update goals/ship.md",
        ),
        (
            "always/rule-1.md",
            rule("no emoji"),
            "canon: update always/rule-1.md",
        ),
    ] {
        write(d, &format!("world/{page}"), &text);
        commit(d, message);
    }
    std::fs::remove_file(d.join("world/always/rule-1.md")).unwrap();
    std::fs::remove_file(d.join("world/goals/ship.md")).unwrap();
    commit(d, "take away always/rule-1.md and goals/ship.md");

    let mut all = h.recent(20).unwrap().list;
    all.truncate(6);
    all.reverse();
    let titles: Vec<String> = (all.iter())
        .map(|c| c.titles.values().cloned().collect::<Vec<_>>().join(", "))
        .collect();
    assert_eq!(
        titles,
        [
            "one emoji",
            "Ship it",
            "two emoji",
            "Sell it",
            "no emoji",
            "no emoji, Sell it"
        ]
    );
    // one by one, a page that the commit did not touch, one that was never there, and no such commit
    let name = |i: usize, page: &str| h.name(&all[i].hash, page);
    assert_eq!(name(1, "always/rule-1.md").as_deref(), Some("one emoji"));
    assert_eq!(name(5, "goals/first.md").as_deref(), Some("First"));
    assert_eq!(name(0, "goals/ship.md"), None);
    assert_eq!(h.name("c0ffee", "goals/ship.md"), None);
    assert_eq!(name(0, "a\nb.md"), None);

    // the whole World of then, with the way up
    let then = h.world(&all[1].hash).unwrap();
    assert_eq!(
        then.read("goals/ship.md").unwrap().title.as_deref(),
        Some("Ship it")
    );
    assert_eq!(
        then.why("goals/ship.md").unwrap().top().as_str(),
        "world.md"
    );
    assert!(then.contains_file("goals/first.md") && !then.contains_file("README.md"));
    assert!(h.world("c0ffee").is_err());
}

/// More pages than fit in one question to git, and one of them larger than a pipe holds.
#[test]
fn a_long_history_is_named_in_one_go() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let h = repo(d);
    let long = "word ".repeat(40_000);
    for i in 0..1_200 {
        let body = if i == 7 { long.as_str() } else { "x" };
        let text = format!("---\ntype: Note\ntitle: Note {i}\n---\n\n{body}\n");
        write(d, &format!("world/notes/{i}.md"), &text);
    }
    commit(d, "many");
    let head = h.commit().unwrap();
    let pages: Vec<String> = (0..1_200).map(|i| format!("notes/{i}.md")).collect();
    let asked: Vec<_> = pages.iter().map(|p| (head.as_str(), p.as_str())).collect();
    let names = h.names(&asked);
    for (i, name) in names.iter().enumerate() {
        assert_eq!(name.as_deref(), Some(format!("Note {i}").as_str()));
    }
    assert_eq!(h.world(&head).unwrap().concepts().count(), 1_202);
}
