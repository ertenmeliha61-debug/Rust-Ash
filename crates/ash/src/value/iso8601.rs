//! ISO 8601 as Elixir's calendar modules read and write it.

use super::Duration;
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Utc};

/// Splits `count` ascii digits off the front.
fn digits(input: &str, count: usize) -> Option<(u32, &str)> {
    let (head, rest) = input.split_at_checked(count)?;
    if !head.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((head.parse().ok()?, rest))
}

/// Years have four digits. Later ones are written like `+10000`, which Elixir can not read, so that
/// everything that is written can be read.
fn date_prefix(input: &str) -> Option<(NaiveDate, &str)> {
    let (sign, input) = match input.as_bytes().first()? {
        b'-' => (-1, &input[1..]),
        b'+' => (1, &input[1..]),
        _ => (0, input),
    };
    let len = input.bytes().take_while(u8::is_ascii_digit).count();
    if len != 4 && (sign == 0 || !(5..=6).contains(&len)) {
        return None;
    }
    let (year, rest) = digits(input, len)?;
    let year = if sign < 0 { -(year as i32) } else { year as i32 };
    let (month, rest) = digits(rest.strip_prefix('-')?, 2)?;
    let (day, rest) = digits(rest.strip_prefix('-')?, 2)?;
    Some((NaiveDate::from_ymd_opt(year, month, day)?, rest))
}

fn time_prefix(input: &str) -> Option<(NaiveTime, &str)> {
    let (hour, rest) = digits(input, 2)?;
    let (minute, rest) = digits(rest.strip_prefix(':')?, 2)?;
    let (second, rest) = digits(rest.strip_prefix(':')?, 2)?;
    let (microsecond, _, rest) = fraction(rest)?;
    Some((NaiveTime::from_hms_micro_opt(hour, minute, second, microsecond)?, rest))
}

/// An optional fraction of a second, as microseconds and the number of digits (at most 6).
fn fraction(input: &str) -> Option<(u32, u8, &str)> {
    let Some(rest) = input.strip_prefix(['.', ',']) else {
        return Some((0, 0, input));
    };
    let len = rest.bytes().take_while(u8::is_ascii_digit).count();
    if len == 0 {
        return None;
    }
    let precision = len.min(6);
    let value: u32 = rest[..precision].parse().ok()?;
    Some((value * 10u32.pow(6 - precision as u32), precision as u8, &rest[len..]))
}

/// The offset in seconds; `None` in the inner option when there is no offset at all.
fn offset(input: &str) -> Option<Option<i64>> {
    let (sign, rest) = match input.as_bytes().first() {
        None => return Some(None),
        Some(b'Z') => return (input.len() == 1).then_some(Some(0)),
        Some(b'+') => (1, &input[1..]),
        Some(b'-') => (-1, &input[1..]),
        _ => return None,
    };
    let (hour, rest) = digits(rest, 2)?;
    let (minute, rest) = match rest {
        "" => (0, ""),
        rest => digits(rest.strip_prefix(':').unwrap_or(rest), 2)?,
    };
    let seconds = i64::from(hour * 3600 + minute * 60);
    // "-00:00" is not a valid offset.
    if !rest.is_empty() || hour > 23 || minute > 59 || (sign < 0 && seconds == 0) {
        return None;
    }
    Some(Some(sign * seconds))
}

fn naive_and_offset(input: &str) -> Option<(NaiveDateTime, Option<i64>)> {
    let (date, rest) = date_prefix(input)?;
    let (time, rest) = time_prefix(rest.strip_prefix(['T', ' '])?)?;
    Some((date.and_time(time), offset(rest)?))
}

