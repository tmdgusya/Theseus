//! The role table as data: built-in docs, a World's overrides and additions, the grants they
//! give, how a Task gets its role, and how statuses roll up.

use std::path::Path;

use theseus_crew::{CREWS, Crew, DEFAULT_ROLE, Rule, UNIVERSAL, VOICE, rollup};
use theseus_host::canon::Bundle;
use theseus_host::ledger::{Task, TaskId, TaskStatus};

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn world(docs: &[(&str, &str)]) -> (tempfile::TempDir, Bundle) {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "world.md",
        "---\ntype: World\ntitle: W\ntheseus:\n  vision: v\n---\n",
    );
    for (rel, text) in docs {
        write(dir.path(), rel, text);
    }
    let bundle = Bundle::load(dir.path()).unwrap();
    (dir, bundle)
}

fn task(title: &str, role: Option<&str>) -> Task {
    Task {
        id: TaskId(1),
        title: title.into(),
        serves: "world.md".into(),
        status: TaskStatus::Proposed,
        parent: None,
        created_by: None,
        created_at: String::new(),
        role: role.map(Into::into),
        after: Vec::new(),
    }
}

#[test]
fn the_builtin_crew_has_every_role_with_least_privilege_grants() {
    let crew = Crew::builtin();
    let names: Vec<&str> = crew.names().collect();
    assert_eq!(
        names,
        [
            "auditor",
            "cartographer",
            "crew",
            "herald",
            "logician",
            "navigator",
            "scout",
            "shipwright",
            "theseus"
        ]
    );
    let grant = |role: &str| crew.role(role).unwrap().grant.functions();
    for role in crew.roles() {
        let functions = role.grant.functions();
        for f in UNIVERSAL {
            assert!(functions.contains(&f), "{} lacks {f}", role.name);
        }
        // the voice is in the talk itself
        for f in CREWS {
            assert_eq!(functions.contains(&f), role.name != VOICE, "{}", role.name);
        }
        assert!(!role.prompt.is_empty() && !role.model.is_empty());
    }
    // Who plans or builds may ask the sovereign; the others report what they could not settle.
    for role in crew.roles() {
        let asks = role.grant.functions().contains(&"petition.ask");
        assert_eq!(
            asks,
            ["crew", "navigator", "shipwright"].contains(&role.name.as_str()),
            "{}",
            role.name
        );
    }
    assert!(!grant("scout").contains(&"sh"));
    assert!(!grant("scout").contains(&"fs.write"));
    assert!(!grant("scout").contains(&"canon.propose"));
    assert!(grant("shipwright").contains(&"sh"));
    assert!(grant("shipwright").contains(&"fs.write"));
    assert!(!grant("herald").contains(&"fs.read"));
    assert!(grant("navigator").contains(&"thread.propose"));
    assert!(!grant("shipwright").contains(&"thread.propose"));
    assert_eq!(crew.role("scout").unwrap().chain(), ["fast", "deep"]);
    assert_eq!(crew.role("scout").unwrap().source, ["built-in"]);
}

#[test]
fn a_world_doc_overrides_what_it_sets_and_can_add_a_role() {
    let (_dir, bundle) = world(&[
        (
            "crew/scout.md",
            "---\ntype: Crew Role\ntheseus:\n  role:\n    model: mock:scout.json\n    fallback: []\n    independent: true\n---\n",
        ),
        (
            "crew/cook.md",
            "---\ntype: Crew Role\ntitle: Cook\ntheseus:\n  role:\n    model: deep\n    grant: [fs.read]\n    keywords: [soup]\n---\n\nYou cook.\n",
        ),
    ]);
    let builtin = Crew::builtin();
    let crew = Crew::load(Some(&bundle));
    let scout = crew.role("scout").unwrap();
    let before = builtin.role("scout").unwrap();
    assert_eq!(scout.chain(), ["mock:scout.json"]);
    assert!(scout.independent);
    assert_eq!(
        scout.prompt, before.prompt,
        "an empty body keeps the prompt"
    );
    assert_eq!(scout.grant, before.grant);
    assert_eq!(scout.source, ["built-in", "crew/scout.md"]);
    assert_ne!(
        scout.digest(),
        before.digest(),
        "the role-spec plank changes"
    );
    let cook = crew.role("cook").unwrap();
    assert_eq!(cook.title, "Cook");
    assert_eq!(cook.turns, None, "no limit unless its page sets one");
    let mut expected = vec!["fs.read"];
    expected.extend(UNIVERSAL);
    expected.extend(CREWS);
    let mut got = cook.grant.functions();
    got.sort_unstable();
    expected.sort_unstable();
    assert_eq!(got, expected);
    assert_eq!(
        crew.assign(&task("Make soup", None)),
        ("cook".into(), Rule::Keyword("soup".into()))
    );
}

