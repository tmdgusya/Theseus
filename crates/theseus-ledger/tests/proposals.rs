//! What the ledger keeps of a proposed change to the Canon, and what it refuses to be told
//! (spec/Canon.tla).

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::Connection;
use serde_json::{Value, json};
use theseus_ledger::*;

fn ledger(dir: &Path) -> Ledger {
    Ledger::open(&dir.join("ledger.db")).unwrap()
}

fn raw(dir: &Path) -> Connection {
    Connection::open(dir.join("ledger.db")).unwrap()
}

fn propose(l: &Ledger, seq: Seq, op: &str, author: ProposalAuthor, sovereign: bool) -> ProposalId {
    let execution = match l.resumable().unwrap().pop() {
        Some(e) => e,
        None => l
            .create_execution(&NewExecution {
                run_id: None,
                code: "return 1".into(),
                origin: Origin::Waking,
                plank_set: PlankSet::default(),
                role: "scout".into(),
                model: None,
            })
            .unwrap(),
    };
    l.record_proposal(&NewProposal {
        execution,
        seq,
        target: "goals/x.md".into(),
        change: json!({ "op": op, "id": "goals/x.md", "text": "new" }),
        rationale: "it is better".into(),
        sovereign,
        author,
        base: (op != "create").then(|| "old".into()),
    })
    .unwrap()
}

fn said<T: std::fmt::Debug>(r: Result<T>) -> String {
    r.unwrap_err().to_string()
}

#[test]
fn a_decision_is_final_and_an_inscription_ends_once() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let p = propose(&l, 1, "update", ProposalAuthor::Crew, false);
    let begun = Inscription::Begun(BTreeMap::from([("goals/x.md".into(), "abc".into())]));
    let applied = Inscription::Applied {
        commit: "c0ffee".into(),
    };
    assert_eq!(l.proposal(p).unwrap().base, Base::Text("old".into()));
    assert!(said(l.record_inscription(p, &begun)).contains("only an approved proposal"));

    l.decide_proposal(p, Verdict::Approved, Decider::Human, None)
        .unwrap();
    let again = l.decide_proposal(p, Verdict::Rejected, Decider::Human, Some("no"));
    assert_eq!(said(again), "ledger: proposal/1 is already approved");
    assert!(said(l.record_inscription(p, &applied)).contains("was not begun"));
    l.record_inscription(p, &begun).unwrap();
    l.record_inscription(p, &Inscription::Failed("disk full".into()))
        .unwrap();
    assert!(l.proposal(p).unwrap().unfinished(), "it can be tried again");
    l.record_inscription(p, &begun).unwrap();
    l.record_inscription(p, &applied).unwrap();
    assert!(said(l.record_inscription(p, &applied)).contains("has ended"));
    assert_eq!(l.begun(p).unwrap().len(), 2);

    let conn = raw(dir.path());
    for sql in [
        "UPDATE proposal_decisions SET verdict = 'rejected'",
        "DELETE FROM proposal_decisions",
        "UPDATE inscriptions SET commit_id = 'x' WHERE state = 'applied'",
        "DELETE FROM inscriptions",
        "UPDATE proposals SET base = NULL",
    ] {
        assert!(conn.execute(sql, []).is_err(), "{sql}");
    }
}

/// Canon.tla `HumanApprovesPhilosophy` and `NoSelfApproval`, whoever writes the row.
#[test]
fn philosophy_needs_the_sovereign_and_nobody_approves_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let sovereign = propose(&l, 1, "update", ProposalAuthor::Crew, true);
    let captains = propose(&l, 2, "update", ProposalAuthor::Captain, false);
    let own = propose(&l, 3, "create", ProposalAuthor::Human, false);
    let approve = |p, by| l.decide_proposal(p, Verdict::Approved, by, None);
    assert!(said(approve(sovereign, Decider::Captain)).contains("sovereign's approval"));
    assert!(said(approve(captains, Decider::Captain)).contains("their own"));
    assert!(said(approve(own, Decider::Human)).contains("their own"));
    approve(sovereign, Decider::Human).unwrap();
    approve(captains, Decider::Human).unwrap();
    approve(own, Decider::Captain).unwrap();
}

