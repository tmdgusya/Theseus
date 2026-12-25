//! Model-based test of `theseus_dream::spec` against `spec/Dreaming.tla`.
//!
//! 1. Exhaustive: with Dreaming.cfg's constants and the spec's unit actions, the transcription's
//!    reachable state graph is TLC's, state for state and labelled edge for edge (digests of
//!    TLC's `-dump dot,actionlabels` output, canonicalised the same way), with every invariant and
//!    action property checked on every state and edge.
//! 2. Random: seeded walks through the keeper's `Clock` in real units (seconds, tokens), with the
//!    refinement's parameters and the extensions, check every property after every step.
//! 3. Liveness: bounded schedules, random then weakly fair (round robin over the spec's `WF`
//!    actions), must digest full pressure and apply what a dream staged.
//! 4. Mutants: the spec's seeded bugs, each caught by its property.

use std::collections::{BTreeSet, HashSet, VecDeque};

use chrono::{DateTime, Duration, TimeZone, Utc};
use theseus_dream::spec::{
    Action, Constants, Mode, Phase, Vars, called_dream_runs_on, dream_within_budget,
    no_swap_while_sailing, sailing_means_awake, sleeps_first, type_ok, waiting_calls_the_dream,
    wake_only_after_report,
};
use theseus_dream::{Clock, should_sleep};
use theseus_ledger::content_hash;

/// Dreaming.cfg.
const TLC: Constants = Constants {
    idle_t: 2,
    pressure: 2,
    gap: 1,
    cap: 3,
};
const MAX_ARRIVALS: u32 = 2;

/// What `tlc2.TLC -dump dot,actionlabels` reports for Dreaming.cfg: 2944 distinct states, 9821
/// distinct labelled edges (TLC writes a Tick twice when both of its disjuncts hold), depth 34.
const TLC_STATES: usize = 2944;
const TLC_EDGES: usize = 9821;
const TLC_DEPTH: usize = 34;
const TLC_STATE_DIGEST: &str = "8a365a9504e46c4bdd190c91df118d35b91e37607e0545e9fb5a971ccd50869d";
const TLC_EDGE_DIGEST: &str = "0056796898340c124ee3086ef84213ac8e16b7de412d1e27abee42878f8f31ed";

type Next = dyn Fn(&Vars, &Constants, Action) -> Option<Vars>;

fn spec_next(v: &Vars, k: &Constants, a: Action) -> Option<Vars> {
    v.next(k, a)
}

#[derive(Debug, PartialEq, Eq)]
struct Violation {
    property: &'static str,
    state: String,
}

/// SplitMix64: a seeded, dependency-free source of choices.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }
}

fn tla_bool(b: bool) -> &'static str {
    if b { "TRUE" } else { "FALSE" }
}

/// A state as TLC prints it, in a fixed variable order.
fn tla(v: &Vars, arrivals: u32) -> String {
    format!(
        "mode={} user={} crew={} idle={} pressure={} alarm={} since={} phase={} spent={} staged={} plank={} waits={} kept={} arrivals={arrivals}",
        match v.mode {
            Mode::Awake => "awake",
            Mode::Dreaming => "dreaming",
        },
        tla_bool(v.user),
        tla_bool(v.crew),
        v.idle,
        v.pressure,
        tla_bool(v.alarm),
        v.since,
        v.phase.map_or("none", Phase::as_str),
        v.spent,
        tla_bool(v.staged),
        u8::from(v.plank),
        tla_bool(v.waits),
        tla_bool(v.kept),
    )
}