/// `Date.from_iso8601/1`
pub fn parse_date(input: &str) -> Option<NaiveDate> {
    date_prefix(input).filter(|(_, rest)| rest.is_empty()).map(|(date, _)| date)
}
/// `Time.from_iso8601/1`. An offset is accepted and ignored.
pub fn parse_time(input: &str) -> Option<NaiveTime> {
    let (time, rest) = time_prefix(input.strip_prefix('T').unwrap_or(input))?;
    offset(rest).map(|_| time)
}
/// `NaiveDateTime.from_iso8601/1`. An offset is accepted and ignored.
pub fn parse_naive_datetime(input: &str) -> Option<NaiveDateTime> {
    naive_and_offset(input).map(|(naive, _)| naive)
}
/// `DateTime.from_iso8601/1`, converted to UTC. The offset is required.
pub fn parse_datetime(input: &str) -> Option<DateTime<Utc>> {
    let (naive, offset) = naive_and_offset(input)?;
    Some(naive.checked_sub_signed(TimeDelta::seconds(offset?))?.and_utc())
}

/// `Duration.from_iso8601/1`: `P1Y2M3W4DT5H6M7.8S`. The whole duration and every component can have
/// a sign.
pub fn parse_duration(input: &str) -> Option<Duration> {
    let (negative, rest) = match input.as_bytes().first()? {
        b'-' => (true, &input[1..]),
        b'+' => (false, &input[1..]),
        _ => (false, input),
    };
    let rest = rest.strip_prefix('P')?;
    let (date, time) = match rest.split_once('T') {
        Some((_, "")) => return None,
        Some((date, time)) => (date, time),
        None if rest.is_empty() => return None,
        None => (rest, ""),
    };
    let mut duration = Duration::default();
    components(date, "YMWD", &mut |unit, value, fraction| {
        if fraction.is_some() {
            return None;
        }
        match unit {
            'Y' => duration.year = value,
            'M' => duration.month = value,
            'W' => duration.week = value,
            _ => duration.day = value,
        }
        Some(())
    })?;
    components(time, "HMS", &mut |unit, value, fraction| {
        match (unit, fraction) {
            ('S', fraction) => {
                duration.second = value;
                duration.microsecond = fraction.unwrap_or_default();
            }
            (_, Some(_)) => return None,
            ('H', _) => duration.hour = value,
            _ => duration.minute = value,
        }
        Some(())
    })?;
    if negative { duration.negate() } else { Some(duration) }
}

type Component<'a> = &'a mut dyn FnMut(char, i64, Option<(i64, u8)>) -> Option<()>;

/// Reads `<number><unit>` pairs whose units appear in the order of `units`, at most once each.
fn components(mut input: &str, mut units: &str, set: Component<'_>) -> Option<()> {
    while !input.is_empty() {
        let (negative, rest) = match input.as_bytes()[0] {
            b'-' => (true, &input[1..]),
            b'+' => (false, &input[1..]),
            _ => (false, input),
        };
        let len = rest.bytes().take_while(u8::is_ascii_digit).count();
        let value: i64 = rest[..len].parse().ok()?;
        let sign = if negative { -1 } else { 1 };
        let has_fraction = rest[len..].starts_with(['.', ',']);
        let (microsecond, precision, rest) = fraction(&rest[len..])?;
        let unit = rest.chars().next()?;
        let position = units.find(unit)?;
        units = &units[position + 1..];
        set(
            unit,
            sign * value,
            has_fraction.then_some((sign * i64::from(microsecond), precision)),
        )?;
        input = &rest[unit.len_utf8()..];
    }
    Some(())
}

