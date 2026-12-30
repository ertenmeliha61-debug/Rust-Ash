//! Arithmetic on durations, with the semantics of Elixir's `Duration` and `shift` functions.

use super::{Duration, iso8601};
use chrono::{DateTime, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Timelike, Utc};
use std::cmp::Ordering;
use std::fmt;

const MICROSECONDS_PER_SECOND: i128 = 1_000_000;
const MICROSECONDS_PER_DAY: i128 = 86_400 * MICROSECONDS_PER_SECOND;

impl Duration {
    /// A duration of a single unit: `year`, `month`, `week`, `day`, `hour`, `minute`, `second`,
    /// `millisecond` or `microsecond`. `None` for any other unit, and on overflow.
    pub fn of(amount: i64, unit: &str) -> Option<Self> {
        let mut duration = Duration::default();
        match unit {
            "year" => duration.year = amount,
            "month" => duration.month = amount,
            "week" => duration.week = amount,
            "day" => duration.day = amount,
            "hour" => duration.hour = amount,
            "minute" => duration.minute = amount,
            "second" => duration.second = amount,
            "millisecond" => duration.microsecond = (amount.checked_mul(1000)?, 3),
            "microsecond" => duration.microsecond = (amount, 6),
            _ => return None,
        }
        Some(duration)
    }
    fn zip(&self, other: &Self, f: impl Fn(i64, i64) -> Option<i64>) -> Option<Self> {
        Some(Duration {
            year: f(self.year, other.year)?,
            month: f(self.month, other.month)?,
            week: f(self.week, other.week)?,
            day: f(self.day, other.day)?,
            hour: f(self.hour, other.hour)?,
            minute: f(self.minute, other.minute)?,
            second: f(self.second, other.second)?,
            microsecond: (
                f(self.microsecond.0, other.microsecond.0)?,
                self.microsecond.1.max(other.microsecond.1),
            ),
        })
    }
    /// Adds unit by unit. `None` on overflow.
    pub fn add(&self, other: &Self) -> Option<Self> {
        self.zip(other, i64::checked_add)
    }
    /// Subtracts unit by unit. `None` on overflow.
    pub fn subtract(&self, other: &Self) -> Option<Self> {
        self.zip(other, i64::checked_sub)
    }
    /// Multiplies every unit. `None` on overflow.
    pub fn multiply(&self, factor: i64) -> Option<Self> {
        self.zip(&Duration::default(), |value, _| value.checked_mul(factor))
    }
    /// Negates every unit. `None` on overflow.
    pub fn negate(&self) -> Option<Self> {
        self.multiply(-1)
    }
    /// The years and months, in months.
    pub fn total_months(&self) -> i128 {
        i128::from(self.year) * 12 + i128::from(self.month)
    }
    /// The weeks and days, in days.
    pub fn total_days(&self) -> i128 {
        i128::from(self.week) * 7 + i128::from(self.day)
    }
    /// The hours, minutes, seconds and microseconds, in microseconds.
    pub fn time_microseconds(&self) -> i128 {
        let minutes = i128::from(self.hour) * 60 + i128::from(self.minute);
        let seconds = minutes * 60 + i128::from(self.second);
        seconds * MICROSECONDS_PER_SECOND + i128::from(self.microsecond.0)
    }
    /// Everything in microseconds, with months of 30 days and days of 24 hours. This is what
    /// durations are compared by, like PostgreSQL compares intervals.
    pub fn total_microseconds(&self) -> i128 {
        (self.total_months() * 30 + self.total_days()) * MICROSECONDS_PER_DAY
            + self.time_microseconds()
    }
    /// Compares the lengths, see [`Duration::total_microseconds`]. This differs from `Ord`, which
    /// compares unit by unit so that it is consistent with `==`.
    pub fn compare(&self, other: &Self) -> Ordering {
        self.total_microseconds().cmp(&other.total_microseconds())
    }
    /// Whether hours or smaller units are used.
    pub fn has_time(&self) -> bool {
        (self.hour, self.minute, self.second, self.microsecond.0) != (0, 0, 0, 0)
    }