/// The invariants, then the action properties of the step `before → after`.
fn check_step(k: &Constants, before: Option<&Vars>, after: &Vars) -> Result<(), Violation> {
    let fail = |property| {
        Err(Violation {
            property,
            state: tla(after, 0),
        })
    };
    if !sailing_means_awake(after) {
        return fail("SailingMeansAwake");
    }
    if !dream_within_budget(after, k) {
        return fail("DreamWithinBudget");
    }
    if !type_ok(after, k) {
        return fail("TypeOK");
    }
    if !waiting_calls_the_dream(after, k) {
        return fail("WaitingCallsTheDream");
    }
    if let Some(before) = before {
        if !sleeps_first(before, after, k) {
            return fail("SleepsFirst");
        }
        if !called_dream_runs_on(before, after) {
            return fail("CalledDreamRunsOn");
        }
        if !no_swap_while_sailing(before, after) {
            return fail("NoSwapWhileSailing");
        }
        if !wake_only_after_report(before, after) {
            return fail("WakeOnlyAfterReport");
        }
    }
    Ok(())
}

/// The spec's actions with their unit parameters.
const SPEC_ACTIONS: [Action; 13] = [
    Action::UserArrive,
    Action::UserLeave,
    Action::CrewStart,
    Action::Pick,
    Action::TakeBack,
    Action::KeeperFails,
    Action::CrewEnd,
    Action::Tick { elapsed: 1 },
    Action::Alarm,
    Action::FallAsleep,
    Action::DreamStep { cost: 1 },
    Action::Wake,
    Action::Apply,
];

struct Graph {
    states: BTreeSet<String>,
    edges: BTreeSet<String>,
    depth: usize,
}

/// Breadth-first over everything reachable from `Init` under `next` with TLC's constants,
/// checking every property on the way.
fn explore(next: &Next) -> Result<Graph, Violation> {
    let k = TLC;
    let init = (Vars::init(&k), 0u32);
    check_step(&k, None, &init.0)?;
    let mut seen: HashSet<(Vars, u32)> = HashSet::from([init.clone()]);
    let mut states = BTreeSet::from([tla(&init.0, 0)]);
    let mut edges = BTreeSet::new();
    let mut queue = VecDeque::from([(init, 1usize)]);
    let mut depth = 0;
    while let Some(((v, arrivals), d)) = queue.pop_front() {
        depth = depth.max(d);
        for a in SPEC_ACTIONS {
            if a == Action::UserArrive && arrivals >= MAX_ARRIVALS {
                continue;
            }
            let Some(n) = next(&v, &k, a) else { continue };
            check_step(&k, Some(&v), &n)?;
            let arrived = arrivals + u32::from(a == Action::UserArrive);
            edges.insert(format!(
                "{} -{}-> {}",
                tla(&v, arrivals),
                a.name(),
                tla(&n, arrived)
            ));
            states.insert(tla(&n, arrived));
            if seen.insert((n.clone(), arrived)) {
                queue.push_back(((n, arrived), d + 1));
            }
        }
    }
    Ok(Graph {
        states,
        edges,
        depth,
    })
}

fn digest(lines: &BTreeSet<String>) -> String {
    let mut text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    if text.is_empty() {
        text.push('\n');
    }
    content_hash(text.as_bytes())
}

#[test]
fn the_transcription_reaches_exactly_the_state_graph_tlc_reaches() {
    let graph = explore(&spec_next).expect("every property holds on every reachable state");
    assert_eq!(graph.states.len(), TLC_STATES);
    assert_eq!(graph.edges.len(), TLC_EDGES);
    assert_eq!(graph.depth, TLC_DEPTH);
    assert_eq!(digest(&graph.states), TLC_STATE_DIGEST);
    assert_eq!(digest(&graph.edges), TLC_EDGE_DIGEST);
}

/// How a schedule fills in the refinement's parameters.
#[derive(Clone, Copy)]
struct Profile {
    k: Constants,
    /// The spec's unit steps, or real units with random parameters and the extensions.
    unit: bool,
}

const REAL: Constants = Constants {
    idle_t: 30 * 60,
    pressure: 20,
    gap: 6 * 3600,
    cap: 400,
};

