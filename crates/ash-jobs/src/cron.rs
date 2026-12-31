//! Times that come again and again, such as `*/10 * * * *`.

use ash::{AshError, Result, UtcDateTime};
use jiff::Timestamp;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::{Offset, TimeZone};
use std::fmt;

/// Times that come again and again.
///
/// ```
/// use ash_jobs::Cron;
///
/// let cron = Cron::parse("0 9 * * mon-fri")?;
/// assert_eq!(cron.describe().text("en"), "On weekdays at 09:00");
/// # Ok::<(), ash::AshError>(())
/// ```
///
/// | Field | Values |
/// | --- | --- |
/// | second | 0-59. Only when there are six fields, otherwise 0 |
/// | minute | 0-59 |
/// | hour | 0-23 |
/// | day of the month | 1-31, `L` for the last one |
/// | month | 1-12, `jan`-`dec` |
/// | day of the week | 0-7, `sun`-`sat`. Both 0 and 7 are Sunday |
///
/// Each of them is `*`, a value, a range `1-5`, or a list `1,15`. `*/10` and `8-18/2` are every tenth and every second
/// value. When both days are given, one of them is enough, as in other crons. `@hourly`, `@daily`, `@weekly`,
/// `@monthly` and `@yearly` work, too.
///
/// When the clocks change, a time that does not exist runs at the first moment after it, and a time that exists twice
/// only runs the first time. What runs in every hour of the day is not affected: it goes on at the same pace.
#[derive(Clone, PartialEq, Eq)]
pub struct Cron {
    text: String,
    pub(crate) seconds: u64,
    pub(crate) minutes: u64,
    pub(crate) hours: u64,
    pub(crate) days: u64,
    pub(crate) last_day: bool,
    pub(crate) months: u64,
    pub(crate) weekdays: u64,
    /// Whether a day has to match both fields. That is so when one of them begins with `*`.
    both_days: bool,
}
impl fmt::Debug for Cron {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Cron({})", self.text)
    }
}
impl fmt::Display for Cron {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

struct Field {
    name: &'static str,
    min: u8,
    max: u8,
    /// Names of the values, beginning with the lowest.
    names: &'static [&'static str],
}
const SECOND: Field = Field { name: "second", min: 0, max: 59, names: &[] };
const MINUTE: Field = Field { name: "minute", min: 0, max: 59, names: &[] };
const HOUR: Field = Field { name: "hour", min: 0, max: 23, names: &[] };
const DAY: Field = Field { name: "day of the month", min: 1, max: 31, names: &[] };
const MONTH: Field = Field {
    name: "month",
    min: 1,
    max: 12,
    names: &["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"],
};
const WEEKDAY: Field = Field {
    name: "day of the week",
    min: 0,
    max: 7,
    names: &["sun", "mon", "tue", "wed", "thu", "fri", "sat"],
};
/// All hours of a day.
pub(crate) const ALL_HOURS: u64 = (1 << 24) - 1;
/// The 29th of February can be eight years away.
const MAX_DAYS: usize = 9 * 366;

impl Field {
    fn error(&self, part: &str, problem: &str) -> AshError {
        AshError::framework(format!("`{part}` is not a valid {}: {problem}", self.name))
    }
    /// The values as bits.
    fn parse(&self, text: &str) -> Result<u64> {
        text.split(',').try_fold(0, |bits, part| Ok(bits | self.part(part)?))
    }
    fn part(&self, part: &str) -> Result<u64> {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => {
                let step = step.parse::<u8>().ok().filter(|step| *step > 0);
                (range, Some(step.ok_or_else(|| self.error(part, "expected a number after `/`"))?))
            }
            None => (part, None),
        };
        let (first, last) = match range.split_once('-') {
            _ if range == "*" => (self.min, self.max),
            Some((first, last)) => (self.value(part, first)?, self.value(part, last)?),
            None => {
                let value = self.value(part, range)?;
                (value, if step.is_some() { self.max } else { value })
            }
        };
        if first > last {
            return Err(self.error(part, "the first value of a range has to be the lower one"));
        }
        Ok((first..=last)
            .step_by(step.unwrap_or(1).into())
            .fold(0, |bits, value| bits | 1 << value))
    }
    fn value(&self, part: &str, text: &str) -> Result<u8> {
        let name = self.names.iter().position(|name| name.eq_ignore_ascii_case(text));
        let value = match name {
            Some(index) => u8::try_from(index).ok().map(|index| index + self.min),
            None => text.parse().ok(),
        };
        let expected = || format!("expected a value from {} to {}", self.min, self.max);
        value
            .filter(|value| (self.min..=self.max).contains(value))
            .ok_or_else(|| self.error(part, &expected()))
    }
}

