//! Datetimes in UTC, and what `ash` needs of dates, times and timezones besides the crate `jiff`.

use super::iso8601;
use crate::AshError;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::{AmbiguousOffset, Offset, TimeZone};
use jiff::{SignedDuration, Span, Timestamp, ZonedDateTime};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::ops::{Add, Sub};
use std::str::FromStr;

const EPOCH: DateTime = DateTime::constant(1970, 1, 1, 0, 0, 0, 0);

/// A point in time, the value of types such as `:utc_datetime`.
///
/// It has all years from -9999 to 9999. The [`Timestamp`] of `jiff` ends two hours before the last day,
/// because it has to be a valid date in every timezone, so that it can not hold
/// `9999-12-31T23:59:59Z`. Databases often use that for "forever". Everything else can be converted:
///
/// ```
/// use ash::UtcDateTime;
///
/// let at: UtcDateTime = "2024-01-31T12:00:00+01:00".parse()?;
/// assert_eq!(at.to_string(), "2024-01-31T11:00:00Z");
/// let timestamp = jiff::Timestamp::try_from(at)?;
/// assert_eq!(UtcDateTime::from(timestamp), at);
/// assert_eq!(at + jiff::SignedDuration::from_hours(1), "2024-01-31T12:00:00Z".parse()?);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// Adding panics when the result is out of range, see [`checked_add`](Self::checked_add).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UtcDateTime(DateTime);

impl UtcDateTime {
    pub fn now() -> Self {
        Timestamp::now().into()
    }
    /// The point in time at which clocks in UTC show a date and time.
    pub const fn from_civil(datetime: DateTime) -> Self {
        UtcDateTime(datetime)
    }
    /// What clocks in UTC show.
    pub const fn civil(self) -> DateTime {
        self.0
    }
    /// The date in UTC.
    pub fn date(self) -> Date {
        self.0.date()
    }
    /// The time of day in UTC.
    pub fn time(self) -> Time {
        self.0.time()
    }
    /// The time since the start of 1970 in seconds, rounded down, and the nanoseconds after that.
    /// `None` when it is out of range.
    pub fn from_unix(seconds: i64, nanoseconds: u32) -> Option<Self> {
        let nanoseconds = i32::try_from(nanoseconds).ok().filter(|nanos| *nanos < 1_000_000_000)?;
        EPOCH.checked_add(SignedDuration::new(seconds, nanoseconds)).ok().map(UtcDateTime)
    }
    /// The seconds since the start of 1970, rounded down.
    pub fn as_second(self) -> i64 {
        let duration = self.0.duration_since(EPOCH);
        duration.as_secs() - i64::from(duration.subsec_nanos() < 0)
    }
    /// The milliseconds since the start of 1970, rounded down.
    pub fn as_millisecond(self) -> i64 {
        self.as_second() * 1000 + i64::from(self.subsec_nanosecond() / 1_000_000)
    }
    /// The microseconds since the start of 1970, rounded down.
    pub fn as_microsecond(self) -> i64 {
        self.as_second() * 1_000_000 + i64::from(self.subsec_nanosecond() / 1000)
    }
    /// The nanoseconds after [`as_second`](Self::as_second).
    pub fn subsec_nanosecond(self) -> u32 {
        nanoseconds(self.time())
    }
    /// `None` when the result is out of range.
    pub fn checked_add(self, duration: SignedDuration) -> Option<Self> {
        self.0.checked_add(duration).ok().map(UtcDateTime)
    }
    /// `None` when the result is out of range.
    pub fn checked_sub(self, duration: SignedDuration) -> Option<Self> {
        self.0.checked_sub(duration).ok().map(UtcDateTime)
    }
    /// The time from another point in time until this one.
    pub fn duration_since(self, earlier: Self) -> SignedDuration {
        self.0.duration_since(earlier.0)
    }
    /// Without what is smaller than a microsecond, which no type of Ash stores.
    pub fn truncate_to_microseconds(self) -> Self {
        self.truncate(true)
    }
    /// Without what is smaller than a second, as in `:utc_datetime`.
    pub fn truncate_to_seconds(self) -> Self {
        self.truncate(false)
    }
}