/// Logbook.tla `CaptainLogged`: a decision is in the logbook with its row, signed by the captain. The
/// signature covers what the sovereign decided and nothing else.
#[test]
fn the_sovereigns_decision_is_signed_and_nothing_else_is() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let crews = propose(&l, 1, "update", ProposalAuthor::Crew, false);
    let own = propose(&l, 2, "create", ProposalAuthor::Human, false);
    let open = propose(&l, 3, "update", ProposalAuthor::Crew, false);
    l.decide_proposal(crews, Verdict::Rejected, Decider::Human, Some("too long"))
        .unwrap();
    l.decide_proposal(own, Verdict::Approved, Decider::Captain, None)
        .unwrap();
    let book = l.logbook(None).unwrap();
    assert_eq!(book.len(), 1, "{book:?}");
    assert_eq!((book[0].signer.as_str(), book[0].dream), (CAPTAIN, false));
    assert_eq!(book[0].cites, [Ref::Proposal(crews)]);
    assert!(book[0].text.ends_with("rejected: too long"), "{book:?}");
    let forge = |cites: String| {
        raw(dir.path()).execute(
            "INSERT INTO logbook (watch, kind, text, cites, signer, dream)
             VALUES ('day', 'decision', 'x', ?1, 'captain', 0)",
            [format!("[\"{cites}\"]")],
        )
    };
    for not_theirs in [own.to_string(), open.to_string(), "exec/1".into()] {
        assert!(forge(not_theirs.clone()).is_err(), "{not_theirs}");
    }
    forge(crews.to_string()).unwrap();
}

/// The query and [`Proposal::waits`] agree on every place a proposal can stand.
#[test]
fn what_waits_for_the_sovereign_is_what_the_query_finds() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let mut seq = 0;
    let mut new = |author| {
        seq += 1;
        propose(&l, seq, "create", author, false)
    };
    let steps = [
        Inscription::Begun(BTreeMap::new()),
        Inscription::Failed("no".into()),
        Inscription::Refused("no".into()),
        Inscription::Applied { commit: "c".into() },
    ];
    new(ProposalAuthor::Crew);
    new(ProposalAuthor::Human);
    let rejected = new(ProposalAuthor::Crew);
    l.decide_proposal(rejected, Verdict::Rejected, Decider::Human, Some("no"))
        .unwrap();
    let approved = new(ProposalAuthor::Crew);
    l.decide_proposal(approved, Verdict::Approved, Decider::Human, None)
        .unwrap();
    for step in &steps {
        let p = new(ProposalAuthor::Crew);
        l.decide_proposal(p, Verdict::Approved, Decider::Human, None)
            .unwrap();
        l.record_inscription(p, &steps[0]).unwrap();
        if step != &steps[0] {
            l.record_inscription(p, step).unwrap();
        }
    }
    let all = l.proposals().unwrap();
    let by_rust: Vec<_> = all.iter().filter(|p| p.waits()).map(|p| p.id.0).collect();
    let found = waiting(&raw(dir.path())).unwrap();
    let by_query: Vec<_> = found.iter().map(|p| p.id.0).collect();
    assert_eq!(by_query, by_rust);
    assert_eq!(by_rust, [1, 4, 5, 6]);
}

/// A decided proposal is the sovereign's word, not a dream any more; a cite can fill from it.
/// What the sovereign decided about a page is the last change they approved, by the order in which
/// the changes were written, though a crash may delay when the end of one is told.
#[test]
fn the_last_change_they_decided_is_the_one_written_last() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let begun = Inscription::Begun(BTreeMap::new());
    let applied = Inscription::Applied {
        commit: "c0ffee".into(),
    };
    let [first, second, captains, open] = [1, 2, 3, 4].map(|seq| {
        let p = propose(&l, seq, "update", ProposalAuthor::Crew, false);
        let decider = if seq == 3 {
            Decider::Captain
        } else {
            Decider::Human
        };
        l.decide_proposal(p, Verdict::Approved, decider, None)
            .unwrap();
        l.record_inscription(p, &begun).unwrap();
        p
    });
    let decided = || {
        let found = l.decided().unwrap();
        found.into_iter().map(|d| d.proposal).collect::<Vec<_>>()
    };
    assert!(decided().is_empty(), "none is known as written: {open}");
    l.record_inscription(captains, &applied).unwrap();
    assert!(decided().is_empty(), "the Captain's word is not theirs");
    l.record_inscription(second, &applied).unwrap();
    l.record_inscription(first, &applied).unwrap();
    assert_eq!(decided(), [second]);
}

#[test]
fn what_they_pick_about_a_page_is_kept_as_it_was_shown() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let seen = |page: &str| Seen {
        page: page.into(),
        hash: "abc".into(),
        decided: None,
    };
    let words = RuleWords {
        said: "always test".into(),
        means: None,
        when: "all work".into(),
    };
    let hold = (seen("always/rule-1.md"), RulePick::Hold(words));
    let drop = (seen("always/rule-2.md"), RulePick::Drop);
    let both = l.pick_rules(&[hold.clone(), drop]);
    assert!(
        both.is_err(),
        "nobody picked rule-2, so there is none to drop"
    );
    assert!(
        l.rule_picks().unwrap().is_empty(),
        "all of a card or nothing"
    );
    l.pick_rules(std::slice::from_ref(&hold)).unwrap();
    let kept = l.rule_picks().unwrap();
    assert_eq!((&kept[0].seen, &kept[0].pick), (&hold.0, &hold.1));
    for sql in [
        "UPDATE rule_picks SET pick = 'leave'",
        "DELETE FROM rule_picks",
    ] {
        let refused = raw(dir.path()).execute(sql, []).unwrap_err().to_string();
        assert!(refused.contains("append-only"), "{refused}");
    }
}