    /// Whether days or larger units are used.
    pub fn has_date(&self) -> bool {
        (self.year, self.month, self.week, self.day) != (0, 0, 0, 0)
    }

    /// `Date.shift/2`: months first, clamped to the end of the month, then days. `None` when
    /// units smaller than days are used, or when the result is out of range.
    pub fn shift_date(&self, date: NaiveDate) -> Option<NaiveDate> {
        if self.has_time() {
            return None;
        }
        shift_months(date, self.total_months())?
            .checked_add_signed(TimeDelta::try_days(self.total_days().try_into().ok()?)?)
    }
    /// `NaiveDateTime.shift/2`
    pub fn shift_naive_datetime(&self, datetime: NaiveDateTime) -> Option<NaiveDateTime> {
        let shifted = shift_months(datetime.date(), self.total_months())?.and_time(datetime.time());
        let microseconds = self.total_days() * MICROSECONDS_PER_DAY + self.time_microseconds();
        shifted.checked_add_signed(time_delta(microseconds)?)
    }
    /// `DateTime.shift/2`
    pub fn shift_datetime(&self, datetime: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.shift_naive_datetime(datetime.naive_utc()).map(|naive| naive.and_utc())
    }
    /// `Time.shift/2`, which wraps around at midnight. `None` when days or larger units are used.
    pub fn shift_time(&self, time: NaiveTime) -> Option<NaiveTime> {
        if self.has_date() {
            return None;
        }
        let current = i128::from(time.num_seconds_from_midnight()) * MICROSECONDS_PER_SECOND
            + i128::from(time.nanosecond() / 1000);
        let shifted = (current + self.time_microseconds()).rem_euclid(MICROSECONDS_PER_DAY);
        let seconds = u32::try_from(shifted / MICROSECONDS_PER_SECOND).ok()?;
        let nanoseconds = u32::try_from(shifted % MICROSECONDS_PER_SECOND).ok()? * 1000;
        NaiveTime::from_num_seconds_from_midnight_opt(seconds, nanoseconds)
    }

    /// `Duration.from_iso8601/1`
    pub fn from_iso8601(input: &str) -> Option<Self> {
        iso8601::parse_duration(input)
    }
    /// `Duration.to_iso8601/1`
    pub fn to_iso8601(&self) -> String {
        iso8601::format_duration(self)
    }
}

/// Moves a date by months, clamped to the last day of the month.
fn shift_months(date: NaiveDate, months: i128) -> Option<NaiveDate> {
    let count = Months::new(u32::try_from(months.unsigned_abs()).ok()?);
    if months < 0 { date.checked_sub_months(count) } else { date.checked_add_months(count) }
}
fn time_delta(microseconds: i128) -> Option<TimeDelta> {
    let seconds = i64::try_from(microseconds.div_euclid(MICROSECONDS_PER_SECOND)).ok()?;
    let rest = u32::try_from(microseconds.rem_euclid(MICROSECONDS_PER_SECOND)).ok()?;
    TimeDelta::new(seconds, rest * 1000)
}

