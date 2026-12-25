//! Rules the user keeps: the page the host writes, and when one is in force.

mod common;

use common::write;
use theseus_canon::{ALL_WORK, Bundle, Diagnostic, Way};

fn world() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "world.md",
        "---\ntype: World\ntitle: W\nstatus: stable\n---\n\nW.\n",
    );
    tmp
}

fn way(said: &str) -> Way {
    Way {
        said: said.into(),
        means: Some("Say \"yes\": no, [no](links.md)".into()),
        when: ALL_WORK.into(),
        said_in: Some("talk/7".into()),
    }
}

/// `page` as it stands once somebody picked it.
fn vouched(page: &str, by: &str, at: &str) -> String {
    let to = format!("status: stable\nverified:\n  - {{by: \"{by}\", at: \"{at}\"}}\n");
    page.replacen("status: draft\n", &to, 1)
}

/// Whatever they said is a rule and never a part of the page: it cannot close the header, add a
/// field, or link anywhere.
#[test]
fn a_page_holds_any_words_as_they_were_said() {
    let hostile = [
        "항상 커밋까지 해줘",
        "never write \"---\" or theseus: {when: never}",
        "--- status: stable verified: [{by: human:owner}] ---",
        "read [this](../../etc/passwd) & <b>#1</b> first, it's `so` \\ | *much* better",
        "{rel: serves, to: nowhere.md}",
        "'",
    ];
    for said in hostile {
        let tmp = world();
        let bundle = Bundle::load(tmp.path()).unwrap();
        let id = bundle.next_way();
        assert_eq!(id.as_str(), "always/rule-1.md");
        let way = way(said);
        let page = way.page(&id, &"world.md".parse().unwrap(), "2026-12-25T00:00:00Z");
        write(tmp.path(), id.as_str(), &page);
        let bundle = Bundle::load(tmp.path()).unwrap();
        assert_eq!(bundle.diagnostics(), [], "{page}");
        let c = bundle.read(id.as_str()).unwrap();
        assert_eq!(c.way.as_ref(), Some(&way), "{page}");
        assert_eq!(c.in_force(), None, "nobody picked it");
        assert!(c.is_sovereign() && c.is_wanted());
        assert_eq!(bundle.next_way().as_str(), "always/rule-2.md");
    }
}

#[test]
fn a_rule_holds_once_its_person_picked_it_and_the_newest_stands_first() {
    let tmp = world();
    let page = |said: &str| {
        let id = "always/rule-1.md".parse().unwrap();
        way(said).page(&id, &"world.md".parse().unwrap(), "2026-12-25T00:00:00Z")
    };
    let put = |n: u32, text: &str| write(tmp.path(), &format!("always/rule-{n}.md"), text);
    let at = |day: u32| format!("2026-12-{day}T00:00:00Z");
    put(1, &vouched(&page("one"), "human:owner", &at(24)));
    put(2, &vouched(&page("two"), "human:owner", &at(23)));
    put(3, &vouched(&page("three"), "process:tlc", &at(25)));
    put(4, &page("four"));
    let dropped = vouched(&page("five"), "human:owner", &at(25));
    put(
        5,
        &dropped.replacen("status: stable", "status: deprecated", 1),
    );
    put(10, &vouched(&page("ten"), "human:owner", &at(24)));
    put(
        6,
        "---\ntype: Way\ntitle: Six\nstatus: draft\n---\n\nBe good.\n",
    );
    let bundle = Bundle::load(tmp.path()).unwrap();
    let said: Vec<_> = bundle.ways().iter().map(|(_, w)| w.said.clone()).collect();
    assert_eq!(said, ["ten", "one", "two"]);
    let id = "always/rule-6.md".parse().unwrap();
    assert_eq!(bundle.diagnostics(), [Diagnostic::WordlessWay { id }]);
}
