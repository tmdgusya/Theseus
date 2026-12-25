//! `goal_in_state` changes the state and nothing else, however the header is laid out.

use theseus_canon::{Bundle, ConceptId, goal_in_state};

fn bundle(theseus: &str, rest: &str) -> (tempfile::TempDir, Bundle, ConceptId) {
    let dir = tempfile::tempdir().unwrap();
    let page = format!("---\ntype: Goal\ntitle: A\n{rest}{theseus}---\n\nBody\nstate: no\n");
    std::fs::write(dir.path().join("a.md"), page).unwrap();
    std::fs::write(
        dir.path().join("world.md"),
        "---\ntype: World\ntitle: W\n---\n",
    )
    .unwrap();
    let bundle = Bundle::load(dir.path()).unwrap();
    (dir, bundle, ConceptId::new("a.md").unwrap())
}

#[test]
fn only_the_state_and_the_draft_change() {
    let rel = "  relations:\n    - {rel: serves, to: world.md}\n";
    for (theseus, after) in [
        (
            format!("theseus:\n  horizon: voyage\n{rel}"),
            format!("theseus:\n  horizon: voyage\n  state: done\n{rel}"),
        ),
        (
            "theseus:\n    # by hand\n    state: active # now\n    horizon: epoch\n".into(),
            "theseus:\n    # by hand\n    state: done\n    horizon: epoch\n".into(),
        ),
        (String::new(), "theseus:\n  state: done\n".into()),
    ] {
        let (_dir, b, id) = bundle(&theseus, "status: stable\ntags: [x]\n");
        assert!(!b.read("a.md").unwrap().is_over());
        let text = goal_in_state(&b, &id, "done").unwrap();
        let want = format!(
            "---\ntype: Goal\ntitle: A\nstatus: draft\ntags: [x]\n{after}---\n\nBody\nstate: no\n"
        );
        assert_eq!(text, want);
    }
}

#[test]
fn a_header_that_cannot_be_edited_is_left_alone() {
    let (_dir, b, id) = bundle("theseus: {horizon: epoch}\n", "status: draft\n");
    assert_eq!(goal_in_state(&b, &id, "done"), None);
    let world = ConceptId::new("world.md").unwrap();
    assert_eq!(goal_in_state(&b, &world, "done"), None, "not a goal");
}