impl fmt::Debug for Duration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("%Duration{")?;
        let units = [
            ("year", self.year),
            ("month", self.month),
            ("week", self.week),
            ("day", self.day),
            ("hour", self.hour),
            ("minute", self.minute),
            ("second", self.second),
        ];
        let mut fields: Vec<String> = units
            .iter()
            .filter(|(_, value)| *value != 0)
            .map(|(unit, value)| format!("{unit}: {value}"))
            .collect();
        if self.microsecond != (0, 0) {
            let (value, precision) = self.microsecond;
            fields.push(format!("microsecond: {{{value}, {precision}}}"));
        }
        write!(f, "{}}}", fields.join(", "))
    }
}
impl fmt::Display for Duration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_iso8601())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(amount: i64, unit: &str) -> Duration {
        Duration::of(amount, unit).unwrap()
    }
    fn date(input: &str) -> NaiveDate {
        iso8601::parse_date(input).unwrap()
    }

    #[test]
    fn dates_are_clamped_to_the_end_of_the_month() {
        assert_eq!(of(1, "month").shift_date(date("2024-01-31")), Some(date("2024-02-29")));
        assert_eq!(of(-1, "month").shift_date(date("2023-03-31")), Some(date("2023-02-28")));
        assert_eq!(of(1, "year").shift_date(date("2024-02-29")), Some(date("2025-02-28")));
        let both = of(1, "month").add(&of(1, "day")).unwrap();
        assert_eq!(both.shift_date(date("2024-01-31")), Some(date("2024-03-01")));
        assert_eq!(of(1, "hour").shift_date(date("2024-01-31")), None);
        assert_eq!(of(i64::MAX, "year").shift_date(date("2024-01-31")), None);
    }

    #[test]
    fn datetimes_and_times() {
        let start = iso8601::parse_datetime("2024-01-31T23:59:59.5Z").unwrap();
        let shifted = of(1, "month").add(&of(1500, "millisecond")).unwrap().shift_datetime(start);
        assert_eq!(shifted, iso8601::parse_datetime("2024-03-01T00:00:01Z"));
        let time = NaiveTime::from_hms_opt(23, 30, 0).unwrap();
        assert_eq!(of(45, "minute").shift_time(time), NaiveTime::from_hms_opt(0, 15, 0));
        assert_eq!(of(-24, "hour").shift_time(time), Some(time));
        assert_eq!(of(1, "day").shift_time(time), None);
    }

    #[test]
    fn arithmetic_and_comparison() {
        let duration = of(1, "day").add(&of(-5, "hour")).unwrap();
        assert_eq!(duration.compare(&of(19, "hour")), Ordering::Equal);
        assert_ne!(duration, of(19, "hour"));
        assert_eq!(of(1, "month").compare(&of(30, "day")), Ordering::Equal);
        assert_eq!(of(1, "year").compare(&of(361, "day")), Ordering::Less);
        assert_eq!(duration.negate().unwrap().add(&duration), Some(Duration::default()));
        assert_eq!(of(2, "week").multiply(3), Some(of(6, "week")));
        assert_eq!(of(i64::MAX, "day").add(&of(1, "day")), None);
        assert_eq!(format!("{:?}", of(1, "microsecond")), "%Duration{microsecond: {1, 6}}");
        assert_eq!(of(90, "minute").to_string(), "PT90M");
    }

    #[test]
    fn units_are_compared_by_their_length() {
        let parse = |text: &str| Duration::from_iso8601(text).unwrap();
        for (left, right, expected) in [
            ("PT25H", "P1D", Ordering::Greater),
            ("PT90M", "PT1H", Ordering::Greater),
            ("PT60M", "PT1H", Ordering::Equal),
            ("P1W", "P7D", Ordering::Equal),
            ("P2Y", "P1Y", Ordering::Greater),
            ("P1Y6M", "P18M", Ordering::Equal),
            ("P1Y", "P18M", Ordering::Less),
            ("PT1.000000S", "PT1.000500S", Ordering::Less),
            ("PT-1H", "PT1H", Ordering::Less),
            ("P-1D", "PT-25H", Ordering::Greater),
            ("P-1M", "P1Y", Ordering::Less),
            ("PT0S", "P1D", Ordering::Less),
            ("PT0S", "P1M", Ordering::Less),
            ("PT0S", "PT0S", Ordering::Equal),
            // A month has 30 days here, and a year twelve such months
            ("P1M", "P30D", Ordering::Equal),
            ("P1M", "P31D", Ordering::Less),
            ("P1Y", "P360D", Ordering::Equal),
            ("P1Y", "P365D", Ordering::Less),
            ("P1M15D", "P2M", Ordering::Less),
        ] {
            assert_eq!(parse(left).compare(&parse(right)), expected, "{left} <=> {right}");
            assert_eq!(parse(right).compare(&parse(left)), expected.reverse());
        }
    }
}