fn concrete(p: &Profile, rng: &mut Rng, v: &Vars, a: Action, valid: bool) -> Action {
    match a {
        Action::Tick { .. } if !p.unit => Action::Tick {
            elapsed: 1 + rng.below(3 * 3600),
        },
        Action::DreamStep { .. } if !p.unit => {
            let left = p.k.cap.saturating_sub(v.spent);
            // Outside a valid schedule, sometimes a cost the budget cannot cover: it must be refused.
            let cost = if valid {
                1 + rng.below(left.max(1))
            } else {
                rng.below(left + 3)
            };
            Action::DreamStep { cost }
        }
        Action::Experience { .. } => Action::Experience {
            finished: rng.below(25) as u32,
        },
        a => a,
    }
}

const EXTENSIONS: [Action; 3] = [Action::Experience { finished: 1 }, Action::Off, Action::On];

/// The spec's weakly fair actions: `WF_vars` in `Spec`.
const FAIR: [Action; 8] = [
    Action::CrewStart,
    Action::UserLeave,
    Action::CrewEnd,
    Action::Tick { elapsed: 1 },
    Action::FallAsleep,
    Action::DreamStep { cost: 1 },
    Action::Wake,
    Action::Apply,
];

/// `P ~> Q` on a finite behavior: every `P` state is followed, at once or later, by a `Q` state.
fn leads_to(trace: &[Vars], p: impl Fn(&Vars) -> bool, q: impl Fn(&Vars) -> bool) -> bool {
    let mut waiting = false;
    for v in trace {
        waiting |= p(v);
        if q(v) {
            waiting = false;
        }
    }
    !waiting
}

/// One bounded schedule: `prefix` random steps (any enabled action, `UserArrive` at most
/// `MaxArrivals` times), then the fair actions in round robin until none is enabled or `bound`
/// steps pass. Every step is checked; then the two liveness properties on the whole behavior.
/// Returns the number of steps taken.
fn fair_schedule(
    next: &Next,
    p: &Profile,
    rng: &mut Rng,
    prefix: usize,
    bound: usize,
) -> Result<usize, Violation> {
    let k = p.k;
    let mut v = Vars::init(&k);
    let mut trace = vec![v.clone()];
    let mut arrivals = 0;
    let mut pool: Vec<Action> = SPEC_ACTIONS.to_vec();
    if !p.unit {
        pool.extend(EXTENSIONS);
    }
    for _ in 0..prefix {
        let template = pool[rng.below(pool.len() as u64) as usize];
        if template == Action::UserArrive && arrivals >= MAX_ARRIVALS {
            continue;
        }
        let a = concrete(p, rng, &v, template, false);
        if let Some(n) = next(&v, &k, a) {
            check_step(&k, Some(&v), &n)?;
            arrivals += u32::from(a == Action::UserArrive);
            v = n;
            trace.push(v.clone());
        }
    }
    // The liveness properties speak of a dreaming Theseus; /dream off is the sovereign's to lift.
    if let Some(n) = next(&v, &k, Action::On) {
        v = n;
        trace.push(v.clone());
    }
    let mut turn = 0;
    for _ in 0..bound {
        let mut moved = false;
        for i in 0..FAIR.len() {
            let a = concrete(p, rng, &v, FAIR[(turn + i) % FAIR.len()], true);
            // Fair only for the work that waits: `WF_vars(waits /\ CrewStart)`.
            if a == Action::CrewStart && !v.waits {
                continue;
            }
            if let Some(n) = next(&v, &k, a) {
                check_step(&k, Some(&v), &n)?;
                v = n;
                trace.push(v.clone());
                turn = (turn + i + 1) % FAIR.len();
                moved = true;
                break;
            }
        }
        if !moved {
            break;
        }
    }
    let fail = |property| {
        Err(Violation {
            property,
            state: tla(trace.last().expect("a behavior has a state"), arrivals),
        })
    };
    if !leads_to(
        &trace,
        |v| v.pressure == k.pressure && v.kept,
        |v| v.pressure == 0 || !v.kept,
    ) {
        return fail("PressureIsDigested");
    }
    if !leads_to(&trace, |v| v.staged && v.kept, |v| !v.staged || !v.kept) {
        return fail("StagedIsApplied");
    }
    if !leads_to(&trace, |v| v.waits, |v| !v.waits) {
        return fail("PickedWorkSails");
    }
    Ok(trace.len() - 1)
}

