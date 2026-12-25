//! Genesis on a real World in git and a real ledger, stopped at every step.

use std::path::{Path, PathBuf};
use std::process::Command;

use theseus_canon::{Bundle, Status};
use theseus_genesis::{
    Error, Event, FIRST_GOAL, Genesis, Line, Refusal, STARTER, Ship, Stage, Step, Store, carry_out,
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
        st.append(&Event::Begun { goal: goal.into() }).unwrap();
        for (question, text) in Line::QUESTIONS.into_iter().zip(answers) {
            let text = text.map(str::to_owned);
            st.append(&Event::Answered { question, text }).unwrap();
        }
        st.append(&Event::Agreed { card: 1 }).unwrap()
    }
    /// One life of a process with the pen, dead before step `n` of it.
    fn live(&self, n: usize) -> theseus_genesis::Result<Genesis> {
        let mut ship = self.ship();
        let _pen = ship.pen()?.expect("the pen is free");
        let store = self.store();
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
            .len()
    }
}

const FULL: [Option<&str>; 3] = [
    Some("small salons"),
    Some("No phone calls during a haircut"),
    Some("Easy to use, over doing more"),
];
const COMMITS: [&str; 6] = [
    "canon: creation philosophy/what-wins.md",
    "canon: verify philosophy/what-wins.md",
    "canon: update world.md",
    "canon: verify world.md",
    "canon: creation goals/first-goal.md",
    "canon: verify goals/first-goal.md",
];

#[test]
fn an_agreement_is_written_whole_and_leads_back_to_the_vision() {
    let s = Sea::new();
    s.agree("Build a booking app", FULL);
    let g = s.live(usize::MAX).unwrap();
    assert_eq!((g.stage, g.task), (Stage::Launched, Some(1)));
    let b = Bundle::load(s.world()).unwrap();
    assert!(b.diagnostics().is_empty(), "{:?}", b.diagnostics());
    assert!(b.warnings().is_empty(), "{:?}", b.warnings());
    for id in ["world.md", "philosophy/what-wins.md", FIRST_GOAL] {
        assert_eq!(b.read(id).unwrap().status, Some(Status::Stable), "{id}");
    }
    let why = b.why(FIRST_GOAL).unwrap();
    assert_eq!(why.top().as_str(), "world.md");
    assert_eq!(s.commits(), COMMITS);
    let task = Ledger::open(&s.db())
        .unwrap()
        .task(theseus_ledger::TaskId(1))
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
    // 6 commits, the Task, and the launch
    for first in 0..=8 {
        for second in 0..=(8 - first) {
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
    // dead between the file and the commit of each of the six: put the file back as it was then
    for n in 0..6 {
        let s = Sea::new();
        s.agree("Build a booking app", FULL);
        let _ = s.live(n + 1);
        for staged in [false, true] {
            git(s.dir.path(), &["reset", "--quiet", "--soft", "HEAD~1"]);
            if !staged {
                git(s.dir.path(), &["reset", "--quiet"]);
            }
            let _ = s.live(1);
            assert_eq!(s.commits().len(), n + 1, "{n} {staged}: {:?}", s.commits());
        }
        s.live(usize::MAX).unwrap();
        assert_eq!(s.commits(), COMMITS, "{n}");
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
    for n in 0..=6 {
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
        if step == Step::Write(theseus_genesis::Plank::World) {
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
    for id in ["world.md", "philosophy/what-wins.md", FIRST_GOAL] {
        assert_eq!(
            b.read(id).unwrap().title.as_deref(),
            Some(g.goal.as_str()),
            "{id}"
        );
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
        here.append(&Event::Begun { goal: " \n".into() }),
        Refusal::Empty,
    );
    here.append(&Event::Begun {
        goal: "Sail".into(),
    })
    .unwrap();
    refused(
        there.append(&Event::Begun { goal: "Row".into() }),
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
fn one_pen() {
    let s = Sea::new();
    let (a, b) = (s.ship(), s.ship());
    let held = a.pen().unwrap();
    assert!(held.is_some() && b.pen().unwrap().is_none());
    drop(held);
    assert!(b.pen().unwrap().is_some());
}
