//! The machine against `spec/Genesis.tla`: with Genesis.cfg's constants, everything the code can
//! reach is what TLC reaches, state for state and labelled edge for edge.

use std::collections::{HashSet, VecDeque};

use theseus_genesis::{
    Answer, Event, Found, Genesis, Line, Plank, Result, Stage, Step, World, next,
};

const MAX_CARDS: u32 = 3;
const MAX_CRASHES: u32 = 2;
/// What `tlc2.TLC -dump dot,actionlabels` reports for Genesis.cfg: distinct states, and distinct
/// edges by action name.
const TLC_STATES: usize = 3509;
const TLC_EDGES: usize = 6348;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Page {
    by: &'static str,
    card: u32,
    vouched: bool,
}

/// The spec's `canon` and `tasks`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Sea {
    canon: [Page; 3],
    tasks: i64,
}

fn at(p: Plank) -> usize {
    Plank::ALL.iter().position(|q| *q == p).unwrap()
}

impl Sea {
    fn edited(&self) -> bool {
        self.canon[1].by == "hand"
    }
}

impl World for Sea {
    fn find(&self, _: &Genesis, p: Plank) -> Result<Found> {
        Ok(match self.canon[at(p)] {
            Page { by: "none", .. } => Found::Blank,
            Page { by: "hand", .. } => Found::Hand,
            Page { vouched: true, .. } => Found::Vouched,
            _ => Found::Written,
        })
    }
    fn write(&mut self, g: &Genesis, p: Plank) -> Result<()> {
        assert_eq!(self.canon[at(p)].by, "none", "written over");
        self.canon[at(p)] = Page {
            by: "genesis",
            card: g.card,
            vouched: false,
        };
        Ok(())
    }
    fn vouch(&mut self, p: Plank) -> Result<()> {
        self.canon[at(p)].vouched = true;
        Ok(())
    }
    fn task(&self) -> Result<Option<i64>> {
        Ok((self.tasks > 0).then_some(self.tasks))
    }
    fn create_task(&mut self, _: &Genesis) -> Result<i64> {
        self.tasks += 1;
        Ok(self.tasks)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct State {
    g: Option<Genesis>,
    sea: Sea,
    shown: u32,
    writer: bool,
    crashes: u32,
}

/// Every action of the spec, taken by the code that implements it.
fn steps(s: &State) -> Vec<(&'static str, State)> {
    let mut out = Vec::new();
    let mut event = |name, e: Event| {
        if let Ok(g) = Genesis::apply(s.g.as_ref(), &e, "") {
            let writer = s.writer && !g.is_over();
            out.push((
                name,
                State {
                    g: Some(g),
                    writer,
                    ..s.clone()
                },
            ));
        }
    };
    if !s.sea.edited() {
        event(
            "Begin",
            Event::Begun {
                goal: "goal".into(),
            },
        );
    }
    for question in Line::QUESTIONS {
        for text in [Some("given".into()), None] {
            event("Answer", Event::Answered { question, text });
        }
    }
    let card = s.g.as_ref().map_or(0, |g| g.card);
    if card < MAX_CARDS {
        for line in [Line::Goal, Line::Who, Line::Why, Line::Rule] {
            let text = if line == Line::Goal { "goal" } else { "given" };
            event(
                "Edit",
                Event::Edited {
                    line,
                    text: text.into(),
                },
            );
        }
    }
    event("Agree", Event::Agreed { card: s.shown });
    let stage = s.g.as_ref().map(|g| g.stage);
    if matches!(stage, Some(Stage::Asking | Stage::Card)) && s.sea.edited() {
        event("Yield", Event::Yielded);
    }
    if stage == Some(Stage::Card) && s.shown != card {
        out.push((
            "Show",
            State {
                shown: card,
                ..s.clone()
            },
        ));
    }
    let over = s.g.as_ref().is_some_and(Genesis::is_over);
    if !over && !s.sea.edited() {
        let mut n = s.clone();
        n.sea.canon[1] = Page {
            by: "hand",
            card: 0,
            vouched: false,
        };
        out.push(("HandEdit", n));
    }
    if stage.is_some() && !over && s.crashes < MAX_CRASHES {
        out.push((
            "Crash",
            State {
                shown: 0,
                writer: false,
                crashes: s.crashes + 1,
                ..s.clone()
            },
        ));
    }
    if stage == Some(Stage::Agreed) && !s.writer {
        out.push((
            "Take",
            State {
                writer: true,
                ..s.clone()
            },
        ));
    }
    if let (true, Some(g)) = (s.writer, &s.g) {
        let mut n = s.clone();
        let name = match next(g, &s.sea)
            .unwrap()
            .expect("a pen with nothing to write")
        {
            Step::Write(p) => {
                n.sea.write(g, p).unwrap();
                "Write"
            }
            Step::Vouch(p) => {
                n.sea.vouch(p).unwrap();
                "Vouch"
            }
            Step::CreateTask => {
                n.sea.create_task(g).unwrap();
                "CreateTask"
            }
            Step::Launch(task) => {
                n.g = Some(Genesis::apply(Some(g), &Event::Launched { task }, "").unwrap());
                n.writer = false;
                "Launch"
            }
            Step::Yield => {
                n.g = Some(Genesis::apply(Some(g), &Event::Yielded, "").unwrap());
                n.writer = false;
                "Yield"
            }
        };
        out.push((name, n));
    }
    out
}

/// The spec's invariants.
fn check(s: &State) {
    let Some(g) = &s.g else { return };
    let agreed = g.agreed.as_ref().map_or(0, |(card, _)| *card);
    let ours = |p: &Page| p.by == "genesis";
    assert!(
        agreed > 0 || !(s.sea.canon.iter().any(ours) || s.sea.tasks > 0),
        "NothingBeforeAgreement {s:?}"
    );
    assert!(
        s.sea
            .canon
            .iter()
            .filter(|p| ours(p))
            .all(|p| p.card == agreed),
        "WrittenIsWhatWasAgreed {s:?}"
    );
    assert!(
        agreed == 0 || agreed == g.card,
        "WrittenIsWhatWasAgreed {s:?}"
    );
    assert!(
        !s.sea.canon[1].vouched || matches!(g.why, Answer::Given(_)),
        "SkippedIsNotSettled {s:?}"
    );
    assert!(
        !ours(&s.sea.canon[0]) || matches!(g.rule, Answer::Given(_)),
        "SkippedIsNotSettled {s:?}"
    );
    assert!(s.sea.tasks <= 1, "OneFirstTask {s:?}");
}

#[test]
fn the_code_reaches_exactly_what_the_spec_does() {
    let blank = Page {
        by: "none",
        card: 0,
        vouched: false,
    };
    let init = State {
        g: None,
        sea: Sea {
            canon: [blank; 3],
            tasks: 0,
        },
        shown: 0,
        writer: false,
        crashes: 0,
    };
    let mut seen = HashSet::from([init.clone()]);
    let mut edges = HashSet::new();
    let mut queue = VecDeque::from([init]);
    while let Some(s) = queue.pop_front() {
        check(&s);
        for (name, n) in steps(&s) {
            // AgreedWasShown and HandIsKept, on the step
            assert!(name != "Agree" || s.shown == n.g.as_ref().unwrap().card);
            assert!(
                !s.sea.edited() || n.sea.canon == s.sea.canon,
                "HandIsKept {s:?}"
            );
            edges.insert((s.clone(), name, n.clone()));
            if seen.insert(n.clone()) {
                queue.push_back(n);
            }
        }
    }
    assert_eq!((seen.len(), edges.len()), (TLC_STATES, TLC_EDGES));
}