/// Every property, exhaustively where the state space is finite and over fair schedules for
/// liveness. Returns the steps the schedules took.
fn check(next: &Next) -> Result<usize, Violation> {
    explore(next)?;
    let mut rng = Rng(0xD8EA_A5ED);
    let tlc = Profile { k: TLC, unit: true };
    let mut steps = 0;
    for _ in 0..400 {
        steps += fair_schedule(next, &tlc, &mut rng, 40, 400)?;
    }
    Ok(steps)
}

#[test]
fn bounded_fair_schedules_digest_pressure_and_apply_what_was_staged() {
    let steps = check(&spec_next).expect("the spec holds");
    let mut rng = Rng(0x5EED_D2EA);
    let real = Profile {
        k: REAL,
        unit: false,
    };
    let mut real_steps = 0;
    for _ in 0..400 {
        real_steps +=
            fair_schedule(&spec_next, &real, &mut rng, 120, 2_000).expect("the refinement holds");
    }
    eprintln!(
        "fair schedules: {steps} steps at Dreaming.cfg's constants, {real_steps} in real units"
    );
    assert!(steps + real_steps >= 10_000, "{steps} + {real_steps} steps");
}

/// The keeper's own path: `Clock::advance` over random stretches of time, random actions with
/// random parameters (some the spec must refuse), `/dream now`, and `should_sleep` agreeing with
/// what `FallAsleep` then does.
#[test]
fn the_clock_keeps_every_property_over_ten_thousand_random_steps() {
    let k = REAL;
    let t0: DateTime<Utc> = Utc.with_ymd_and_hms(2026, 12, 19, 12, 0, 0).unwrap();
    let rearm = |t: DateTime<Utc>| t + Duration::days(1);
    let mut rng = Rng(0xC10C);
    let mut pool: Vec<Action> = SPEC_ACTIONS.to_vec();
    pool.extend(EXTENSIONS);
    let profile = Profile { k, unit: false };
    let mut steps = 0;
    let mut slept = 0;
    for _ in 0..10 {
        let mut clock = Clock {
            constants: k,
            vars: Vars::init(&k),
            at: t0,
            alarm_at: t0 + Duration::hours(15),
        };
        let mut now = t0;
        for _ in 0..1_200 {
            let before = clock.vars.clone();
            match rng.below(10) {
                0..=2 => {
                    now += Duration::seconds(rng.below(4 * 3600) as i64);
                    let predicted = should_sleep(&clock, now);
                    clock.advance(now, rearm);
                    assert_eq!(predicted, clock.vars.can_sleep(&k), "should_sleep at {now}");
                    if predicted {
                        clock
                            .apply(Action::FallAsleep)
                            .expect("CanSleep enables FallAsleep");
                        slept += 1;
                    }
                }
                3 => {
                    let _ = clock.dream_now();
                }
                _ => {
                    let template = pool[rng.below(pool.len() as u64) as usize];
                    let a = concrete(&profile, &mut rng, &clock.vars, template, false);
                    let enabled = clock.vars.next(&k, a).is_some();
                    assert_eq!(clock.apply(a).is_ok(), enabled);
                    if !enabled {
                        assert_eq!(clock.vars, before, "a refused action changes nothing");
                    }
                }
            }
            check_step(&k, Some(&before), &clock.vars)
                .unwrap_or_else(|v| panic!("{} broken in {}", v.property, v.state));
            steps += 1;
        }
    }
    assert!(steps >= 10_000);
    assert!(
        slept > 0,
        "the walks never fell asleep, so they tested little"
    );
}

// ── mutants: the spec's six seeded bugs ────────────────────────────────────────────────────────

fn ashore(v: &Vars) -> Vars {
    Vars {
        user: false,
        crew: false,
        ..v.clone()
    }
}

