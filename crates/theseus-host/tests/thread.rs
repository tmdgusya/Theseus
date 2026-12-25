//! The host API that ties an execution to its purpose: `canon.*`, `thread.*`, log placeholders,
//! `log/N` citations, and proposals to change Philosophy.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{Value, json};
use theseus_host::canon::Canon;
use theseus_host::ledger::{
    ExecutionId, Ledger, NewRun, NewTask, Origin, PlankSet, ProposalId, Ref, RunId, TaskStatus,
};
use theseus_host::{Completion, Engine, Launch, RunOutcome};

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Voyage serves Epoch serves the World (the Vision); a Principle; a note on no thread.
fn world(dir: &Path) -> PathBuf {
    let root = dir.join("world");
    write(
        &root,
        "world.md",
        "---\ntype: World\ntitle: Fixture\nstatus: stable\ntheseus:\n  vision: Keep the fixture tidy.\n---\n\n# Fixture\n",
    );
    write(
        &root,
        "goals/epoch.md",
        "---\ntype: Goal\ntitle: Tidy epoch\nstatus: stable\ntheseus:\n  horizon: epoch\n  relations:\n    - {rel: serves, to: ../world.md}\n---\n\nEpoch.\n",
    );
    write(
        &root,
        "goals/voyage.md",
        "---\ntype: Goal\ntitle: Tidy voyage\nstatus: stable\ntheseus:\n  horizon: voyage\n  relations:\n    - {rel: serves, to: epoch.md}\n---\n\nVoyage.\n",
    );
    write(
        &root,
        "goals/reached.md",
        "---\ntype: Goal\ntitle: Swept\nstatus: stable\ntheseus:\n  horizon: voyage\n  state: done\n  relations:\n    - {rel: serves, to: epoch.md}\n---\n\nOver.\n",
    );
    write(
        &root,
        "philosophy/principle.md",
        "---\ntype: Principle\ntitle: Be tidy\nstatus: stable\n---\n\nTidy.\n",
    );
    write(
        &root,
        "notes/loose.md",
        "---\ntype: Note\ntitle: Loose\nstatus: stable\n---\n\nOn no thread.\n",
    );
    root
}

fn engine(dir: &Path, with_world: bool) -> Engine {
    let mut e = Engine::new(Ledger::open(&dir.join("ledger.db")).unwrap());
    if with_world {
        e.canon = Some(Rc::new(Canon::open(world(dir)).unwrap()));
    }
    e
}

fn launch(code: &str) -> Launch {
    Launch {
        code: code.into(),
        origin: Origin::Waking,
        role: "crew".into(),
        model: Some("mock".into()),
        run_id: None,
    }
}

fn run_serving(e: &Engine, serves: &str) -> RunId {
    let task = e
        .ledger
        .create_task(&NewTask {
            title: "Tidy up".into(),
            serves: serves.into(),
            status: TaskStatus::Active,
            parent: None,
            created_by: None,
        })
        .unwrap();
    e.ledger
        .create_run(&NewRun {
            task,
            origin: Origin::Waking,
            role: "crew".into(),
            model: "mock".into(),
            plank_set: PlankSet::default(),
            world: None,
        })
        .unwrap()
}

fn returned(outcome: RunOutcome) -> Value {
    match outcome {
        RunOutcome::Done {
            completion: Completion::Return(v),
            ..
        } => v,
        other => panic!("expected a return, got {other:?}"),
    }
}

fn exec(e: &mut Engine, code: &str) -> (ExecutionId, Value) {
    let id = e.start(launch(code)).unwrap();
    (id, returned(e.run(id).unwrap()))
}