#[test]
fn a_role_doc_that_is_wrong_is_left_out_and_named() {
    let refused = |rel: &str, text: &str| {
        let (_dir, bundle) = world(&[(rel, text)]);
        let crew = Crew::load(Some(&bundle));
        // every role it had is as it was
        assert!(crew.roles().eq(Crew::builtin().roles()));
        assert_eq!(crew.problems().len(), 1);
        assert_eq!(crew.problems()[0].0, rel);
        crew.problems()[0].1.en().to_owned()
    };
    let e = refused(
        "crew/scout.md",
        "---\ntype: Crew Role\ntheseus:\n  role:\n    grant: [fs.read, fs.shred]\n---\n",
    );
    assert!(e.contains("`fs.shred`"), "{e}");
    let e = refused(
        "crew/scout.md",
        "---\ntype: Crew Role\ntheseus:\n  role:\n    modle: deep\n---\n",
    );
    assert!(e.contains("modle"), "{e}");
    let e = refused(
        "crew/cook.md",
        "---\ntype: Crew Role\ntheseus:\n  role:\n    model: deep\n---\n\nYou cook.\n",
    );
    assert!(e.contains("theseus.role.grant"), "{e}");
    let e = refused(
        "crew/cook.md",
        "---\ntype: Crew Role\ntheseus:\n  role:\n    model: deep\n    grant: all\n---\n",
    );
    assert!(e.contains("prompt"), "{e}");
    let e = refused(
        "crew/captain.md",
        "---\ntype: Crew Role\ntheseus:\n  role:\n    model: deep\n    grant: all\n---\n\nI rule.\n",
    );
    assert!(e.contains("cannot be a crew role"), "{e}");
    // A doc of another type in crew/ is not a role.
    let (_dir, bundle) = world(&[("crew/notes.md", "---\ntype: Note\n---\n\nhi\n")]);
    assert_eq!(Crew::load(Some(&bundle)), Crew::builtin());
}

#[test]
fn a_task_gets_the_role_it_names_else_a_keyword_else_the_default() {
    let crew = Crew::builtin();
    assert_eq!(
        crew.assign(&task("Review the parser", Some("scout"))),
        ("scout".into(), Rule::Task)
    );
    assert_eq!(
        crew.assign(&task("Review the parser", None)),
        ("auditor".into(), Rule::Keyword("review".into()))
    );
    assert_eq!(
        crew.assign(&task("Research: storage engines", None)),
        ("scout".into(), Rule::Keyword("research".into()))
    );
    assert_eq!(
        crew.assign(&task("Port the parser", None)),
        (DEFAULT_ROLE.into(), Rule::Default)
    );
    assert_eq!(Rule::Default.as_record(), "default");
    assert!(Rule::describe("keyword:review").contains("review"));
}

#[test]
fn a_parent_is_done_only_when_it_and_all_its_children_are() {
    use TaskStatus::*;
    assert_eq!(rollup(Done, &[]), Done);
    assert_eq!(rollup(Done, &[Done, Done]), Done);
    assert_eq!(rollup(Done, &[Done, Proposed]), Active);
    assert_eq!(rollup(Done, &[Active, Failed]), Active);
    assert_eq!(rollup(Done, &[Done, Blocked]), Blocked);
    assert_eq!(rollup(Done, &[Failed]), Partial);
    assert_eq!(rollup(Failed, &[Failed]), Failed);
    assert_eq!(rollup(Partial, &[Done]), Partial);
    assert_eq!(rollup(Blocked, &[]), Blocked);
}

#[test]
fn a_conversation_is_never_granted_work() {
    let voice = Crew::builtin().role("theseus").unwrap().grant.functions();
    for work in ["sh", "fs.write", "fs.edit", "petition.ask"] {
        assert!(!voice.contains(&work), "{work}");
    }
    assert!(voice.contains(&"thread.propose"));
    for grant in ["all", "[fs.read, sh]"] {
        let doc = format!("---\ntype: Crew Role\ntheseus:\n  role:\n    grant: {grant}\n---\n");
        let (_dir, bundle) = world(&[("crew/theseus.md", &doc)]);
        let crew = Crew::load(Some(&bundle));
        let e = crew.problems()[0].1.en();
        assert!(e.contains("a conversation does no work"), "{e}");
    }
}

#[test]
fn only_the_one_who_talks_offers_what_the_bridge_can_do() {
    for role in Crew::builtin().roles() {
        let offers = role.grant.functions().contains(&"bridge.offer");
        assert_eq!(offers, role.name == "theseus", "{}", role.name);
        let shown = theseus_host::declarations(&role.grant, true).contains("type Action");
        assert_eq!(shown, offers, "{}", role.name);
    }
    let doc = "---\ntype: Crew Role\ntheseus:\n  role:\n    grant: [fs.read, bridge.offer]\n---\n";
    let (_dir, bundle) = world(&[("crew/scout.md", doc)]);
    let e = Crew::load(Some(&bundle)).problems()[0].1.en().to_owned();
    assert!(e.contains("only theseus talks with you"), "{e}");
    // `all` is all the work there is, and this is not work
    let doc = doc.replace("[fs.read, bridge.offer]", "all");
    let (_dir, bundle) = world(&[("crew/scout.md", &doc)]);
    let crew = Crew::load(Some(&bundle));
    let all = crew.role("scout").unwrap().grant.functions();
    assert!(all.contains(&"sh") && !all.contains(&"bridge.offer"));
}