impl Cron {
    pub fn parse(text: &str) -> Result<Cron> {
        let text = text.trim();
        let long = match text {
            "@hourly" => "0 * * * *",
            "@daily" | "@midnight" => "0 0 * * *",
            "@weekly" => "0 0 * * 0",
            "@monthly" => "0 0 1 * *",
            "@yearly" | "@annually" => "0 0 1 1 *",
            text => text,
        };
        let fields: Vec<&str> = long.split_whitespace().collect();
        let (second, [minute, hour, day, month, weekday]) = match fields[..] {
            [minute, hour, day, month, weekday] => ("0", [minute, hour, day, month, weekday]),
            [second, minute, hour, day, month, weekday] => {
                (second, [minute, hour, day, month, weekday])
            }
            _ => {
                return Err(AshError::framework(format!(
                    "`{text}` is not a valid cron: expected `minute hour day month weekday`, \
                     as in `0 3 1 * *`"
                )));
            }
        };
        let (last, days): (Vec<&str>, Vec<&str>) =
            day.split(',').partition(|part| part.eq_ignore_ascii_case("l"));
        let weekdays = WEEKDAY.parse(weekday)?;
        let cron = Cron {
            text: text.to_owned(),
            seconds: SECOND.parse(second)?,
            minutes: MINUTE.parse(minute)?,
            hours: HOUR.parse(hour)?,
            days: if days.is_empty() { 0 } else { DAY.parse(&days.join(","))? },
            last_day: !last.is_empty(),
            months: MONTH.parse(month)?,
            // Sunday has two numbers.
            weekdays: (weekdays | weekdays >> 7) & 0x7f,
            both_days: day.starts_with('*') || weekday.starts_with('*'),
        };
        let any_day = Date::constant(2024, 1, 1).to_datetime(Time::midnight());
        if cron.next_civil(any_day).is_none() {
            return Err(AshError::framework(format!("there is no day that `{text}` is about")));
        }
        Ok(cron)
    }
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The first time after `after`.
    pub fn next(&self, after: UtcDateTime, timezone: &TimeZone) -> Option<UtcDateTime> {
        let next =
            self.next_timestamp(Timestamp::from_second(after.as_second()).ok()?, timezone)?;
        UtcDateTime::from_unix(next.as_second(), 0)
    }
    /// The last time after `after`, and until `until`.
    pub(crate) fn last(
        &self,
        after: UtcDateTime,
        until: UtcDateTime,
        timezone: &TimeZone,
    ) -> Option<UtcDateTime> {
        let next = |time: &UtcDateTime| self.next(*time, timezone).filter(|time| *time <= until);
        std::iter::successors(next(&after), next).last()
    }