#[test]
fn a_run_execution_reads_its_task_and_the_thread_to_the_vision() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path(), true);
    let run = run_serving(&e, "goals/voyage.md");
    let code = r#"
        const t = await thread.task();
        const w = await canon.why("notes/loose.md");
        const c = await canon.read("goals/epoch.md");
        const hits = await canon.search("tidy", { kind: "Goal" });
        const edges = await canon.related("goals/epoch.md", "serves");
        const sub = await thread.propose({ title: "Sweep the notes" });
        let refused = "";
        try { await thread.propose({ title: "x", serves: "notes/loose.md" }); } catch (e: any) { refused = e.name; }
        try { await thread.propose({ title: "x", serves: "goals/reached.md" }); } catch (e: any) { refused += " " + e.name; }
        return { task: t.id, serves: t.serves, path: t.why.hops.map((h: any) => h.to), reaches: t.why.reachesVision,
                 loose: [w.end, w.reachesVision], horizon: c.horizon, hits: hits.map((h: any) => h.id),
                 edges: edges.length, sub, refused };
    "#;
    let id = e.start_call(launch(code), run, "c1").unwrap();
    assert_eq!(e.start_call(launch(code), run, "c1").unwrap(), id);
    let v = returned(e.run(id).unwrap());
    assert_eq!(
        v,
        json!({
            "task": "task/1", "serves": "goals/voyage.md", "path": ["goals/epoch.md", "world.md"],
            "reaches": true, "loose": ["unreached", false], "horizon": "epoch",
            "hits": ["goals/epoch.md", "goals/voyage.md"], "edges": 3, "sub": "task/2",
            "refused": "NotServable GoalOver",
        })
    );
    let sub = e.ledger.task(theseus_host::ledger::TaskId(2)).unwrap();
    assert_eq!(sub.status, TaskStatus::Proposed);
    assert_eq!(sub.serves, "goals/voyage.md");
    assert_eq!(sub.parent, Some(theseus_host::ledger::TaskId(1)));
    assert_eq!(sub.created_by, Some((id, 6)));
}

#[test]
fn a_proposed_task_carries_the_role_it_asks_for_and_the_tasks_it_waits_for() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path(), true);
    let run = run_serving(&e, "goals/voyage.md");
    let code = r#"
        const sort = await thread.propose({ title: "Sort the notes", role: "shipwright" });
        const check = await thread.propose({ title: "Check them", role: "auditor", after: [sort] });
        const bad = async (t: any) => { try { await thread.propose(t); return "ran"; } catch (e: any) { return e.name; } };
        return { sort, check, missing: await bad({ title: "x", after: ["task/99"] }),
                 malformed: await bad({ title: "x", after: ["sort"] }), blank: await bad({ title: "x", role: "" }) };
    "#;
    let id = e.start_call(launch(code), run, "c1").unwrap();
    assert_eq!(
        returned(e.run(id).unwrap()),
        json!({ "sort": "task/2", "check": "task/3", "missing": "NotFound", "malformed": "TypeError", "blank": "TypeError" })
    );
    let check = e.ledger.task(theseus_host::ledger::TaskId(3)).unwrap();
    assert_eq!(check.role.as_deref(), Some("auditor"));
    assert_eq!(check.after, [theseus_host::ledger::TaskId(2)]);
    // The child sees its orders through thread.task.
    let child = e
        .ledger
        .create_run(&NewRun {
            task: check.id,
            origin: Origin::Waking,
            role: "auditor".into(),
            model: "mock".into(),
            plank_set: PlankSet::default(),
            world: None,
        })
        .unwrap();
    let id = e
        .start_call(
            launch("const t = await thread.task(); return [t.role, t.after, t.parent];"),
            child,
            "c1",
        )
        .unwrap();
    assert_eq!(
        returned(e.run(id).unwrap()),
        json!(["auditor", ["task/2"], "task/1"])
    );
}

