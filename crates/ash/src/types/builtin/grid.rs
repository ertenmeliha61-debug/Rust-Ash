//! The periods of ranges: the smallest step between two values of the inner type, and the grid that
//! a `resolution` and an `anchor` divide the values into.

use super::range::base_type;
use crate::value::Duration;
use crate::{Keyword, Value, types};
use chrono::offset::LocalResult;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Offset, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;

pub(super) const DAY: i128 = 86_400_000_000;

/// Everything about the inner type of a range that arithmetic needs to know.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Base {
    Integer,
    Date,
    NaiveDatetime,
    /// With microseconds, or only seconds.
    DateTime {
        microseconds: bool,
    },
}
impl Base {
    pub(super) fn of(constraints: &Keyword) -> Option<Self> {
        let inner = constraints.get("inner_type").and_then(types::constraints::type_from_value)?;
        Some(match base_type(&inner).name().as_str() {
            "Ash.Type.Integer" => Base::Integer,
            "Ash.Type.Date" => Base::Date,
            "Ash.Type.NaiveDatetime" => Base::NaiveDatetime,
            _ => {
                let of_inner = constraints.get_keyword("inner_constraints");
                let precise = of_inner.is_some_and(super::precision::has_microseconds)
                    || inner.name() == "Ash.Type.UtcDatetimeUsec";
                Base::DateTime { microseconds: precise }
            }
        })
    }
    /// The smallest difference between two values.
    pub(super) fn precision(self) -> Step {
        let duration = |amount, unit| Step::Duration(Duration::of(amount, unit).unwrap());
        match self {
            Base::Integer => Step::Integer(1),
            Base::Date => duration(1, "day"),
            Base::DateTime { microseconds: true } => duration(1, "microsecond"),
            Base::DateTime { microseconds: false } | Base::NaiveDatetime => duration(1, "second"),
        }
    }
    fn to_value(self, naive: NaiveDateTime) -> Value {
        match self {
            Base::Date => naive.date().into(),
            Base::DateTime { .. } => naive.and_utc().into(),
            _ => naive.into(),
        }
    }
}

/// The length of a period.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Step {
    Integer(i128),
    Duration(Duration),
}
impl Step {
    pub(super) fn of(constraints: &Keyword) -> Option<Self> {
        match constraints.get("resolution")? {
            Value::Int(step) => Some(Step::Integer(*step)),
            Value::Duration(duration) => Some(Step::Duration(**duration)),
            _ => None,
        }
    }
    pub(super) fn to_value(self) -> Value {
        match self {
            Step::Integer(step) => step.into(),
            Step::Duration(duration) => duration.into(),
        }
    }
}
/// The length of the weeks and smaller units.
pub(super) fn microseconds(duration: &Duration) -> i128 {
    duration.total_days() * DAY + duration.time_microseconds()
}
/// Whether the duration is in months and years.
pub(super) fn is_calendar(duration: &Duration) -> bool {
    duration.total_months() != 0
}
/// Whether the periods depend on the wall clock of a timezone.
pub(super) fn follows_wall_clock(duration: &Duration) -> bool {
    is_calendar(duration) || microseconds(duration) >= DAY
}

/// The instant and timezone of an anchor of the form `{datetime, "Europe/Berlin"}`.
pub(super) fn zoned(anchor: &Value) -> Option<(DateTime<Utc>, Tz)> {
    match anchor.as_tuple()? {
        [Value::DateTime(datetime), Value::Str(zone)] => Some((*datetime, zone.parse().ok()?)),
        _ => None,
    }
}
fn to_naive(value: &Value) -> Option<NaiveDateTime> {
    match value {
        Value::Date(date) => Some(date.and_time(Default::default())),
        Value::NaiveDateTime(naive) => Some(*naive),
        Value::DateTime(datetime) => Some(datetime.naive_utc()),
        _ => None,
    }
}

