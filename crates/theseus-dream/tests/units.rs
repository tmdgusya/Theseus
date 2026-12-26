//! The pieces on their own: `dreaming.*` settings, `should_sleep` on a real clock, the scheduled
//! time across time zones, `/dream now` and `/dream off`, and the script shapes Abstract compares.

use chrono::{DateTime, Duration, FixedOffset, NaiveTime, Utc};
use theseus_dream::spec::{Action, Mode, Phase, Vars};
use theseus_dream::{Clock, DreamConfig, NotNow, Shape, next_alarm, should_sleep};

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

#[test]
fn defaults_are_the_documented_settings() {
    let c = DreamConfig::default();
    assert_eq!(c.time, NaiveTime::from_hms_opt(3, 0, 0).unwrap());
    assert_eq!(c.idle, std::time::Duration::from_secs(30 * 60));
    assert_eq!(c.executions, 20);
    assert_eq!(c.gap, std::time::Duration::from_secs(6 * 3600));
    assert_eq!(c.cap(), None, "nobody set a limit");
    let k = c.constants().unwrap();
    assert_eq!(
        (k.idle_t, k.pressure, k.gap, k.cap),
        (1800, 20, 21_600, None)
    );
}

#[test]
fn the_dreaming_table_overrides_defaults_and_refuses_what_breaks_the_spec() {
    let c = DreamConfig::from_toml(
        "[dreaming]\ntime = \"04:30\"\nidle_minutes = 45\nexecutions = 8\ngap_hours = 12\ndaily_budget = 1000\nbudget_share = 0.2\nenabled = false\n",
    )
    .unwrap();
    assert_eq!(c.time, NaiveTime::from_hms_opt(4, 30, 0).unwrap());
    assert_eq!(c.idle, std::time::Duration::from_secs(45 * 60));
    assert_eq!((c.executions, c.cap(), c.enabled), (8, Some(200), false));
    assert_eq!(c.gap, std::time::Duration::from_secs(12 * 3600));
    assert_eq!(DreamConfig::from_toml("").unwrap(), DreamConfig::default());
    // A limit in tokens is the user's: a budget, of which a tenth where they say no other share,
    // or a share, of the budget there was before when they wrote it.
    for (set, cap) in [
        ("daily_budget = 1000", Some(100)),
        ("budget_share = 0.2", Some(400_000)),
        ("idle_minutes = 45", None),
    ] {
        let c = DreamConfig::from_toml(&format!("[dreaming]\n{set}\n")).unwrap();
        assert_eq!((c.cap(), c.constants().unwrap().cap), (cap, cap), "{set}");
    }
    for bad in [
        "[dreaming]\ntime = \"3am\"",
        "[dreaming]\nbudget_share = 1.5",
        "[dreaming]\ndaily_budget = 5",
        "[dreaming]\ndaily_budget = 0",
        "[dreaming]\nbudget_share = 0.0",
        "[dreaming]\nexecutions = 0",
        "[dreaming]\nsleepy = true",
    ] {
        assert!(DreamConfig::from_toml(bad).is_err(), "{bad}");
    }
}

fn clock(now: DateTime<Utc>) -> Clock {
    let k = DreamConfig::default().constants().unwrap();
    Clock {
        constants: k,
        vars: Vars::init(&k),
        at: now,
        alarm_at: now + Duration::hours(12),
    }
}

#[test]
fn idle_with_enough_experience_puts_theseus_to_sleep_after_thirty_minutes() {
    let t = at("2026-12-19T12:00:00Z");
    let mut c = clock(t);
    c.vars.since = c.constants.gap;
    c.vars.pressure = c.constants.pressure;
    assert!(
        !should_sleep(&c, t + Duration::hours(2)),
        "the user is aboard"
    );
    c.apply(Action::UserLeave).unwrap();
    assert!(!should_sleep(&c, t + Duration::minutes(29)));
    assert!(should_sleep(&c, t + Duration::minutes(30)));
    c.vars.pressure = 1;
    assert!(
        !should_sleep(&c, t + Duration::hours(2)),
        "not enough experience, no alarm yet"
    );
    assert!(
        should_sleep(&c, t + Duration::hours(12)),
        "the scheduled time needs only some"
    );
    c.vars.pressure = 0;
    assert!(
        !should_sleep(&c, t + Duration::hours(13)),
        "nothing to digest"
    );
    // should_sleep only looks: the clock itself has not moved.
    assert_eq!(c.at, t);
}

#[test]
fn two_sleeps_are_at_least_the_gap_apart() {
    let t = at("2026-12-19T12:00:00Z");
    let mut c = clock(t);
    c.apply(Action::UserLeave).unwrap();
    c.vars.pressure = c.constants.pressure;
    c.vars.since = 0;
    assert!(!should_sleep(&c, t + Duration::hours(5)));
    assert!(should_sleep(&c, t + Duration::hours(6)));
}