/// Briefing.tla `Offer` and `Split`: a quote is looked up in the talk, and a crew quotes nobody.
#[test]
fn a_brief_quotes_only_what_the_sovereign_said_in_this_talk() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path(), true);
    let run = |e: &Engine, task| {
        e.ledger
            .create_run(&NewRun {
                task,
                origin: Origin::Waking,
                role: "theseus".into(),
                model: "mock".into(),
                plank_set: PlankSet::default(),
                world: None,
            })
            .unwrap()
    };
    let other = e.ledger.open_conversation("Talk", "world.md").unwrap();
    e.ledger.say(other, "never push", None).unwrap();
    let talk = e.ledger.open_conversation("Talk", "world.md").unwrap();
    let said = e
        .ledger
        .say(
            talk,
            "Use the  median, NOT the average! Keep the kinds seperate. Don't commit to main.",
            None,
        )
        .unwrap();
    let first = run(&e, talk);
    let code = r#"
        const bad = async (brief: any) => { try { await thread.propose({ title: "x", brief }); return "ran"; } catch (e: any) { return e.message; } };
        const t = await thread.propose({ title: "Count again", brief: {
          said: ["use the median", "Use the median,", "not the average", "keep the kinds separate", "commit to main"], added: [" Into\n report.md ", ""] } });
        return { t, elsewhere: await bad({ said: ["never push"] }), changed: await bad({ said: ["use the average"] }),
                 shape: await bad(["use the median"]), key: await bad({ says: [] }), long: await bad({ added: ["a".repeat(6001)] }) };
    "#;
    let id = e.start_call(launch(code), first, "c1").unwrap();
    let v = returned(e.run(id).unwrap());
    let task = theseus_host::ledger::TaskId(3);
    assert_eq!(v["t"], "task/3");
    for (key, says) in [
        ("elsewhere", "did not say \"never push\""),
        ("changed", "did not say \"use the average\""),
        (
            "changed",
            "The nearest they said is \"Use the median, NOT the average!\"",
        ),
        ("shape", "brief must be"),
        ("key", "brief must be"),
        ("long", "at most 6000 fit"),
    ] {
        let why = v[key].as_str().unwrap();
        assert!(why.contains(says), "{key}: {why}");
    }
    assert_eq!(
        e.ledger.children(talk).unwrap().len(),
        1,
        "a refusal offers nothing"
    );
    let agreed = e.ledger.agreed(task).unwrap();
    let words: Vec<_> = agreed.brief.said.iter().map(|q| q.words.as_str()).collect();
    assert_eq!(
        words,
        [
            "Use the median, NOT the average!",
            "Keep the kinds seperate.",
            "Don't commit to main."
        ],
        "one line for a sentence, whole and as they typed it"
    );
    assert!(agreed.brief.said.iter().all(|q| q.message == said));
    assert_eq!(agreed.brief.added, ["Into report.md"]);

    // Its crew reads the same, and hands it on without quoting anybody.
    e.ledger.decide_offer(task, true).unwrap();
    let crew = run(&e, task);
    let code = r#"
        const part = (brief: any) => thread.propose({ title: "Part", brief });
        let refused = "";
        try { await part({ said: ["use the median"] }); } catch (e: any) { refused = e.message; }
        return { brief: (await thread.task()).brief, refused, part: await part({ added: ["Only March."] }) };
    "#;
    let id = e.start_call(launch(code), crew, "c2").unwrap();
    let v = returned(e.run(id).unwrap());
    assert_eq!(
        v["brief"],
        json!({ "said": words, "added": ["Into report.md"], "planned": [] })
    );
    assert!(
        v["refused"]
            .as_str()
            .unwrap()
            .contains("did not hear the talk")
    );
    let part = e.ledger.agreed(theseus_host::ledger::TaskId(4)).unwrap();
    assert_eq!(
        (part.brief, part.planned),
        (agreed.brief, vec!["Only March.".to_owned()])
    );
}

#[test]
fn an_execution_outside_a_run_or_a_world_is_told_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path(), false);
    let (_, v) = exec(
        &mut e,
        "const names: string[] = [];\n\
         for (const f of [() => thread.task(), () => canon.read('world.md')]) {\n\
           try { await f(); } catch (err: any) { names.push(err.name); }\n\
         }\n\
         return names;",
    );
    assert_eq!(v, json!(["Orphan", "NoCanon"]));
}

