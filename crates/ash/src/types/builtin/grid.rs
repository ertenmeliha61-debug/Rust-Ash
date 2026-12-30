//! The periods of ranges: the smallest step between two values of the inner type, and the grid that
//! a `resolution` and an `anchor` divide the values into.

use super::range::base_type;
use crate::value::datetime::{from_wall, on_wall};
use crate::value::{Duration, UtcDateTime, datetime};
use crate::{Keyword, Value, types};
use jiff::civil::{self, DateTime};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span};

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
    fn to_value(self, naive: DateTime) -> Value {
        match self {
            Base::Date => naive.date().into(),
            Base::DateTime { .. } => UtcDateTime::from_civil(naive).into(),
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
pub(super) fn zoned(anchor: &Value) -> Option<(UtcDateTime, TimeZone)> {
    match anchor.as_tuple()? {
        [Value::DateTime(datetime), Value::Str(zone)] => {
            Some((*datetime, datetime::time_zone(zone)?))
        }
        _ => None,
    }
}
fn to_naive(value: &Value) -> Option<DateTime> {
    match value {
        Value::Date(date) => Some((*date).into()),
        Value::NaiveDateTime(naive) => Some(*naive),
        Value::DateTime(datetime) => Some(datetime.civil()),
        _ => None,
    }
}

/// The grid of a range type, from its initialized constraints.
pub(super) struct Grid {
    pub(super) base: Base,
    step: Option<Step>,
    anchor: Option<Value>,
    zone: Option<TimeZone>,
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
        let next = match &self.zone {
            None => step_on(naive, &duration)?,
            Some(zone) => utc(step_on(wall(naive, zone)?, &duration)?, zone)?,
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
            None => civil::date(1, 1, 1).into(),
        };
        let naive = to_naive(value)?;
        let start = match &self.zone {
            None => floor_naive(naive, anchor, &duration)?,
            Some(zone) => {
                let start = floor_naive(wall(naive, zone)?, wall(anchor, zone)?, &duration)?;
                utc(start, zone)?
            }
        };
        Some(self.base.to_value(start))
    }
    pub(super) fn contains(&self, value: &Value) -> bool {
        self.step.is_none()
            || self.floor(value).is_some_and(|start| crate::comparable::equal(&start, value))
    }
}

fn shift_months(value: DateTime, months: i128) -> Option<DateTime> {
    let month = i64::try_from(months).ok()?;
    Duration { month, ..Default::default() }.shift_naive_datetime(value)
}
fn add_microseconds(value: DateTime, microseconds: i128) -> Option<DateTime> {
    value.checked_add(SignedDuration::try_from_micros_i128(microseconds)?).ok()
}
fn microseconds_since(anchor: DateTime, value: DateTime) -> i128 {
    value.duration_since(anchor).as_micros()
}
fn step_on(value: DateTime, step: &Duration) -> Option<DateTime> {
    if is_calendar(step) {
        shift_months(value, step.total_months())
    } else {
        add_microseconds(value, microseconds(step))
    }
}
/// Counts from the anchor instead of from period to period, so that months keep their day.
fn floor_naive(value: DateTime, anchor: DateTime, step: &Duration) -> Option<DateTime> {
    if is_calendar(step) {
        let year_month = |date: DateTime| i128::from(date.year()) * 12 + i128::from(date.month());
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
fn wall(utc: DateTime, zone: &TimeZone) -> Option<DateTime> {
    on_wall(UtcDateTime::from_civil(utc), zone)
}
/// The UTC time at which the clocks of a timezone show `wall`, see [`from_wall`].
fn utc(wall: DateTime, zone: &TimeZone) -> Option<DateTime> {
    from_wall(wall, zone).map(UtcDateTime::civil)
}
/// Whether the time of day of `instant` is skipped or repeated on some day of the year before or
/// after it.
pub(super) fn time_is_in_a_transition(instant: UtcDateTime, zone: &TimeZone) -> bool {
    let Some(wall) = on_wall(instant, zone) else { return true };
    (-366..=366).any(|days| {
        let day = wall.checked_add(Span::new().days(days));
        day.map_or(true, |day| zone.to_ambiguous_timestamp(day).is_ambiguous())
    })
}
/// What the clocks of a timezone show, or those in UTC when that is out of range.
pub(super) fn shown(instant: UtcDateTime, zone: &TimeZone) -> DateTime {
    on_wall(instant, zone).unwrap_or(instant.civil())
}
