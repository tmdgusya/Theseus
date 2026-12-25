//! Rules the user keeps: the page the host writes, and what a page says of itself.

mod common;

use common::{git, write};
use theseus_canon::{ALL_WORK, Bundle, Canon, ConceptId, Diagnostic, Error, Way};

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

/// `page` as it stands once somebody vouched for it, or wrote that somebody did.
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
        let id = bundle.next_way(|_| false);
        assert_eq!(id.as_str(), "always/rule-1.md");
        let way = way(said);
        let page = way.page(&id, &"world.md".parse().unwrap(), "2026-12-25T00:00:00Z");
        write(tmp.path(), id.as_str(), &page);
        let bundle = Bundle::load(tmp.path()).unwrap();
        assert_eq!(bundle.diagnostics(), [], "{page}");
        let c = bundle.read(id.as_str()).unwrap();
        assert_eq!(c.way.as_ref(), Some(&way), "{page}");
        assert_eq!(c.claims(), None, "it says so of nobody");
        assert!(c.is_sovereign() && c.is_wanted());
        assert_eq!(bundle.next_way(|_| false).as_str(), "always/rule-2.md");
    }
}

/// What a page says is a claim: anybody can write a signature. It tells a live rule from a draft,
/// and nothing more.
#[test]
fn a_page_only_claims_that_a_person_picked_it() {
    let tmp = world();
    let id: ConceptId = "always/rule-1.md".parse().unwrap();
    let page = way("one").page(&id, &"world.md".parse().unwrap(), "2026-12-25T00:00:00Z");
    let at = "2026-12-24T00:00:00Z";
    let signed = vouched(&page, "human:owner", at);
    let claims = |text: &str| {
        write(tmp.path(), id.as_str(), text);
        let bundle = Bundle::load(tmp.path()).unwrap();
        let c = bundle.read(id.as_str()).unwrap();
        (c.claims().is_some(), c.reads_as(&page))
    };
    assert_eq!(claims(&page), (false, true));
    assert_eq!(claims(&signed), (true, true), "a signature changes no word");
    assert_eq!(claims(&signed.replace('\n', "\r\n")), (true, true));
    assert_eq!(claims(&vouched(&page, "process:tlc", at)), (false, true));
    for (what, claimed) in [
        (signed.replacen("said: \"one\"", "said: \"two\"", 1), true),
        (signed.replacen("> one", "> two", 1), true),
        (
            signed.replacen("status: stable", "status: deprecated", 1),
            false,
        ),
    ] {
        assert_ne!(what, signed);
        assert_eq!(claims(&what), (claimed, false), "{what}");
    }
    let wordless = "---\ntype: Way\ntitle: Six\nstatus: draft\n---\n\nBe good.\n";
    assert_eq!(claims(wordless), (false, false));
    let bundle = Bundle::load(tmp.path()).unwrap();
    assert_eq!(bundle.diagnostics(), [Diagnostic::WordlessWay { id }]);
    assert_eq!(
        bundle.next_way(|path| path == "always/rule-2.md").as_str(),
        "always/rule-3.md",
        "a path that was picked once is never another rule's"
    );
}

/// Whatever somebody made of a page, it can read again as it was decided: committed or not, gone,
/// said to be over, or not readable at all.
#[test]
fn a_page_is_put_right_whatever_was_done_to_it() {
    let tmp = world();
    for args in [
        &["init", "--quiet"][..],
        &["config", "user.name", "Test"],
        &["config", "user.email", "test@example.invalid"],
        &["config", "commit.gpgsign", "false"],
    ] {
        git(tmp.path(), args);
    }
    let commit_all = |dir| {
        git(dir, &["add", "--all"]);
        git(dir, &["commit", "--quiet", "-m", "x"]);
    };
    let id: ConceptId = "always/rule-1.md".parse().unwrap();
    let page = way("one").page(&id, &"world.md".parse().unwrap(), "2026-12-25T00:00:00Z");
    let signed = vouched(&page, "human:owner", "2026-12-24T00:00:00Z");
    write(tmp.path(), id.as_str(), &signed);
    commit_all(tmp.path());
    let path = tmp.path().join(id.as_str());
    let over = signed.replacen("status: stable", "status: deprecated", 1);
    let other = signed.replacen("one", "two", 1);
    for text in [Some(&*over), Some(&*other), Some("---\n: [\n---\n"), None] {
        for committed in [false, true] {
            match text {
                Some(text) => write(tmp.path(), id.as_str(), text),
                None => std::fs::remove_file(&path).unwrap(),
            }
            if committed {
                commit_all(tmp.path());
            }
            let mut canon = Canon::open(tmp.path()).unwrap();
            let mut right =
                |mark| canon.put_right(&id, &page, "2026-12-24T00:00:00Z", "proposal/1", mark);
            if !committed {
                assert!(matches!(right(None), Err(Error::Dirty(_))));
                assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), text);
            }
            let found = canon.keep_found(&id).unwrap();
            assert_eq!(found.is_some(), !committed && text.is_some());
            if let Some(found) = found {
                // as it was, by itself, and in nobody's name
                assert_eq!(canon.committed(&found, &id).unwrap(), text.unwrap());
                let of = |f: &str| git(tmp.path(), &["show", "--name-only", f, &found]);
                assert_eq!(of("--format=").trim(), id.as_str());
                let says = of("--format=%B");
                assert!(says.contains("Nobody has approved it"), "{says}");
                assert!(!says.contains("-by:"), "{says}");
            }
            if committed || text.is_some() {
                let mark = Some("rule-pick/1 now");
                let put = canon
                    .put_right(&id, &page, "2026-12-24T00:00:00Z", "proposal/1", mark)
                    .unwrap();
                assert_eq!(canon.inscribed("rule-pick/1 now").unwrap(), Some(put));
            }
            let c = canon.bundle().read(id.as_str()).unwrap();
            assert!(c.reads_as(&page) && c.claims().is_some(), "{}", c.text());
            canon.require_clean(&id).unwrap();
        }
    }
    let log = std::fs::read_to_string(tmp.path().join("log.md")).unwrap();
    assert!(
        log.contains(
            "- Restoration: [one](always/rule-1.md) — it reads again as decided in proposal/1"
        ),
        "{log}"
    );
}

/// What somebody wrote under a rule is told apart from the rule, whichever words that had.
#[test]
fn what_else_a_page_says_is_told_apart_from_the_rule() {
    let tmp = world();
    let id: ConceptId = "always/rule-1.md".parse().unwrap();
    let (one, two) = (way("one"), way("two"));
    let page = one.page(&id, &"world.md".parse().unwrap(), "2026-12-25T00:00:00Z");
    let of = |text: &str, rules: &[&Way]| {
        write(tmp.path(), id.as_str(), text);
        let bundle = Bundle::load(tmp.path()).unwrap();
        bundle.read(id.as_str()).unwrap().besides(rules)
    };
    assert_eq!(of(&page, &[&one]), "");
    let why = "Because the *old* way broke.\n\n- twice\n- in May";
    let noted = format!("{page}\n{why}\n");
    assert_eq!(of(&noted, &[&one]), why);
    // right under the quote, and above it
    let tight = page.replacen("> one\n", "> one\nmine\n", 1);
    let tight = tight.replacen("---\n\n> ", "---\n\nfirst\n\n> ", 1);
    assert_eq!(of(&tight, &[&one]), "first\n\nmine");
    // the header has the new words, and the text under it still the old ones
    let half = noted.replacen("said: \"one\"", "said: \"two\"", 1);
    assert_eq!(of(&half, &[&two, &one]), why);
}
