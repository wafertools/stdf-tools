//! Date and time fields. STDF stores them as seconds since midnight on 1 January 1970 "in the local time zone"
//! (STDF V4 p.8), so a date and time is converted without applying any time zone.

use crate::layout::{Field, Ty};

/// The fields that hold a date and time (U4). TEST_T is a duration, not a date.
pub fn is_time(f: &Field) -> bool {
    f.ty == Ty::U4 && f.array.is_none() && matches!(f.name, "SETUP_T" | "START_T" | "FINISH_T" | "MOD_TIM")
}

/// Seconds as `YYYY-MM-DD hh:mm:ss`.
pub fn show(t: u64) -> String {
    let days = (t / 86400) as i64;
    let rem = t % 86400;
    let (y, m, d) = crate::atdf::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// A date and time typed by a person, as seconds. Accepts `YYYY-MM-DD hh:mm[:ss]` (also with `T` between the date and
/// the time) and the ATDF form `h:mm:ss D-MMM-YYYY`. None if the text is not one of these.
pub fn parse(s: &str) -> Option<u64> {
    let s = s.trim();
    if let Some(t) = crate::atdf::parse_time(s) {
        return Some(t as u64);
    }
    let (d, t) = s.split_once([' ', 'T'])?;
    let mut dp = d.split('-');
    let (y, mo, day) = (dp.next()?.parse::<i64>().ok()?, dp.next()?.parse::<i64>().ok()?, dp.next()?.parse::<i64>().ok()?);
    let mut tp = t.trim().split(':');
    let h = tp.next()?.parse::<i64>().ok()?;
    let mi = tp.next()?.parse::<i64>().ok()?;
    let se = match tp.next() {
        Some(x) => x.parse::<i64>().ok()?,
        None => 0,
    };
    if dp.next().is_some() || tp.next().is_some() {
        return None;
    }
    seconds(y, mo, day, h, mi, se)
}

/// Seconds since 1 January 1970 for a date and time, if the date exists and the time fits an STDF U4. The one rule
/// for every date this crate reads, ATDF's included.
pub(crate) fn seconds(y: i64, mo: i64, day: i64, h: i64, mi: i64, se: i64) -> Option<u64> {
    if !(1970..=2106).contains(&y) || !(1..=12).contains(&mo) || !(0..24).contains(&h) || !(0..60).contains(&mi) || !(0..60).contains(&se) {
        return None;
    }
    // The day must exist in that month.
    let secs = crate::atdf::days_from_civil(y, mo, day) * 86400 + h * 3600 + mi * 60 + se;
    let back = crate::atdf::civil_from_days(secs / 86400);
    if back != (y, mo, day) || secs < 0 || secs > u32::MAX as i64 {
        return None;
    }
    Some(secs as u64)
}

pub const HINT: &str = "date and time such as 2020-01-31 08:30:00 (no time zone is applied: STDF stores the tester's local time), or seconds since 1 January 1970; 0 means missing";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_and_forms() {
        for t in [0u64, 1, 86399, 1_577_865_600, 1_700_000_100, 4_294_967_295] {
            assert_eq!(parse(&show(t)), Some(t), "{t}");
        }
        assert_eq!(show(1_577_865_600), "2020-01-01 08:00:00");
        assert_eq!(parse("2020-01-01T08:00"), Some(1_577_865_600));
        assert_eq!(parse("8:00:00 1-JAN-2020"), Some(1_577_865_600));
        for bad in ["2020-02-30 08:00:00", "2020-13-01 08:00:00", "2020-01-01 24:00:00", "1960-01-01 00:00:00", "2020-01-01", "x", "2107-01-01 00:00:00"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