    /// Between two changes of the clocks, the difference to UTC stays the same. So this looks for a time in one such
    /// period after the other.
    fn next_timestamp(&self, after: Timestamp, timezone: &TimeZone) -> Option<Timestamp> {
        let every_hour = self.hours == ALL_HOURS;
        let mut start = Timestamp::from_second(after.as_second() + 1).ok()?;
        loop {
            let offset = timezone.to_offset(start);
            let mut from = offset.to_datetime(start);
            if !every_hour && let Some(repeated_until) = clock_before_change(start, timezone) {
                from = from.max(repeated_until);
            }
            let found = self.next_civil(from)?;
            let at = offset.to_timestamp(found).ok()?;
            let change = timezone.following(start).next().map(|change| change.timestamp());
            let Some(change) = change.filter(|change| at >= *change) else { return Some(at) };
            let is_skipped = found < timezone.to_datetime(change);
            if is_skipped && !every_hour {
                return Some(change);
            }
            start = change;
        }
    }
    fn next_civil(&self, from: DateTime) -> Option<DateTime> {
        let (mut date, mut earliest) = (from.date(), from.time());
        for _ in 0..MAX_DAYS {
            if !has(self.months, date.month()) {
                date = date.last_of_month();
            } else if self.is_on(date)
                && let Some(time) = self.next_time(earliest)
            {
                return Some(date.to_datetime(time));
            }
            date = date.tomorrow().ok()?;
            earliest = Time::midnight();
        }
        None
    }
    fn is_on(&self, date: Date) -> bool {
        let is_last = self.last_day && date.day() == date.days_in_month();
        let day = has(self.days, date.day()) || is_last;
        let weekday = has(self.weekdays, date.weekday().to_sunday_zero_offset());
        if self.both_days { day && weekday } else { day || weekday }
    }
    fn next_time(&self, from: Time) -> Option<Time> {
        let first = |bits: u64| next_value(bits, 0);
        let (hour, minute, second) = (from.hour(), from.minute(), from.second());
        if has(self.hours, hour) {
            if has(self.minutes, minute)
                && let Some(second) = next_value(self.seconds, second)
            {
                return Time::new(hour, minute, second, 0).ok();
            }
            if let Some(minute) = next_value(self.minutes, minute + 1) {
                return Time::new(hour, minute, first(self.seconds)?, 0).ok();
            }
        }
        let hour = next_value(self.hours, hour + 1)?;
        Time::new(hour, first(self.minutes)?, first(self.seconds)?, 0).ok()
    }
    /// Whether the timezone matters. For `*/5 * * * *`, it is the same everywhere.
    pub(crate) fn needs_timezone(&self) -> bool {
        let every_month = self.months.count_ones() == 12;
        let every_day = self.every_day_of_month() && self.every_weekday();
        self.hours != ALL_HOURS || !every_day || !every_month
    }
    pub(crate) fn every_day_of_month(&self) -> bool {
        self.days == u64::from(u32::MAX) - 1
    }
    pub(crate) fn every_weekday(&self) -> bool {
        self.weekdays == 0x7f
    }
}
/// What the clock would have shown at the last change before a time, if it had not been changed.
fn clock_before_change(time: Timestamp, timezone: &TimeZone) -> Option<DateTime> {
    let just_after = Timestamp::from_second(time.as_second() + 1).ok()?;
    let change = timezone.preceding(just_after).next()?.timestamp();
    let before = Timestamp::from_second(change.as_second() - 1).ok()?;
    let offset: Offset = timezone.to_offset(before);
    Some(offset.to_datetime(change))
}
fn has(bits: u64, value: i8) -> bool {
    u32::try_from(value).is_ok_and(|value| bits >> value & 1 == 1)
}
/// The lowest value that is not below `from`.
fn next_value(bits: u64, from: i8) -> Option<i8> {
    let rest = bits >> from;
    (rest != 0).then(|| from + i8::try_from(rest.trailing_zeros()).unwrap_or(0))
}
pub(crate) fn values(bits: u64) -> impl Iterator<Item = u32> + Clone {
    (0..64).filter(move |value| bits >> value & 1 == 1)
}
/// Sunday is 0.
pub(crate) const WORKDAYS: u64 = 0b011_1110;
pub(crate) const WEEKEND: u64 = 0b100_0001;

/// Finds a timezone by its name, such as `Asia/Seoul`.
pub(crate) fn timezone(name: &str) -> Result<TimeZone> {
    TimeZone::get(name).map_err(|_| {
        let message = format!("there is no timezone `{name}`, use a name such as `Asia/Seoul`");
        AshError::framework(message)
    })
}
