//! The machine against `spec/Genesis.tla`: with Genesis.cfg's constants, everything the code can
//! reach is what TLC reaches, state for state and labelled edge for edge.

use std::collections::{HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};

use theseus_genesis::{
    Answer, Event, Found, Genesis, Line, Plank, Result, Stage, Step, World, next,
};

const MAX_CARDS: u32 = 3;
const MAX_CRASHES: u32 = 1;
const MAX_SWITCHES: u32 = 2;
/// What `tlc2.TLC -dump dot,actionlabels` reports for Genesis.cfg: distinct states, and distinct
/// edges by action name.
const TLC_STATES: usize = 580444;
const TLC_EDGES: usize = 1096014;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Page {
    by: &'static str,
    card: u32,
    vouched: bool,
    tidied: bool,
}

/// The spec's `canons`, `branch`, `tasks`, `home` and `hooked`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Sea {
    canons: [[Page; 3]; 2],
    branch: usize,
    tasks: i64,
    home: Option<usize>,
    hooked: bool,
}

fn at(p: Plank) -> usize {
    Plank::ALL.iter().position(|q| *q == p).unwrap()
}

impl Sea {
    fn canon(&self) -> &[Page; 3] {
        &self.canons[self.branch]
    }
    fn page(&mut self, p: Plank) -> &mut Page {
        &mut self.canons[self.branch][at(p)]
    }
    fn edited(&self) -> bool {
        self.canon()[1].by == "hand"
    }
}