#[test]
fn the_scheduled_time_is_local() {
    let three = NaiveTime::from_hms_opt(3, 0, 0).unwrap();
    let seoul = FixedOffset::east_opt(9 * 3600).unwrap();
    // 21:00 in Seoul: next 03:00 there is 18:00 UTC the same day.
    assert_eq!(
        next_alarm(at("2026-12-19T12:00:00Z"), three, &seoul),
        at("2026-12-19T18:00:00Z")
    );
    // Exactly at the alarm, the next one is a day later.
    assert_eq!(
        next_alarm(at("2026-12-19T18:00:00Z"), three, &seoul),
        at("2026-12-20T18:00:00Z")
    );
    assert_eq!(
        next_alarm(at("2026-12-19T02:00:00Z"), three, &Utc),
        at("2026-12-19T03:00:00Z")
    );
}

#[test]
fn the_alarm_fires_when_its_time_passes() {
    let t = at("2026-12-19T12:00:00Z");
    let mut c = clock(t);
    let due = c.alarm_at;
    c.advance(due - Duration::seconds(1), |x| x + Duration::days(1));
    assert!(!c.vars.alarm);
    c.advance(due, |x| x + Duration::days(1));
    assert!(c.vars.alarm);
    assert_eq!(c.alarm_at, due + Duration::days(1), "re-armed for tomorrow");
}

#[test]
fn dream_now_refuses_without_changing_anything() {
    let t = at("2026-12-19T12:00:00Z");
    let mut c = clock(t);
    assert_eq!(c.dream_now(), Err(NotNow::NothingToDigest));
    c.vars.pressure = 1;
    c.apply(Action::CrewStart).unwrap();
    let before = c.clone();
    assert_eq!(c.dream_now(), Err(NotNow::CrewSailing));
    assert_eq!(c, before);
    c.apply(Action::CrewEnd).unwrap();
    c.apply(Action::Off).unwrap();
    assert_eq!(c.dream_now(), Err(NotNow::Off));
    c.apply(Action::On).unwrap();
    c.dream_now().unwrap();
    assert!(
        should_sleep(&c, t),
        "after /dream now Theseus can sleep at once"
    );
    c.apply(Action::FallAsleep).unwrap();
    assert_eq!(c.dream_now(), Err(NotNow::Dreaming));
}

#[test]
fn dream_off_blocks_sleep_and_sends_a_dream_to_its_report() {
    let t = at("2026-12-19T12:00:00Z");
    let mut c = clock(t);
    c.vars.pressure = 3;
    c.dream_now().unwrap();
    c.apply(Action::FallAsleep).unwrap();
    assert_eq!(c.vars.phase, Some(Phase::Replay));
    c.apply(Action::Off).unwrap();
    c.apply(Action::DreamStep { cost: 0 }).unwrap();
    assert_eq!(
        c.vars.phase,
        Some(Phase::Report),
        "off: straight to the report"
    );
    c.apply(Action::Wake).unwrap();
    assert_eq!(c.vars.mode, Mode::Awake);
    c.apply(Action::Apply).unwrap();
    c.vars.pressure = c.constants.pressure;
    c.vars.since = c.constants.gap;
    assert!(!should_sleep(&c, t + Duration::days(1)), "off stays off");
    c.apply(Action::On).unwrap();
    assert!(should_sleep(&c, t + Duration::days(1)));
}

#[test]
fn with_enough_experience_a_crew_sails_only_while_the_user_is_aboard() {
    let t = at("2026-12-19T12:00:00Z");
    let mut c = clock(t);
    c.vars.pressure = c.constants.pressure;
    assert!(c.vars.user);
    c.apply(Action::CrewStart).unwrap();
    c.apply(Action::CrewEnd).unwrap();
    c.apply(Action::UserLeave).unwrap();
    assert!(c.apply(Action::CrewStart).is_err(), "sleep first");
    c.apply(Action::Off).unwrap();
    c.apply(Action::CrewStart).unwrap();
}

#[test]
fn shapes_ignore_names_literals_and_types_but_not_structure() {
    let a = Shape::of("const hits = await canon.search(\"reef\");\nawait log.write({ kind: \"note\", text: \"found \" + hits.length });\nreturn hits.length;").unwrap();
    let b = Shape::of("const found: string[] = await canon.search(\"tides\");\nawait log.write({ kind: \"event\", text: \"saw \" + found.length });\nreturn found.length;").unwrap();
    let c =
        Shape::of("for (const f of await fs.list(\"src\")) { await sh(`wc -l ${f}`); }").unwrap();
    assert_eq!(a.hash(), b.hash());
    assert!((a.similarity(&b) - 1.0).abs() < f64::EPSILON);
    assert_ne!(a.hash(), c.hash());
    assert!(a.similarity(&c) < 0.5);
    assert!(
        Shape::of("const = ;").is_none(),
        "unparsable scripts have no shape"
    );
}

#[test]
fn the_handle_crosses_threads() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<theseus_dream::KeeperHandle>();
}