/// Falls asleep with the user or a Crew aboard.
fn sleeps_while_sailing(v: &Vars, k: &Constants, a: Action) -> Option<Vars> {
    if a == Action::FallAsleep {
        return ashore(v).next(k, a).map(|n| Vars {
            user: v.user,
            crew: v.crew,
            ..n
        });
    }
    v.next(k, a)
}

/// Keeps stepping after the budget is gone.
fn ignores_the_budget(v: &Vars, k: &Constants, a: Action) -> Option<Vars> {
    if matches!(a, Action::DreamStep { .. }) {
        let loose = Constants {
            cap: k.cap + 5,
            ..*k
        };
        return v.next(&loose, a);
    }
    v.next(k, a)
}

/// Swaps planks with someone aboard.
fn swaps_while_sailing(v: &Vars, k: &Constants, a: Action) -> Option<Vars> {
    if a == Action::Apply {
        return ashore(v).next(k, a).map(|n| Vars {
            user: v.user,
            crew: v.crew,
            ..n
        });
    }
    v.next(k, a)
}

/// Wakes from any phase, skipping the report.
fn wakes_without_a_report(v: &Vars, k: &Constants, a: Action) -> Option<Vars> {
    if a == Action::Wake && v.mode == Mode::Dreaming {
        let at_report = Vars {
            phase: Some(Phase::Report),
            ..v.clone()
        };
        return at_report.next(k, a);
    }
    v.next(k, a)
}

/// Wakes without clearing the experience it digested. (With picked work waiting, that breaks
/// `WaitingCallsTheDream` first.)
fn forgets_to_digest(v: &Vars, k: &Constants, a: Action) -> Option<Vars> {
    let n = v.next(k, a)?;
    if a == Action::Wake && !v.waits {
        return Some(Vars {
            pressure: v.pressure,
            ..n
        });
    }
    Some(n)
}

/// Never applies what a dream staged.
fn never_applies(v: &Vars, k: &Constants, a: Action) -> Option<Vars> {
    if a == Action::Apply {
        return None;
    }
    v.next(k, a)
}

/// What the user says while their work waits calls the dream off.
fn a_word_calls_it_off(v: &Vars, k: &Constants, a: Action) -> Option<Vars> {
    if a == Action::UserArrive && v.waits {
        let n = Vars {
            waits: false,
            ..v.clone()
        };
        return n.next(k, a).map(|n| Vars { waits: true, ..n });
    }
    v.next(k, a)
}

/// Picked work sails although a sleep is due.
fn sails_past_the_sleep(v: &Vars, k: &Constants, a: Action) -> Option<Vars> {
    if a == Action::CrewStart && v.waits {
        return Vars {
            pressure: 0,
            ..v.clone()
        }
        .next(k, a)
        .map(|n| Vars {
            pressure: v.pressure,
            ..n
        });
    }
    v.next(k, a)
}

/// Keeps the port shut when nobody is left to dream.
fn waits_for_a_dead_keeper(v: &Vars, k: &Constants, a: Action) -> Option<Vars> {
    if a == Action::CrewStart && v.pressure == k.pressure && !v.off {
        return None;
    }
    v.next(k, a)
}

#[test]
fn each_seeded_bug_is_caught_by_its_property() {
    let mutants: [(&str, &Next); 9] = [
        ("WaitingCallsTheDream", &a_word_calls_it_off),
        ("SleepsFirst", &sails_past_the_sleep),
        ("PickedWorkSails", &waits_for_a_dead_keeper),
        ("SailingMeansAwake", &sleeps_while_sailing),
        ("DreamWithinBudget", &ignores_the_budget),
        ("NoSwapWhileSailing", &swaps_while_sailing),
        ("WakeOnlyAfterReport", &wakes_without_a_report),
        ("PressureIsDigested", &forgets_to_digest),
        ("StagedIsApplied", &never_applies),
    ];
    for (property, mutant) in mutants {
        let caught = check(mutant).expect_err(property);
        assert_eq!(caught.property, property, "caught in {}", caught.state);
    }
}