impl World for Sea {
    fn find(&self, _: &Genesis, p: Plank) -> Result<Found> {
        Ok(match self.canon()[at(p)] {
            Page { by: "none", .. } => Found::Blank,
            Page { by: "hand", .. } => Found::Hand,
            Page { tidied: true, .. } => Found::Tidied,
            Page { vouched: true, .. } => Found::Vouched,
            _ => Found::Written,
        })
    }
    fn write(&mut self, g: &Genesis) -> Result<()> {
        for p in Plank::ALL.into_iter().filter(|p| p.needed(g)) {
            if self.canon()[at(p)].by == "none" {
                *self.page(p) = Page {
                    by: "genesis",
                    card: g.card,
                    vouched: p.vouchable(g) && !self.hooked,
                    tidied: false,
                };
            }
        }
        Ok(())
    }
    fn vouch(&mut self, _: &Genesis, p: Plank) -> Result<()> {
        self.page(p).vouched = true;
        Ok(())
    }
    fn task(&self) -> Result<Option<i64>> {
        Ok((self.tasks > 0).then_some(self.tasks))
    }
    fn create_task(&mut self, _: &Genesis) -> Result<i64> {
        self.tasks += 1;
        self.home = Some(self.branch);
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
    switches: u32,
}

/// Every action of the spec, taken by the code that implements it.
fn steps(s: &State) -> Vec<(&'static str, State)> {
    let mut out = Vec::new();
    let mut event = |name, e: Event| {
        if let Ok(g) = Genesis::apply(s.g.as_ref(), &e, "") {
            let writer = s.writer && !g.is_over();
            // the spec has one "none", before a goal and after one that never had a card
            let g = Some(g).filter(|g| g.stage != Stage::Dropped || g.card > 0);
            out.push((
                name,
                State {
                    g,
                    writer,
                    ..s.clone()
                },
            ));
        }
    };
    if s.sea.canons.iter().all(|c| c[1].by == "none") {
        event(
            "Begin",
            Event::Begun {
                goal: "goal".into(),
                offer: None,
                project: Some("project".into()),
            },
        );
    }
    for question in Line::QUESTIONS {
        // the last answer lays a new version of the card, and the model has so many
        let lays = question == Line::Rule && s.g.as_ref().is_some_and(|g| g.card == MAX_CARDS);
        for text in [Some("given".into()), None].into_iter().filter(|_| !lays) {
            event("Answer", Event::Answered { question, text });
        }
    }
    let card = s.g.as_ref().map_or(0, |g| g.card);
    event("StepBack", Event::SteppedBack);
    event("StartOver", Event::StartedOver);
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
        for line in Line::QUESTIONS {
            let everywhere = !s.g.as_ref().is_some_and(|g| g.is_wide(line));
            event("Hold", Event::Held { line, everywhere });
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
        *n.sea.page(Plank::World) = Page {
            by: "hand",
            card: 0,
            vouched: false,
            tidied: false,
        };
        out.push(("HandEdit", n));
    }
    let stated = stage.is_some_and(|s| s != Stage::Dropped);
    if stated && !over && s.crashes < MAX_CRASHES {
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
    if s.switches < MAX_SWITCHES {
        let mut n = s.clone();
        n.sea.branch = 1 - s.sea.branch;
        n.switches += 1;
        out.push(("Switch", n));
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
            Step::Write => {
                n.sea.write(g).unwrap();
                let new = |p: &Plank| s.sea.canon()[at(*p)] != n.sea.canon()[at(*p)];
                let new: Vec<Plank> = Plank::ALL.into_iter().filter(new).collect();
                // the hook may change any of them
                for changed in 1..1usize << if s.sea.hooked { new.len() } else { 0 } {
                    let mut n = n.clone();
                    for (i, p) in new.iter().enumerate() {
                        n.sea.page(*p).tidied = changed >> i & 1 == 1;
                    }
                    out.push(("Write", n));
                }
                "Write"
            }
            Step::Vouch(p) => {
                if s.sea.hooked {
                    let mut n = n.clone();
                    n.sea.page(p).tidied = true;
                    out.push(("Vouch", n));
                }
                n.sea.vouch(g, p).unwrap();
                "Vouch"
            }
            Step::Tell(planks) => {
                n.g = Some(Genesis::apply(Some(g), &Event::Tidied { planks }, "").unwrap());
                "Tell"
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
        agreed == 0 || agreed == g.card,
        "WrittenIsWhatWasAgreed {s:?}"
    );
    assert!(
        agreed > 0 || s.sea.tasks == 0,
        "NothingBeforeAgreement {s:?}"
    );
    for canon in &s.sea.canons {
        for p in canon.iter().filter(|p| ours(p)) {
            assert!(agreed > 0, "NothingBeforeAgreement {s:?}");
            assert_eq!(p.card, agreed, "WrittenIsWhatWasAgreed {s:?}");
            let unsigned = !p.tidied || s.sea.hooked && !p.vouched;
            assert!(unsigned, "NoNameUnderAHooksWords {s:?}");
        }
        assert!(
            !canon[1].vouched || g.holds(Line::Why, true).is_some(),
            "SkippedIsNotSettled and OneGoalBindsNoOther {s:?}"
        );
        assert!(
            !ours(&canon[0]) || g.holds(Line::Rule, true).is_some(),
            "SkippedIsNotSettled and OneGoalBindsNoOther {s:?}"
        );
    }
    for canon in s.sea.canons.iter().filter(|c| c[1].by != "hand") {
        let stands = |p: Plank| {
            let page = &canon[at(p)];
            !p.needed(g) || ours(page) && (page.vouched || page.tidied || !p.vouchable(g))
        };
        let mut needed = Plank::ALL.into_iter().filter(|p| p.needed(g));
        let all = needed.all(|p| ours(&canon[at(p)]));
        let nothing = canon.iter().all(|p| p.by == "none");
        assert!(
            nothing || Plank::ALL.into_iter().all(stands) || s.sea.hooked && all,
            "WholeOrNothing {s:?}"
        );
    }
    assert!(s.sea.tasks <= 1, "OneFirstTask {s:?}");
}

#[test]
fn the_code_reaches_exactly_what_the_spec_does() {
    let blank = Page {
        by: "none",
        card: 0,
        vouched: false,
        tidied: false,
    };
    let init = |hooked| State {
        g: None,
        sea: Sea {
            canons: [[blank; 3]; 2],
            branch: 0,
            tasks: 0,
            home: None,
            hooked,
        },
        shown: 0,
        writer: false,
        crashes: 0,
        switches: 0,
    };
    // half a million states, so what was seen of them is kept as a hash
    let mark = |s: &State| {
        let mut h = DefaultHasher::new();
        s.hash(&mut h);
        h.finish()
    };
    let mut seen: HashSet<u64> = [false, true].map(|h| mark(&init(h))).into();
    let mut edges = HashSet::new();
    let mut queue = VecDeque::from([init(false), init(true)]);
    while let Some(s) = queue.pop_front() {
        check(&s);
        for (name, n) in steps(&s) {
            // AgreedWasShown and HandIsKept, on the step
            assert!(name != "Agree" || s.shown == n.g.as_ref().unwrap().card);
            // VersionIsOneCard and AnswersAreKept
            let said = |s: &State| {
                let g = s.g.as_ref()?;
                Some((
                    g.stage,
                    Line::QUESTIONS.map(|q| (g.answer(q).clone(), g.is_wide(q))),
                ))
            };
            let card = |s: &State| s.g.as_ref().map_or(0, |g| g.card);
            let lays = n.g.as_ref().is_some_and(|g| g.stage == Stage::Card) && said(&s) != said(&n);
            assert!(!lays || card(&n) > card(&s), "VersionIsOneCard {s:?}");
            let given = |s: &State| {
                said(s).map_or(0, |(_, a)| a.iter().filter(|a| a.0 != Answer::None).count())
            };
            assert!(
                given(&n) >= given(&s) || ["StepBack", "StartOver"].contains(&name),
                "AnswersAreKept {s:?}"
            );
            for (was, is) in s.sea.canons.iter().zip(&n.sea.canons) {
                assert!(was[1].by != "hand" || was == is, "HandIsKept {s:?}");
                for (was, is) in was.iter().zip(is) {
                    let unseen = s.sea.hooked && was.by == "none" && is.vouched;
                    assert!(!unseen, "NoNameUnseen {s:?}");
                }
            }
            if name == "CreateTask" {
                let g = s.g.as_ref().unwrap();
                let needed = Plank::ALL.into_iter().filter(|p| p.needed(g));
                let tidied: Vec<_> = needed.filter(|p| s.sea.canon()[at(*p)].tidied).collect();
                assert_eq!(g.tidied, tidied, "ToldBeforeWork {s:?}");
            }
            edges.insert((mark(&s), name, mark(&n)));
            if seen.insert(mark(&n)) {
                queue.push_back(n);
            }
        }
    }
    assert_eq!((seen.len(), edges.len()), (TLC_STATES, TLC_EDGES));
}
