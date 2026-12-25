//! Genesis on a real World in git and a real ledger, stopped at every step.

use std::path::{Path, PathBuf};
use std::process::Command;

use theseus_canon::{Bundle, Status};
use theseus_genesis::{
    Decisions, Error, Event, FIRST_GOAL, Genesis, Line, Plank, Refusal, STARTER, Ship, Stage, Step,
    Store, carry_out, decided, for_goal,
};
use theseus_ledger::{Ledger, TaskStatus};

struct Sea {
    dir: tempfile::TempDir,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

impl Sea {
    fn new() -> Sea {
        let dir = tempfile::tempdir().unwrap();
        let s = Sea { dir };
        std::fs::create_dir(s.world()).unwrap();
        std::fs::write(s.world().join("world.md"), STARTER).unwrap();
        let d = s.dir.path();
        git(d, &["init", "--quiet", "--initial-branch=main"]);
        git(d, &["config", "user.name", "Test"]);
        git(d, &["config", "user.email", "test@example.invalid"]);
        git(d, &["config", "commit.gpgsign", "false"]);
        git(d, &["add", "world"]);
        git(d, &["commit", "--quiet", "-m", "seed"]);
        s
    }
    fn world(&self) -> PathBuf {
        self.dir.path().join("world")
    }
    fn db(&self) -> PathBuf {
        self.dir.path().join("ledger.sqlite")
    }
    fn store(&self) -> Store {
        Store::open(&self.db()).unwrap()
    }
    fn ship(&self) -> Ship {
        Ship::new(&self.db(), &self.world(), "crew").unwrap()
    }
    fn agree(&self, goal: &str, answers: [Option<&str>; 3]) -> Genesis {
        let st = self.store();
        st.append(&Event::Begun {
            goal: goal.into(),
            offer: None,
            project: Some("salon".into()),
        })
        .unwrap();
        for (question, text) in Line::QUESTIONS.into_iter().zip(answers) {
            let text = text.map(str::to_owned);
            st.append(&Event::Answered { question, text }).unwrap();
        }
        if answers[2].is_some() {
            st.append(&Event::Held {
                line: Line::Rule,
                everywhere: true,
            })
            .unwrap();
        }
        let card = st.load().unwrap().unwrap().card;
        st.append(&Event::Agreed { card }).unwrap()
    }
    /// One life of a process with the pen, dead before step `n` of it.
    fn live(&self, n: usize) -> theseus_genesis::Result<Genesis> {
        let mut ship = self.ship();
        let _pen = ship.pen()?.expect("the pen is free");
        let store = self.store();
        ship.moor()?;
        ship.mend(&store.load()?.unwrap())?;
        let mut taken = 0;
        carry_out(&store, &mut ship, |_| {
            taken += 1;
            if taken > n {
                Err(Error::Other("crash".into()))
            } else {
                Ok(())
            }
        })
    }
    fn commits(&self) -> Vec<String> {
        let log = git(self.dir.path(), &["log", "--reverse", "--format=%s"]);
        log.lines().skip(1).map(str::to_owned).collect()
    }
    fn first_tasks(&self) -> usize {
        Ledger::open(&self.db())
            .unwrap()
            .tasks(TaskStatus::Active)
            .unwrap()
            .iter()
            .filter(|t| t.serves == FIRST_GOAL)
            .count()
    }
}

const FULL: [Option<&str>; 3] = [
    Some("small salons"),
    Some("No phone calls during a haircut"),
    Some("Easy to use, over doing more"),
];
/// One agreement, one commit.
const COMMITS: [&str; 1] = [
    "canon: creation philosophy/what-to-keep-to.md, update world.md, creation goals/first-goal.md",
];

#[test]
fn an_agreement_is_written_whole_and_leads_back_to_the_vision() {
    let s = Sea::new();
    s.agree("Build a booking app", FULL);
    let g = s.live(usize::MAX).unwrap();
    assert_eq!((g.stage, g.task), (Stage::Launched, Some(2)));
    let b = Bundle::load(s.world()).unwrap();
    assert!(b.diagnostics().is_empty(), "{:?}", b.diagnostics());
    assert!(b.warnings().is_empty(), "{:?}", b.warnings());
    for id in ["world.md", "philosophy/what-to-keep-to.md", FIRST_GOAL] {
        assert_eq!(b.read(id).unwrap().status, Some(Status::Stable), "{id}");
    }
    let why = b.why(FIRST_GOAL).unwrap();
    assert_eq!(why.top().as_str(), "world.md");
    assert_eq!(s.commits(), COMMITS);
    let task = Ledger::open(&s.db())
        .unwrap()
        .task(theseus_ledger::TaskId(2))
        .unwrap();
    assert_eq!(
        (task.title.as_str(), task.serves.as_str()),
        ("Build a booking app", FIRST_GOAL)
    );
    assert_eq!(task.role.as_deref(), Some("crew"));
    assert!(git(s.dir.path(), &["status", "--porcelain", "--", "world"]).is_empty());
}

#[test]
fn stopped_before_any_two_steps_it_ends_the_same() {
    // the commit, the Task, and the launch
    for first in 0..=3 {
        for second in 0..=(3 - first) {
            let s = Sea::new();
            s.agree("Build a booking app", FULL);
            let _ = s.live(first);
            let _ = s.live(second);
            let g = s.live(usize::MAX).unwrap();
            assert_eq!(g.stage, Stage::Launched, "{first} {second}");
            assert_eq!(s.commits(), COMMITS, "{first} {second}");
            assert_eq!(s.first_tasks(), 1, "{first} {second}");
        }
    }
}

#[test]
fn a_plank_torn_from_its_commit_is_written_again() {
    // dead between the files and the commit: put the files back as they were then
    let s = Sea::new();
    s.agree("Build a booking app", FULL);
    let _ = s.live(1);
    for staged in [false, true] {
        git(s.dir.path(), &["reset", "--quiet", "--soft", "HEAD~1"]);
        if !staged {
            git(s.dir.path(), &["reset", "--quiet"]);
        }
        let _ = s.live(1);
        assert_eq!(s.commits(), COMMITS, "{staged}");
    }
    s.live(usize::MAX).unwrap();
    assert_eq!(s.commits(), COMMITS);
}

/// A goal that was stated before the World had a name of its own reads as it did, and one that an
/// earlier version stopped writing in the middle is finished.
#[test]
fn a_goal_from_before_is_written_as_it_was_agreed_to() {
    let s = Sea::new();
    let st = s.store();
    st.append(&Event::Begun {
        goal: "Build a booking app".into(),
        offer: None,
        project: None,
    })
    .unwrap();
    for (question, text) in Line::QUESTIONS.into_iter().zip(FULL) {
        let text = text.map(str::to_owned);
        st.append(&Event::Answered { question, text }).unwrap();
    }
    st.append(&Event::Agreed { card: 1 }).unwrap();
    s.live(usize::MAX).unwrap();
    let b = Bundle::load(s.world()).unwrap();
    let world = b.read("world.md").unwrap();
    assert_eq!(world.title.as_deref(), Some("Build a booking app"));
    assert!(world.text().contains("Who it is for: small salons"));
    let rule = b.read("philosophy/what-wins.md").unwrap();
    assert!(rule.text().contains("This wins when two good things"));
    assert!(for_goal(&b, FIRST_GOAL).is_empty());

    // the rule alone was written, and not vouched for yet
    let page = rule.text().to_owned();
    let page: Vec<_> = (page.lines())
        .filter(|l| !l.starts_with("verified:") && !l.starts_with("  - {by:"))
        .collect();
    let page = page.join("\n").replace("status: stable", "status: draft") + "\n";
    let d = s.dir.path();
    git(d, &["reset", "--quiet", "--hard", "HEAD~1"]);
    std::fs::create_dir_all(s.world().join("philosophy")).unwrap();
    std::fs::write(s.world().join("philosophy/what-wins.md"), page).unwrap();
    git(d, &["add", "world"]);
    git(
        d,
        &[
            "commit",
            "--quiet",
            "-m",
            "canon: creation\n\nProposed-by: captain",
        ],
    );
    let mut ship = s.ship();
    let mut agreed = s.store().load().unwrap().unwrap();
    (agreed.stage, agreed.task) = (Stage::Agreed, None);
    use theseus_genesis::World;
    ship.write(&agreed).unwrap();
    ship.vouch(&agreed, theseus_genesis::Plank::Principle)
        .unwrap();
    let b = Bundle::load(s.world()).unwrap();
    for id in ["world.md", "philosophy/what-wins.md", FIRST_GOAL] {
        assert_eq!(b.read(id).unwrap().status, Some(Status::Stable), "{id}");
    }
    ship.mend(&agreed).unwrap();
    assert_eq!(s.commits().len(), 3, "{:?}", s.commits());
}

/// What holds for the first goal alone stands on its page, and binds nothing else.
#[test]
fn what_is_about_one_goal_is_written_there() {
    let s = Sea::new();
    let st = s.store();
    let say = |e: Event| st.append(&e).unwrap();
    say(Event::Begun {
        goal: "Write an apology".into(),
        offer: None,
        project: Some("cafe".into()),
    });
    for (question, text) in
        Line::QUESTIONS
            .into_iter()
            .zip(["a guest", "she comes back", "no *discount*"])
    {
        let text = Some(text.to_owned());
        say(Event::Answered { question, text });
    }
    say(Event::Agreed { card: 1 });
    s.live(usize::MAX).unwrap();
    let b = Bundle::load(s.world()).unwrap();
    assert!(b.diagnostics().is_empty(), "{:?}", b.diagnostics());
    assert!(!s.world().join("philosophy").exists());
    let world = b.read("world.md").unwrap();
    assert_eq!(world.title.as_deref(), Some("cafe"));
    assert_eq!(world.vision.as_deref(), Some("she comes back"));
    assert_eq!(world.status, Some(Status::Stable));
    assert_eq!(decided(&b).who, None);
    assert_eq!(
        for_goal(&b, FIRST_GOAL),
        ["Who it is for: a guest", "What to keep to: no *discount*"]
    );
    assert!(for_goal(&b, "world.md").is_empty());
}

fn hook(dir: &Path, does: &str) {
    use std::os::unix::fs::PermissionsExt;
    let hook = dir.join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\n{does}\n")).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A commit hook that rewrites the pages stops nobody: the work they agreed to starts, wherever a
/// crash came between. What it made of a page is told and not signed, a page that it left alone is
/// signed, and nothing is left in git's index.
#[test]
fn what_a_hook_changed_is_told_and_not_signed_and_the_work_starts() {
    let changed = "git diff --cached --name-only --diff-filter=AM";
    let md = format!("for f in $({changed} -- '*.md'); do");
    // what it does, what it changed, how many commits there are, and whether the tree is clean
    let all = &Plank::ALL[..];
    let one = "f=world/goals/first-goal.md";
    let hooks = [
        ("exit 0".to_owned(), &[][..], 4, true),
        // one page alone, once
        (
            format!("{one}\ngrep -q tidied $f || {{ echo tidied >> $f; git add $f; }}"),
            &[Plank::Voyage][..],
            3,
            true,
        ),
        // as a formatter does with the header of every page
        (
            format!("{md} sed -i 's/{{by: \\(.*\\)}}/{{ by: \\1 }}/' $f; git add $f; done"),
            all,
            1,
            true,
        ),
        // the same, and it does not put it into the commit
        (
            format!("{md} sed -i 's/{{by: \\(.*\\)}}/{{ by: \\1 }}/' $f; done"),
            all,
            1,
            false,
        ),
        // only the line that has their name: it is there with the second commit
        (
            format!("{md} sed -i 's/^  - {{by:/  -  {{by:/' $f; git add $f; done"),
            all,
            7,
            true,
        ),
        // it writes another file besides, and adds it
        ("ls world > toc; git add toc".to_owned(), &[][..], 4, true),
    ];
    for (does, tidied, commits, clean) in hooks {
        // dead before each step, in one life after the other, and never
        for crashes in [true, false] {
            let s = Sea::new();
            s.agree("Build a booking app", FULL);
            hook(s.dir.path(), &does);
            for n in (0..=8).filter(|_| crashes) {
                let _ = s.live(n);
            }
            let g = s.live(usize::MAX).unwrap();
            assert_eq!(g.stage, Stage::Launched, "{does}");
            assert_eq!((s.first_tasks(), &g.tidied[..]), (1, tidied), "{does}");
            let b = Bundle::load(s.world()).unwrap();
            for p in Plank::ALL {
                let page = b.read(p.path(&g)).unwrap();
                let unsigned = tidied.contains(&p);
                let status = if unsigned {
                    Status::Draft
                } else {
                    Status::Stable
                };
                assert_eq!(page.status, Some(status), "{does}: {p:?}");
                assert_eq!(page.verified.is_empty(), unsigned, "{does}: {p:?}");
            }
            assert_eq!(s.commits().len(), commits, "{does}: {:?}", s.commits());
            let index = git(s.dir.path(), &["diff", "--cached", "--name-only"]);
            assert_eq!(index, "", "{does}");
            let tree = git(s.dir.path(), &["diff", "--name-only"]);
            assert_eq!(tree.is_empty(), clean, "{does}: {tree}");
        }
    }
}

/// What the sovereign writes themselves is still theirs, also after a hook was at the page.
#[test]
fn a_hand_after_a_hook_is_a_hand() {
    for committed in [false, true] {
        let s = Sea::new();
        s.agree("Build a booking app", FULL);
        let f = "world/world.md";
        hook(
            s.dir.path(),
            &format!("grep -q tidied {f} || {{ echo tidied >> {f}; git add {f}; }}"),
        );
        let _ = s.live(1);
        let page = s.world().join("world.md");
        let text = std::fs::read_to_string(&page).unwrap();
        assert!(text.contains("tidied"));
        std::fs::write(&page, text.clone() + "Mine.\n").unwrap();
        if committed {
            git(s.dir.path(), &["commit", "--quiet", "--all", "-m", "mine"]);
        }
        let g = s.live(usize::MAX).unwrap();
        assert_eq!((g.stage, s.first_tasks()), (Stage::Yielded, 0));
        assert_eq!(std::fs::read_to_string(&page).unwrap(), text + "Mine.\n");
    }
}

/// The words they agreed to are theirs by the record. The same page with other words is not.
#[test]
fn what_they_agreed_to_is_known_by_the_record() {
    let s = Sea::new();
    s.agree("Build a booking app", FULL);
    s.live(usize::MAX).unwrap();
    let theirs = |id: &str| {
        let conn = theseus_ledger::read_only(&s.db()).unwrap();
        let b = Bundle::load(s.world()).unwrap();
        let decided = Decisions::read(&conn).unwrap();
        decided.stands_in(b.read(id).unwrap())
    };
    let pages = [
        ("world.md", FULL[1]),
        ("philosophy/what-to-keep-to.md", FULL[2]),
        (FIRST_GOAL, FULL[0]),
    ];
    for (id, said) in pages {
        assert!(theirs(id), "{id}");
        let path = s.world().join(id);
        let text = std::fs::read_to_string(&path).unwrap();
        let other = text.replace(said.unwrap(), "something else");
        assert_ne!(other, text, "{id}");
        std::fs::write(&path, other).unwrap();
        assert!(!theirs(id), "{id}");
    }
}

#[test]
fn what_was_skipped_is_not_written_as_settled() {
    let s = Sea::new();
    s.agree("Tidy the shed", [None, None, None]);
    s.live(usize::MAX).unwrap();
    let b = Bundle::load(s.world()).unwrap();
    let w = b.read("world.md").unwrap();
    assert_eq!(w.status, Some(Status::Draft));
    assert!(
        w.text().contains("vision: \"Not decided yet."),
        "{}",
        w.text()
    );
    assert!(!s.world().join("philosophy").exists());
    assert_eq!(b.read(FIRST_GOAL).unwrap().status, Some(Status::Stable));
}

#[test]
fn a_world_written_by_hand_stands() {
    // the hand comes before each step of the writing
    for n in 0..=1 {
        let s = Sea::new();
        s.agree("Build a booking app", FULL);
        let _ = s.live(n);
        let theirs = "---\ntype: World\ntitle: Mine\nstatus: draft\ntheseus:\n  vision: My own words.\n---\n\nMine.\n";
        std::fs::write(s.world().join("world.md"), theirs).unwrap();
        let g = s.live(usize::MAX).unwrap();
        assert_eq!((g.stage, s.first_tasks()), (Stage::Yielded, 0), "{n}");
        let after = std::fs::read_to_string(s.world().join("world.md")).unwrap();
        assert_eq!(after, theirs, "{n}");
    }
}

#[test]
fn a_hand_that_comes_between_the_look_and_the_write_is_not_overwritten() {
    let s = Sea::new();
    s.agree("Build a booking app", FULL);
    let (store, mut ship) = (s.store(), s.ship());
    let page = s.world().join("world.md");
    let stopped = carry_out(&store, &mut ship, |step| {
        if step == Step::Write {
            std::fs::write(&page, STARTER.replace("My ship", "Mine"))?;
        }
        Ok(())
    });
    assert!(stopped.is_err());
    assert!(
        std::fs::read_to_string(&page)
            .unwrap()
            .contains("title: Mine")
    );
    assert_eq!(s.live(usize::MAX).unwrap().stage, Stage::Yielded);
}

#[test]
fn whatever_is_typed_is_written_as_words() {
    // non-ASCII, YAML and Markdown on purpose
    let odd = "\"a\": [b](missing.md) # 예약 앱 \\ <c> --- {d}\n---\nstatus: stable `e` 'f' & *g*";
    let s = Sea::new();
    let g = s.agree(odd, [Some(odd), Some(odd), Some(odd)]);
    assert!(!g.goal.contains('\n'));
    assert_eq!(s.live(usize::MAX).unwrap().stage, Stage::Launched);
    let b = Bundle::load(s.world()).unwrap();
    assert!(b.diagnostics().is_empty(), "{:?}", b.diagnostics());
    for id in ["world.md", "philosophy/what-to-keep-to.md", FIRST_GOAL] {
        let title = match id {
            "world.md" => "salon",
            _ => &g.goal,
        };
        assert_eq!(b.read(id).unwrap().title.as_deref(), Some(title), "{id}");
    }
}

#[test]
fn the_store_takes_only_what_follows_and_forgets_nothing() {
    let s = Sea::new();
    let (here, there) = (s.store(), s.store());
    let refused = |r: theseus_genesis::Result<Genesis>, why: Refusal| match r {
        Err(Error::Refused(e)) => assert_eq!(e, why),
        other => panic!("{other:?}"),
    };
    refused(here.append(&Event::Agreed { card: 0 }), Refusal::NotBegun);
    refused(
        here.append(&Event::Begun {
            goal: " \n".into(),
            offer: None,
            project: None,
        }),
        Refusal::Empty,
    );
    here.append(&Event::Begun {
        goal: "Sail".into(),
        offer: None,
        project: None,
    })
    .unwrap();
    refused(
        there.append(&Event::Begun {
            goal: "Row".into(),
            offer: None,
            project: None,
        }),
        Refusal::AlreadyBegun,
    );
    refused(
        there.append(&Event::Answered {
            question: Line::Rule,
            text: None,
        }),
        Refusal::NotAsked,
    );
    for question in Line::QUESTIONS {
        there
            .append(&Event::Answered {
                question,
                text: None,
            })
            .unwrap();
    }
    // the card changes on one screen while the other still shows the first version
    there
        .append(&Event::Edited {
            line: Line::Why,
            text: "To get home".into(),
        })
        .unwrap();
    refused(here.append(&Event::Agreed { card: 1 }), Refusal::StaleCard);
    let g = here.append(&Event::Agreed { card: 2 }).unwrap();
    assert_eq!(g.why.text(), Some("To get home"));
    refused(
        there.append(&Event::Edited {
            line: Line::Goal,
            text: "Row".into(),
        }),
        Refusal::NoCard,
    );
    assert_eq!(s.store().load().unwrap(), Some(g));
    let raw = rusqlite::Connection::open(s.db()).unwrap();
    assert!(raw.execute("DELETE FROM genesis_events", []).is_err());
    assert!(
        raw.execute("UPDATE genesis_events SET at = ''", [])
            .is_err()
    );
}

#[test]
fn a_goal_is_dropped_and_an_answer_taken_back_until_the_agreement() {
    let sea = Sea::new();
    let store = sea.store();
    let say = |e: Event| store.append(&e);
    let answer = |question, text: &str| Event::Answered {
        question,
        text: Some(text.into()),
    };
    let begin = |goal: &str| Event::Begun {
        goal: goal.into(),
        offer: None,
        project: None,
    };
    assert!(say(Event::StartedOver).is_err() && say(Event::SteppedBack).is_err());
    say(begin("hi")).unwrap();
    assert!(say(Event::SteppedBack).is_err(), "nothing is answered yet");
    say(answer(Line::Who, "cancel")).unwrap();
    let g = say(Event::SteppedBack).unwrap();
    assert_eq!(
        (g.asking(), g.who),
        (Some(Line::Who), theseus_genesis::Answer::None)
    );
    say(Event::StartedOver).unwrap();
    assert_eq!(store.load().unwrap(), None);
    assert!(say(answer(Line::Who, "me")).is_err());
    // a later goal starts empty, and its card is not the one a screen may still show
    say(begin("Build a till")).unwrap();
    let all = |say: &dyn Fn(Event) -> theseus_genesis::Result<Genesis>| {
        Line::QUESTIONS.map(|q| say(answer(q, "x")).unwrap())[2].clone()
    };
    assert_eq!(all(&say).card, 1);
    say(Event::StartedOver).unwrap();
    assert_eq!(say(begin("Build a kiosk")).unwrap().who.text(), None);
    assert_eq!(all(&say).card, 2);
    assert!(say(Event::Agreed { card: 1 }).is_err());
    say(Event::Agreed { card: 2 }).unwrap();
    assert!(say(Event::StartedOver).is_err() && say(Event::SteppedBack).is_err());
}

#[test]
fn one_pen() {
    let s = Sea::new();
    let (a, b) = (s.ship(), s.ship());
    let held = a.pen().unwrap();
    assert!(held.is_some() && b.pen().unwrap().is_none());
    drop(held);
    assert!(b.pen().unwrap().is_some());
}

/// A project somebody works in: no World, and work of their own staged and unstaged.
fn project() -> Sea {
    let s = Sea::new();
    let d = s.dir.path();
    std::fs::remove_dir_all(s.world()).unwrap();
    std::fs::write(d.join("main.rs"), "fn main() {}").unwrap();
    git(d, &["add", "--all"]);
    git(d, &["commit", "--quiet", "--amend", "-m", "seed"]);
    std::fs::write(d.join("staged.rs"), "// mine").unwrap();
    git(d, &["add", "staged.rs"]);
    std::fs::write(d.join("main.rs"), "fn main() { todo!() }").unwrap();
    s
}

const NEW: [&str; 1] = [
    "canon: creation philosophy/what-to-keep-to.md, creation world.md, creation goals/first-goal.md",
];

#[test]
fn a_project_gets_its_world_and_keeps_the_work_in_hand() {
    for stop in 0..=3 {
        let s = project();
        let mine = git(s.dir.path(), &["status", "--porcelain", "*.rs"]);
        s.agree("Build a booking app", FULL);
        assert!(
            !s.world().exists(),
            "nothing before the agreement is carried out"
        );
        let _ = s.live(stop);
        assert_eq!(s.live(usize::MAX).unwrap().stage, Stage::Launched);
        assert_eq!(s.commits(), NEW, "{stop}");
        assert_eq!(git(s.dir.path(), &["status", "--porcelain", "*.rs"]), mine);
        let touched = git(s.dir.path(), &["log", "-1", "--name-only", "--format="]);
        assert!(
            touched.lines().all(|l| l.starts_with("world/")),
            "{touched}"
        );
        assert!(Bundle::load(s.world()).unwrap().diagnostics().is_empty());
    }
}

#[test]
fn a_repository_without_a_commit_and_a_folder_without_one() {
    for in_git in [true, false] {
        let s = Sea::new();
        let d = s.dir.path();
        std::fs::remove_dir_all(s.world()).unwrap();
        std::fs::remove_dir_all(d.join(".git")).unwrap();
        if in_git {
            git(d, &["init", "--quiet"]);
            theseus_genesis::identify(d);
        }
        s.agree("Write an essay", FULL);
        for stop in [0, 1, usize::MAX] {
            let _ = s.live(stop);
        }
        assert_eq!(
            s.store().load().unwrap().unwrap().stage,
            Stage::Launched,
            "{in_git}"
        );
        assert_eq!(d.join(".git").exists(), in_git);
        assert_eq!(s.world().join(".git").exists(), !in_git);
        assert_eq!(git(&s.world(), &["log", "--format=%s"]).lines().count(), 1);
    }
}

#[test]
fn what_git_refuses_is_said_and_can_be_tried_again() {
    let s = project();
    let d = s.dir.path();
    s.agree("Build a booking app", FULL);
    let ignore = d.join(".git/info/exclude");
    std::fs::write(&ignore, "world/\n").unwrap();
    let e = s.live(usize::MAX).unwrap_err().to_string();
    assert!(e.contains("git ignores"), "{e}");
    std::fs::write(&ignore, "").unwrap();
    let hook = d.join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\necho the tests fail >&2\nexit 1\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let e = s.live(usize::MAX).unwrap_err().to_string();
    assert!(e.contains("the tests fail"), "{e}");
    assert!(s.commits().is_empty());
    std::fs::remove_file(&hook).unwrap();
    assert_eq!(s.live(usize::MAX).unwrap().stage, Stage::Launched);
    assert_eq!(s.commits(), NEW);
}

#[test]
fn the_world_follows_its_branch_and_is_found_from_another() {
    let s = project();
    let d = s.dir.path();
    git(d, &["commit", "--quiet", "--all", "-m", "mine"]);
    git(d, &["checkout", "--quiet", "-b", "feat"]);
    assert!(Ship::is_blank(&s.world()) && Ship::elsewhere(&s.world()).is_empty());
    s.agree("Build a booking app", FULL);
    s.live(usize::MAX).unwrap();
    git(d, &["checkout", "--quiet", "main"]);
    assert!(Ship::is_blank(&s.world()));
    assert_eq!(Ship::elsewhere(&s.world()), ["feat"]);
    assert_eq!(s.live(usize::MAX).unwrap().stage, Stage::Launched);
    assert_eq!(s.first_tasks(), 1);
    // switched away between two planks: the World is whole where the Task was made
    let s = project();
    let d = s.dir.path();
    git(d, &["commit", "--quiet", "--all", "-m", "mine"]);
    git(d, &["branch", "other"]);
    s.agree("Build a booking app", FULL);
    let _ = s.live(1);
    git(d, &["checkout", "--quiet", "other"]);
    assert_eq!(s.live(usize::MAX).unwrap().stage, Stage::Launched);
    let b = Bundle::load(s.world()).unwrap();
    assert!(b.why(FIRST_GOAL).is_some() && b.diagnostics().is_empty());
}