/// The grid of a range type, from its initialized constraints.
pub(super) struct Grid {
    pub(super) base: Base,
    step: Option<Step>,
    anchor: Option<Value>,
    zone: Option<Tz>,
}
impl Grid {
    pub(super) fn of(constraints: &Keyword) -> Option<Self> {
        let base = Base::of(constraints)?;
        let step = Step::of(constraints);
        let anchor = constraints.get("anchor").filter(|anchor| !anchor.is_nil());
        let zone = match (anchor.and_then(zoned), &step) {
            (Some((_, zone)), Some(Step::Duration(step))) if follows_wall_clock(step) => Some(zone),
            _ => None,
        };
        let anchor = match anchor.and_then(zoned) {
            Some((instant, _)) => Some(instant.into()),
            None => anchor.cloned(),
        };
        Some(Grid { base, step, anchor, zone })
    }
    /// Whether every range is written as `[)`: for integers and dates, and with a resolution.
    pub(super) fn is_discrete(&self) -> bool {
        self.step.is_some() || matches!(self.base, Base::Integer | Base::Date)
    }
    /// The value one period after `value`. `None` when it is out of range.
    pub(super) fn successor(&self, value: &Value) -> Option<Value> {
        let step = self.step.unwrap_or_else(|| self.base.precision());
        let duration = match (step, value) {
            (Step::Integer(step), Value::Int(value)) => {
                return value.checked_add(step).map(Value::Int);
            }
            (Step::Duration(duration), _) => duration,
            _ => return None,
        };
        let naive = to_naive(value)?;
        let next = match self.zone {
            None => step_on(naive, &duration)?,
            Some(zone) => from_wall(step_on(on_wall(naive, zone)?, &duration)?, zone)?,
        };
        Some(self.base.to_value(next))
    }
    /// The start of the period that contains `value`.
    pub(super) fn floor(&self, value: &Value) -> Option<Value> {
        let duration = match (self.step, value) {
            (None, value) => return Some(value.clone()),
            (Some(Step::Integer(step)), Value::Int(value)) => {
                let anchor = self.anchor.as_ref().and_then(Value::as_int).unwrap_or(0);
                let periods = value.checked_sub(anchor)?.div_euclid(step);
                return periods.checked_mul(step)?.checked_add(anchor).map(Value::Int);
            }
            (Some(Step::Duration(duration)), _) => duration,
            _ => return None,
        };
        let anchor = match &self.anchor {
            Some(anchor) => to_naive(anchor)?,
            None => NaiveDate::from_ymd_opt(1, 1, 1)?.and_time(Default::default()),
        };
        let naive = to_naive(value)?;
        let start = match self.zone {
            None => floor_naive(naive, anchor, &duration)?,
            Some(zone) => {
                let start = floor_naive(on_wall(naive, zone)?, on_wall(anchor, zone)?, &duration)?;
                from_wall(start, zone)?
            }
        };
        Some(self.base.to_value(start))
    }
    pub(super) fn contains(&self, value: &Value) -> bool {
        self.step.is_none()
            || self.floor(value).is_some_and(|start| crate::comparable::equal(&start, value))
    }
}

fn shift_months(value: NaiveDateTime, months: i128) -> Option<NaiveDateTime> {
    let month = i64::try_from(months).ok()?;
    Duration { month, ..Default::default() }.shift_naive_datetime(value)
}
fn add_microseconds(value: NaiveDateTime, microseconds: i128) -> Option<NaiveDateTime> {
    let seconds = i64::try_from(microseconds.div_euclid(1_000_000)).ok()?;
    let nanoseconds = u32::try_from(microseconds.rem_euclid(1_000_000)).ok()? * 1000;
    value.checked_add_signed(TimeDelta::new(seconds, nanoseconds)?)
}
fn microseconds_since(anchor: NaiveDateTime, value: NaiveDateTime) -> i128 {
    let delta = value - anchor;
    i128::from(delta.num_seconds()) * 1_000_000 + i128::from(delta.subsec_nanos() / 1000)
}
fn step_on(value: NaiveDateTime, step: &Duration) -> Option<NaiveDateTime> {
    if is_calendar(step) {
        shift_months(value, step.total_months())
    } else {
        add_microseconds(value, microseconds(step))
    }
}
/// Counts from the anchor instead of from period to period, so that months keep their day.
fn floor_naive(
    value: NaiveDateTime,
    anchor: NaiveDateTime,
    step: &Duration,
) -> Option<NaiveDateTime> {
    if is_calendar(step) {
        let year_month =
            |date: NaiveDateTime| i128::from(date.year()) * 12 + i128::from(date.month());
        let mut months = year_month(value) - year_month(anchor);
        if shift_months(anchor, months)? > value {
            months -= 1;
        }
        let step = step.total_months();
        shift_months(anchor, months.div_euclid(step) * step)
    } else {
        let step = microseconds(step);
        add_microseconds(anchor, microseconds_since(anchor, value).div_euclid(step) * step)
    }
}

/// The time that the clocks of a timezone show at a UTC time. `None` when it is out of range.
fn on_wall(utc: NaiveDateTime, zone: Tz) -> Option<NaiveDateTime> {
    utc.checked_add_offset(zone.offset_from_utc_datetime(&utc).fix())
}
/// The UTC time at which the clocks of a timezone show `wall`: the first of two, and the end of the
/// gap when they skip it.
fn from_wall(wall: NaiveDateTime, zone: Tz) -> Option<NaiveDateTime> {
    match zone.from_local_datetime(&wall) {
        LocalResult::Single(datetime) | LocalResult::Ambiguous(datetime, _) => {
            Some(datetime.naive_utc())
        }
        LocalResult::None => {
            // Search for the second at which the clocks jump over `wall`.
            let mut before = wall.checked_sub_signed(TimeDelta::hours(26))?;
            let mut after = wall.checked_add_signed(TimeDelta::hours(26))?;
            while after - before > TimeDelta::seconds(1) {
                let middle = before + TimeDelta::seconds((after - before).num_seconds() / 2);
                if on_wall(middle, zone)? > wall {
                    after = middle;
                } else {
                    before = middle;
                }
            }
            Some(after)
        }
    }
}
/// Whether the time of day of `instant` is skipped or repeated on some day of the year before or
/// after it.
pub(super) fn time_is_in_a_transition(instant: DateTime<Utc>, zone: Tz) -> bool {
    let Some(wall) = on_wall(instant.naive_utc(), zone) else { return true };
    (-366..=366).any(|days| {
        let Some(day) = wall.checked_add_signed(TimeDelta::days(days)) else { return true };
        !matches!(zone.from_local_datetime(&day), LocalResult::Single(_))
    })
}
/// The time of day that the clocks of a timezone show.
pub(super) fn time_on_wall(instant: DateTime<Utc>, zone: Tz) -> chrono::NaiveTime {
    zone.from_utc_datetime(&instant.naive_utc()).time()
}