/// `Duration.to_iso8601/1`
pub fn format_duration(duration: &Duration) -> String {
    let mut out = String::from("P");
    let push = |out: &mut String, value: i64, unit: char| {
        if value != 0 {
            out.push_str(&value.to_string());
            out.push(unit);
        }
    };
    push(&mut out, duration.year, 'Y');
    push(&mut out, duration.month, 'M');
    push(&mut out, duration.week, 'W');
    push(&mut out, duration.day, 'D');
    let mut time = String::new();
    push(&mut time, duration.hour, 'H');
    push(&mut time, duration.minute, 'M');
    let (microsecond, precision) = duration.microsecond;
    // Microseconds are never left out, whatever their precision says.
    let precision = if microsecond % 1_000_000 != 0 && precision == 0 { 6 } else { precision };
    if precision == 0 {
        push(&mut time, duration.second + microsecond / 1_000_000, 'S');
    } else if duration.second != 0 || microsecond != 0 {
        let total = i128::from(duration.second) * 1_000_000 + i128::from(microsecond);
        let sign = if total < 0 { "-" } else { "" };
        let total = total.unsigned_abs();
        let fraction = format!("{:06}", total % 1_000_000);
        time.push_str(&format!(
            "{sign}{}.{}S",
            total / 1_000_000,
            &fraction[..usize::from(precision.min(6))]
        ));
    }
    if !time.is_empty() {
        out.push('T');
        out.push_str(&time);
    }
    if out.len() == 1 { "PT0S".into() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datetimes() {
        let utc = |s: &str| parse_datetime(s).map(|d| d.to_rfc3339());
        assert_eq!(utc("2015-01-23T23:50:07Z").unwrap(), "2015-01-23T23:50:07+00:00");
        assert_eq!(utc("2015-01-23 23:50:07.123+02:30").unwrap(), "2015-01-23T21:20:07.123+00:00");
        assert_eq!(utc("2015-01-23T23:50:07,123-0230").unwrap(), "2015-01-24T02:20:07.123+00:00");
        assert_eq!(utc("2015-01-23T23:50:07+02").unwrap(), "2015-01-23T21:50:07+00:00");
        for invalid in [
            "2015-01-23T23:50:07",
            "2015-01-23P23:50:07Z",
            "2015-01-23T23:50:61Z",
            "2015-01-32T23:50:07Z",
            "2015-01-23T23:50:07-00:00",
            "2015-01-23T23:50:07.Z",
            "2015-01-23T23:50:07+24:00",
        ] {
            assert_eq!(utc(invalid), None, "{invalid}");
        }
        assert!(parse_naive_datetime("2015-01-23 23:50:07.0Z").is_some());
        assert!(parse_naive_datetime("2015-01-23").is_none());
    }

    #[test]
    fn dates_and_times() {
        assert_eq!(parse_date("2015-01-23"), NaiveDate::from_ymd_opt(2015, 1, 23));
        assert_eq!(parse_date("2015-02-29"), None);
        assert_eq!(parse_date("2015-01-23T"), None);
        assert_eq!(parse_date("-0001-01-23"), NaiveDate::from_ymd_opt(-1, 1, 23));
        assert_eq!(parse_date("+12015-01-23"), NaiveDate::from_ymd_opt(12015, 1, 23));
        for invalid in ["12015-01-23", "+015-01-23", "+1234567-01-23", "é15-01-23", ""] {
            assert_eq!(parse_date(invalid), None, "{invalid}");
        }
        assert_eq!(parse_time("T23:50:07"), NaiveTime::from_hms_opt(23, 50, 7));
        assert_eq!(
            parse_time("23:50:07.1234567Z"),
            NaiveTime::from_hms_micro_opt(23, 50, 7, 123_456)
        );
        assert_eq!(parse_time("23:50"), None);
        assert_eq!(parse_time("24:00:00"), None);
    }

    #[test]
    fn durations() {
        let full = Duration {
            year: 3,
            month: 6,
            day: 4,
            hour: 12,
            minute: 30,
            second: 5,
            ..Default::default()
        };
        assert_eq!(parse_duration("P3Y6M4DT12H30M5S"), Some(full));
        assert_eq!(format_duration(&full), "P3Y6M4DT12H30M5S");
        let half = Duration { microsecond: (-500_000, 1), ..Default::default() };
        assert_eq!(parse_duration("PT-0.5S"), Some(half));
        assert_eq!(parse_duration("-PT0.5S"), Some(half));
        assert_eq!(format_duration(&half), "PT-0.5S");
        assert_eq!(parse_duration("-P1W"), Some(Duration { week: -1, ..Default::default() }));
        assert_eq!(format_duration(&Duration::default()), "PT0S");
        for invalid in ["", "P", "PT", "P1", "P1H", "PT1D", "P1D1Y", "P1Y1Y", "P1.5D", "1D"] {
            assert_eq!(parse_duration(invalid), None, "{invalid}");
        }
    }
}