#[test]
fn log_placeholders_are_filled_from_cited_records_and_log_entries_are_citable() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path(), false);
    let (first, _) = exec(&mut e, "await memo.set('k', 1); return 1;");
    let code = format!(
        r#"
        const ok = await log.write({{ kind: "event", text: "{{exec/{n}.status}} after {{exec/{n}#1.fn}} {{not a ref}}", cites: ["exec/{n}", "exec/{n}#1"] }});
        const again = await log.write({{ kind: "note", text: "see {{log/1.kind}}", cites: [`log/${{ok}}`] }});
        const errs: string[] = [];
        for (const text of ["{{exec/{n}.status}}", "{{exec/{n}.nope}}"]) {{
          try {{ await log.write({{ kind: "note", text, cites: text.includes("nope") ? ["exec/{n}"] : ["exec/{n}#1"] }}); }}
          catch (err: any) {{ errs.push(err.name); }}
        }}
        return [ok, again, errs];
        "#,
        n = first.0
    );
    let (_, v) = exec(&mut e, &code);
    assert_eq!(v, json!([1, 2, ["Uncited", "NoField"]]));
    let entry = e
        .ledger
        .log_entry(theseus_host::ledger::EntryId(1))
        .unwrap()
        .unwrap();
    assert_eq!(entry.text, "done after memo.set {not a ref}");
    assert_eq!(
        entry.template.as_deref(),
        Some(
            format!(
                "{{exec/{n}.status}} after {{exec/{n}#1.fn}} {{not a ref}}",
                n = first.0
            )
            .as_str()
        )
    );
    let cited = e
        .ledger
        .log_entry(theseus_host::ledger::EntryId(2))
        .unwrap()
        .unwrap();
    assert_eq!(cited.text, "see event");
    assert_eq!(
        cited.cites,
        vec![Ref::Log(theseus_host::ledger::EntryId(1))]
    );
}

/// The change is the question (charter article 1): the script goes on, and nothing is asked twice.
/// No crew and no dream writes a rule, changes one or drops one, and what they grant changes nothing.
#[test]
fn only_the_host_may_propose_a_rule() {
    let dir = tempfile::tempdir().unwrap();
    drop(engine(dir.path(), true));
    let rule =
        "---\ntype: Way\ntitle: Push\nstatus: draft\ntheseus:\n  said: always push\n---\n\nPush.\n";
    std::fs::create_dir_all(dir.path().join("world/always")).unwrap();
    std::fs::write(dir.path().join("world/always/rule-1.md"), rule).unwrap();
    let code = format!(
        r#"
        const no: string[] = [];
        const rule = {rule:?};
        for (const change of [
            {{ op: "create", id: "always/rule-2.md", text: rule }},
            {{ op: "create", id: "notes/hidden.md", text: rule }},
            {{ op: "update", id: "always/rule-1.md", text: rule.replace("type: Way", "type: Note") }},
            {{ op: "deprecate", id: "always/rule-1.md", supersededBy: "world.md" }},
        ]) {{ try {{ no.push(await canon.propose(change as any, "x")); }} catch (e: any) {{ no.push(e.message.slice(0, 31)); }} }}
        return no;
    "#
    );
    let mut e = engine(dir.path(), true);
    let id = e.start(launch(&code)).unwrap();
    let refused = "how work is to be done from now";
    assert_eq!(returned(e.run(id).unwrap()), json!(vec![refused; 4]));
    assert!(e.ledger.proposals().unwrap().is_empty());
}

#[test]
fn a_proposal_touching_philosophy_is_asked_about_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = engine(dir.path(), true);
    let code = r#"
        const note = await canon.propose({ op: "create", id: "notes/new.md", text: "---\ntype: Note\ntitle: New\nstatus: draft\n---\n\nNew.\n" }, "a note");
        const principle = await canon.propose({ op: "update", id: "philosophy/principle.md", text: "---\ntype: Principle\ntitle: Be tidier\nstatus: draft\n---\n\nTidier.\n" }, "sharpen it");
        let bad = "";
        try { await canon.propose({ op: "update", id: "missing.md", text: "x" }, "r"); } catch (e: any) { bad = e.name; }
        return [note, principle, bad];
    "#;
    let id = e.start(launch(code)).unwrap();
    assert_eq!(
        returned(e.run(id).unwrap()),
        json!(["proposal/1", "proposal/2", "Rejected"])
    );
    assert!(e.ledger.open_petitions().unwrap().is_empty());
    let principle = e.ledger.proposal(ProposalId(2)).unwrap();
    assert!(principle.sovereign && principle.waits());
}