impl From<Timestamp> for UtcDateTime {
    fn from(timestamp: Timestamp) -> Self {
        UtcDateTime(Offset::UTC.to_datetime(timestamp))
    }
}
impl From<ZonedDateTime> for UtcDateTime {
    fn from(zoned: ZonedDateTime) -> Self {
        zoned.timestamp().into()
    }
}
impl From<&ZonedDateTime> for UtcDateTime {
    fn from(zoned: &ZonedDateTime) -> Self {
        zoned.timestamp().into()
    }
}
/// Fails for the first and last hours that [`UtcDateTime`] has.
impl TryFrom<UtcDateTime> for Timestamp {
    type Error = jiff::Error;
    fn try_from(datetime: UtcDateTime) -> Result<Self, jiff::Error> {
        Offset::UTC.to_timestamp(datetime.0)
    }
}

/// `DateTime.from_iso8601/1`: the offset is required, and digits after the microseconds are left out.
impl FromStr for UtcDateTime {
    type Err = AshError;
    fn from_str(text: &str) -> Result<Self, AshError> {
        iso8601::parse_datetime(text).ok_or_else(|| {
            let example = "2024-01-31T12:00:00Z";
            AshError::unknown(format!("expected a datetime with an offset, such as {example}"))
        })
    }
}
/// `DateTime.to_iso8601/1`
impl fmt::Display for UtcDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&super::display::format_datetime(self))
    }
}
impl fmt::Debug for UtcDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}Z", self.0)
    }
}
impl Serialize for UtcDateTime {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}
impl<'de> Deserialize<'de> for UtcDateTime {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = std::borrow::Cow::<str>::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

macro_rules! arithmetic {
    ($($duration:ty),*) => {$(
        impl Add<$duration> for UtcDateTime {
            type Output = Self;
            fn add(self, duration: $duration) -> Self {
                UtcDateTime(self.0 + duration)
            }
        }
        impl Sub<$duration> for UtcDateTime {
            type Output = Self;
            fn sub(self, duration: $duration) -> Self {
                UtcDateTime(self.0 - duration)
            }
        }
    )*};
}
arithmetic!(SignedDuration, Span);

// ------------------------------------------------------------------------------- Dates and times

pub(crate) fn date(year: i32, month: u32, day: u32) -> Option<Date> {
    Date::new(year.try_into().ok()?, month.try_into().ok()?, day.try_into().ok()?).ok()
}
pub(crate) fn time(hour: u32, minute: u32, second: u32, microsecond: u32) -> Option<Time> {
    let nanosecond = microsecond.checked_mul(1000)?.try_into().ok()?;
    let (hour, minute) = (hour.try_into().ok()?, minute.try_into().ok()?);
    Time::new(hour, minute, second.try_into().ok()?, nanosecond).ok()
}
/// The number of a day, which is 1 for the first day of the year 1.
pub(crate) fn day_number(date: Date) -> i32 {
    let days = date.duration_since(Date::constant(1, 1, 1)).as_hours() / 24;
    i32::try_from(days + 1).expect("there are fewer days than fit into 32 bits")
}
pub(crate) fn from_day_number(number: i32) -> Option<Date> {
    let days = SignedDuration::from_hours((i64::from(number) - 1) * 24);
    Date::constant(1, 1, 1).checked_add(days).ok()
}
pub(crate) fn seconds_of_day(time: Time) -> u32 {
    let part = |value: i8| u32::from(value.unsigned_abs());
    (part(time.hour()) * 60 + part(time.minute())) * 60 + part(time.second())
}
/// The nanoseconds of a time after its seconds.
pub(crate) fn nanoseconds(time: Time) -> u32 {
    time.subsec_nanosecond().unsigned_abs()
}
/// The time with these [`seconds_of_day`] and [`nanoseconds`].
pub(crate) fn from_seconds_of_day(seconds: u32, nanoseconds: u32) -> Option<Time> {
    let part = |value: u32| i8::try_from(value).ok();
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    Time::new(part(hour)?, part(minute)?, part(second)?, nanoseconds.try_into().ok()?).ok()
}

/// What has a fraction of a second.
pub(crate) trait Truncate {
    /// Cuts it off after the microseconds or the seconds.
    fn truncate(self, microseconds: bool) -> Self;
}
impl Truncate for Time {
    fn truncate(self, microseconds: bool) -> Self {
        let nanosecond = self.subsec_nanosecond();
        let nanosecond = if microseconds { nanosecond - nanosecond % 1000 } else { 0 };
        Time::constant(self.hour(), self.minute(), self.second(), nanosecond)
    }
}
impl Truncate for DateTime {
    fn truncate(self, microseconds: bool) -> Self {
        self.date().to_datetime(self.time().truncate(microseconds))
    }
}
impl Truncate for UtcDateTime {
    fn truncate(self, microseconds: bool) -> Self {
        UtcDateTime(self.0.truncate(microseconds))
    }
}

// ------------------------------------------------------------------------------------- Timezones

/// The timezone with a name such as `Europe/Berlin`. The rules are the ones of the system, which may be
/// newer than those that are compiled in. Unlike in `jiff`, the case of the name matters, as in Elixir.
pub(crate) fn time_zone(name: &str) -> Option<TimeZone> {
    TimeZone::get(name).ok().filter(|zone| zone.iana_name() == Some(name))
}
/// What the clocks of a timezone show. `None` when that is out of range.
pub(crate) fn on_wall(at: UtcDateTime, zone: &TimeZone) -> Option<DateTime> {
    Timestamp::try_from(at).ok().map(|at| zone.to_datetime(at))
}
/// When the clocks of a timezone show `wall`: the first of two times, and the end of the gap when they
/// skip it. `None` when that is out of range.
pub(crate) fn from_wall(wall: DateTime, zone: &TimeZone) -> Option<UtcDateTime> {
    let ambiguous = zone.to_ambiguous_timestamp(wall);
    let is_skipped = matches!(ambiguous.offset(), AmbiguousOffset::Gap { .. });
    let earlier = ambiguous.earlier().ok()?;
    let at = if is_skipped { zone.following(earlier).next()?.timestamp() } else { earlier };
    Some(at.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> UtcDateTime {
        text.parse().unwrap()
    }

    #[test]
    fn the_last_day_is_there() {
        let forever = at("9999-12-31T23:59:59Z");
        assert_eq!(forever.to_string(), "9999-12-31T23:59:59Z");
        assert!(Timestamp::try_from(forever).is_err());
        assert_eq!(UtcDateTime::from_unix(forever.as_second(), 0), Some(forever));
        assert_eq!(forever.checked_add(SignedDuration::from_secs(1)), None);
        assert!("9999-12-31T23:59:59-01:00".parse::<UtcDateTime>().is_err());
        let json = serde_json::to_string(&forever).unwrap();
        assert_eq!(serde_json::from_str::<UtcDateTime>(&json).unwrap(), forever);
    }

    #[test]
    fn numbers_are_rounded_down() {
        let before = at("1969-12-31T23:59:58.75Z");
        assert_eq!((before.as_second(), before.subsec_nanosecond()), (-2, 750_000_000));
        assert_eq!((before.as_millisecond(), before.as_microsecond()), (-1250, -1_250_000));
        assert_eq!(UtcDateTime::from_unix(-2, 750_000_000), Some(before));
        assert_eq!(UtcDateTime::from_unix(0, 1_000_000_000), None);
        for (number, text) in [(1, "0001-01-01"), (0, "0000-12-31"), (719_163, "1970-01-01")] {
            assert_eq!(from_day_number(number), Some(text.parse().unwrap()));
            assert_eq!(day_number(text.parse().unwrap()), number);
        }
        for date in [Date::MIN, Date::MAX] {
            assert_eq!(from_day_number(day_number(date)), Some(date));
        }
        assert_eq!(from_day_number(i32::MIN), None);
        assert_eq!(from_seconds_of_day(86_399, 5), Time::new(23, 59, 59, 5).ok());
        assert_eq!(from_seconds_of_day(86_400, 0), None);
    }

    #[test]
    fn clocks_that_skip_or_repeat_a_time() {
        let zone = time_zone("Europe/Berlin").unwrap();
        let start = |wall: &str| from_wall(wall.parse().unwrap(), &zone).unwrap().to_string();
        assert_eq!(start("2024-01-01T00:00:00"), "2023-12-31T23:00:00Z");
        assert_eq!(start("2024-03-31T02:30:00"), "2024-03-31T01:00:00Z");
        assert_eq!(start("2024-10-27T02:30:00"), "2024-10-27T00:30:00Z");
        // A whole day was skipped.
        let apia = time_zone("Pacific/Apia").unwrap();
        let skipped = from_wall("2011-12-30T00:00:00".parse().unwrap(), &apia).unwrap();
        assert_eq!(on_wall(skipped, &apia).unwrap().to_string(), "2011-12-31T00:00:00");
        for name in ["UTC", "Etc/UTC", "GMT", "Asia/Seoul", "Asia/Taipei", "US/Pacific"] {
            assert!(time_zone(name).is_some(), "{name}");
        }
        for name in ["europe/berlin", "Europe/Nowhere", ""] {
            assert!(time_zone(name).is_none(), "{name}");
        }
    }
}