#[test]
fn a_proposal_is_a_record_the_logbook_can_cite() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let p = propose(&l, 1, "update", ProposalAuthor::Crew, false);
    l.decide_proposal(p, Verdict::Rejected, Decider::Human, Some("too long"))
        .unwrap();
    let r: Ref = "proposal/1".parse().unwrap();
    assert_eq!(r, Ref::Proposal(p));
    assert_eq!(r.to_string(), "proposal/1");
    let record = l.record(&r).unwrap().unwrap();
    assert_eq!(record["verdict"], "rejected");
    assert_eq!(record["reason"], "too long");
    assert_eq!(record["commit"], Value::Null);
    assert_eq!(l.origin_of(&r).unwrap(), Some(Origin::Waking));
}

/// A ledger from before bases were kept: a change to a file cannot be approved, a new file can,
/// and both can be read without migrating.
#[test]
fn an_older_ledger_does_not_pretend_to_know_the_base() {
    let dir = tempfile::tempdir().unwrap();
    let conn = raw(dir.path());
    for sql in [
        include_str!("../src/schema.sql"),
        include_str!("../src/schema_v2.sql"),
        include_str!("../src/schema_v3.sql"),
        include_str!("../src/schema_v4.sql"),
        include_str!("../src/schema_v5.sql"),
    ] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 5).unwrap();
    conn.execute_batch(
        "INSERT INTO executions (id, code, code_hash, origin, plank_set, role, status)
           VALUES (1, 'x', 'h', 'waking', '{}', 'scout', 'running');
         INSERT INTO proposals (execution_id, seq, target, change, rationale, sovereign) VALUES
           (1, 1, 'a.md', '{\"op\":\"update\",\"id\":\"a.md\",\"text\":\"t\"}', 'r', 0),
           (1, 2, 'b.md', '{\"op\":\"create\",\"id\":\"b.md\",\"text\":\"t\"}', 'r', 0);",
    )
    .unwrap();
    assert_eq!(waiting(&conn).unwrap().len(), 2);

    let l = ledger(dir.path());
    let baseless: Vec<bool> = l
        .proposals()
        .unwrap()
        .iter()
        .map(|p| p.baseless())
        .collect();
    assert_eq!(baseless, [true, false]);
    let approve = |p| l.decide_proposal(ProposalId(p), Verdict::Approved, Decider::Human, None);
    assert!(said(approve(1)).contains("was not kept"));
    approve(2).unwrap();
    l.decide_proposal(ProposalId(1), Verdict::Rejected, Decider::Human, None)
        .unwrap();
}

/// Talking a change over leaves it open, and is on record with the words.
#[test]
fn a_proposal_is_talked_over_and_stays_open() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let p = propose(&l, 1, "update", ProposalAuthor::Crew, false);
    let talk = l.open_conversation("Talk", "world.md").unwrap();
    l.say(talk, "Why shorter?", Some(Ref::Proposal(p))).unwrap();
    assert_eq!(l.talk(talk).unwrap()[0].about, Some(Ref::Proposal(p)));
    assert!(l.proposal(p).unwrap().waits());
    assert!(l.say(talk, "hm", Some(Ref::Log(EntryId(1)))).is_err());
}

#[test]
fn reading_makes_no_ledger() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    assert!(Ledger::open_existing(&path).unwrap().is_none());
    assert!(!path.exists());
}

/// A change is told by the name its page had, also when it writes none.
#[test]
fn a_change_knows_what_its_page_was_called() {
    let dir = tempfile::tempdir().unwrap();
    let l = ledger(dir.path());
    let page = |title: &str| format!("---\ntype: Goal\ntitle: {title}\n---\n");
    let e = l
        .create_execution(&NewExecution {
            run_id: None,
            code: "return 1".into(),
            origin: Origin::Waking,
            plank_set: PlankSet::default(),
            role: "scout".into(),
            model: None,
        })
        .unwrap();
    let changes = [
        json!({ "op": "update", "text": page("Sell it") }),
        json!({ "op": "deprecate", "supersededBy": "world.md" }),
    ];
    for (seq, (change, base)) in changes.into_iter().zip(["Ship it", "Sell it"]).enumerate() {
        l.record_proposal(&NewProposal {
            execution: e,
            seq: seq as Seq + 1,
            target: "goals/x.md".into(),
            change,
            rationale: "r".into(),
            sovereign: false,
            author: ProposalAuthor::Crew,
            base: Some(page(base)),
        })
        .unwrap();
    }
    let titles = theseus_ledger::titles(&raw(dir.path())).unwrap();
    let titles: Vec<_> = titles.into_values().map(|(_, title)| title).collect();
    assert_eq!(titles, [Some("Sell it".into()), Some("Sell it".into())]);
}
