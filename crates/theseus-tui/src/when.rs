//! Times as the operator's clock shows them. The ledger, git and the logbook keep UTC, and so do
//! the logbook's days and the daily cap; only what is drawn is local.

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `HH:MM` of an ISO timestamp, or the text as it is.
pub fn clock(at: &str) -> String {
    shown(at, &Local, "%H:%M")
}

/// `YYYY-MM-DD` of an ISO timestamp, or the text as it is: a date alone has no zone.
pub fn day(at: &str) -> String {
    shown(at, &Local, "%Y-%m-%d")
}

/// `2026-12-25 11:02`, or the text as it is.
pub fn moment(at: &str) -> String {
    shown(at, &Local, "%Y-%m-%d %H:%M")
}

/// Today's date on the operator's clock, as [`day`] writes it.
pub fn today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

/// When a UTC day begins on the operator's clock: `09:00`, or `Dec 24 19:00` when that is on
/// another date. `None` where the two days are the same.
pub fn begins(utc_day: &str) -> Option<String> {
    begins_in(utc_day, &Local)
}

/// When today's UTC day began, as [`begins`] says it.
pub fn today_begins() -> Option<String> {
    begins(&Utc::now().format("%Y-%m-%d").to_string())
}

/// `Dec 19` for 2026-12-19.
pub fn label(day: &str) -> String {
    let month = day.get(5..7).and_then(|m| m.parse::<usize>().ok());
    let date = day.get(8..10).and_then(|d| d.parse::<u32>().ok());
    match (month.and_then(|m| MONTHS.get(m.wrapping_sub(1))), date) {
        (Some(m), Some(d)) => format!("{m} {d}"),
        _ => day.to_owned(),
    }
}

fn shown<Tz: TimeZone>(at: &str, zone: &Tz, format: &str) -> String {
    let Ok(t) = DateTime::parse_from_rfc3339(at) else {
        return at.to_owned();
    };
    let local: NaiveDateTime = t.with_timezone(zone).naive_local();
    local.format(format).to_string()
}

fn begins_in<Tz: TimeZone>(utc_day: &str, zone: &Tz) -> Option<String> {
    let day: NaiveDate = utc_day.parse().ok()?;
    let start = Utc.from_utc_datetime(&day.and_time(NaiveTime::MIN));
    let local = start.with_timezone(zone).naive_local();
    if local == start.naive_utc() {
        return None;
    }
    let time = local.format("%H:%M");
    Some(if local.date() == day {
        time.to_string()
    } else {
        format!("{} {time}", label(&local.date().to_string()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    #[test]
    fn utc_is_shown_on_the_local_clock() {
        let seoul = FixedOffset::east_opt(9 * 3600).unwrap();
        let ny = FixedOffset::west_opt(5 * 3600).unwrap();
        let at = "2026-12-24T23:30:00.000Z";
        assert_eq!(shown(at, &seoul, "%Y-%m-%d %H:%M"), "2026-12-25 08:30");
        assert_eq!(shown(at, &ny, "%H:%M"), "18:30");
        // git writes the author's zone, and a date alone has none
        assert_eq!(shown("2026-12-24T12:00:00+09:00", &Utc, "%H:%M"), "03:00");
        assert_eq!(shown("2026-12-24", &seoul, "%Y-%m-%d"), "2026-12-24");

        assert_eq!(begins_in("2026-12-25", &seoul).as_deref(), Some("09:00"));
        assert_eq!(
            begins_in("2026-12-25", &ny).as_deref(),
            Some("Dec 24 19:00")
        );
        assert_eq!(begins_in("2026-12-25", &Utc), None);
        assert_eq!(label("2026-01-04"), "Jan 4");
    }
}
