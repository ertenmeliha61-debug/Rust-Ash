//! Functions on dates and times.

use super::first_can_return_nil;
use crate::expr::arithmetic::shift;
use crate::expr::function::Evaluated;
use crate::expr::{Function, FunctionExpr};
use crate::value::Duration;
use crate::{AshError, Atom, Expr, Result, Value, atom, signatures};
use chrono::{DateTime, NaiveDate, NaiveTime, TimeZone, Utc};
use std::sync::Arc;

/// Adds a number of `unit`s, such as `day`, to a date, time or datetime. Months and years are
/// clamped to the end of the month.
pub fn datetime_add(value: &Value, amount: i128, unit: Atom) -> Result<Value> {
    let duration = i64::try_from(amount)
        .ok()
        .and_then(|amount| Duration::of(amount, unit.as_str()))
        .ok_or_else(|| AshError::unknown(format!("cannot add {amount} {unit} to {value:?}")))?;
    match shift(value, &duration)? {
        Evaluated::Known(value) => Ok(value),
        Evaluated::Unknown => {
            Err(AshError::unknown(format!("cannot add {amount} {unit} to {value:?}")))
        }
    }
}
/// The amount of time in the arguments of `ago/1`, `ago/2` and so on.
fn duration_from(args: &[Value]) -> Option<Duration> {
    match args {
        [Value::Duration(duration)] => Some(**duration),
        [Value::Int(amount), unit] => Duration::of(i64::try_from(*amount).ok()?, unit.as_text()?),
        _ => None,
    }
}
fn shift_by(value: &Value, args: &[Value], negate: bool) -> Result<Evaluated> {
    let duration = duration_from(args)
        .and_then(|duration| if negate { duration.negate() } else { Some(duration) })
        .ok_or_else(|| AshError::unknown(format!("cannot shift {value:?} by {args:?}")))?;
    shift(value, &duration)
}

/// `ago(amount, unit)` or `ago(duration)`: the current time minus an amount of time.
pub struct Ago;
impl Function for Ago {
    signatures! {
        ["integer", "duration_name"] => "utc_datetime_usec",
        ["duration"] => "utc_datetime_usec",
    }
    fn name(&self) -> Atom {
        atom!("ago")
    }
    fn eager_evaluate(&self) -> bool {
        false
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        shift_by(&Value::now(), args, true)
    }
    fn can_return_nil(&self, _args: &[Expr]) -> bool {
        false
    }
}

/// `from_now(amount, unit)` or `from_now(duration)`: the current time plus an amount of time.
pub struct FromNow;
impl Function for FromNow {
    signatures! {
        ["integer", "duration_name"] => "utc_datetime",
        ["duration"] => "utc_datetime",
    }
    fn name(&self) -> Atom {
        atom!("from_now")
    }
    fn eager_evaluate(&self) -> bool {
        false
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        shift_by(&Value::now(), args, false)
    }
    fn can_return_nil(&self, _args: &[Expr]) -> bool {
        false
    }
}

/// `now()`
pub struct Now;
impl Function for Now {
    signatures! { [] => "utc_datetime_usec" }
    fn name(&self) -> Atom {
        atom!("now")
    }
    fn eager_evaluate(&self) -> bool {
        false
    }
    fn evaluate(&self, _args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(Value::now().into())
    }
    fn can_return_nil(&self, _args: &[Expr]) -> bool {
        false
    }
}

/// `today()`: the current date in UTC.
pub struct Today;
impl Function for Today {
    signatures! { [] => "date" }
    fn name(&self) -> Atom {
        atom!("today")
    }
    fn eager_evaluate(&self) -> bool {
        false
    }
    fn evaluate(&self, _args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        Ok(crate::temporal::utc_now().date_naive().into())
    }
    fn can_return_nil(&self, _args: &[Expr]) -> bool {
        false
    }
}

/// `date_add(date, amount, unit)` or `date_add(date, duration)`
pub struct DateAdd;
impl Function for DateAdd {
    signatures! {
        ["date", "integer", "duration_name"] => "date",
        ["date", "duration"] => "date",
    }
    fn name(&self) -> Atom {
        atom!("date_add")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        match args {
            // Units smaller than a day are added to the start of the day.
            [Value::Date(date), amount @ ..] if amount.len() == 2 => {
                let start = Value::from(date.and_time(NaiveTime::MIN));
                Ok(match shift_by(&start, amount, false)? {
                    Evaluated::Known(Value::NaiveDateTime(shifted)) => shifted.date().into(),
                    other => other,
                })
            }
            [date, amount @ ..] => shift_by(date, amount, false),
            _ => Ok(Evaluated::Unknown),
        }
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}

/// `datetime_add(datetime, amount, unit)` or `datetime_add(datetime, duration)`
pub struct DateTimeAdd;
impl Function for DateTimeAdd {
    signatures! {
        ["datetime", "integer", "duration_name"] => "utc_datetime",
        ["datetime", "duration"] => "utc_datetime",
        ["naive_datetime", "integer", "duration_name"] => "naive_datetime",
        ["naive_datetime", "duration"] => "naive_datetime",
    }
    fn name(&self) -> Atom {
        atom!("datetime_add")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        match args {
            [datetime, amount @ ..] => shift_by(datetime, amount, false),
            _ => Ok(Evaluated::Unknown),
        }
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}

/// `start_of_day(date)` or `start_of_day(date, timezone)`: when the day of a date or datetime
/// starts, in UTC or in another timezone.
pub struct StartOfDay;
impl StartOfDay {
    fn in_timezone(date: impl FnOnce(chrono_tz::Tz) -> NaiveDate, name: &str) -> Result<Value> {
        let timezone: chrono_tz::Tz = name.parse().map_err(|_| {
            AshError::unknown(format!(
                "cannot shift to {name:?} time zone, reason: :time_zone_not_found"
            ))
        })?;
        let midnight = date(timezone).and_time(NaiveTime::MIN);
        // Where clocks change at midnight, the day starts after the gap.
        let start = timezone.from_local_datetime(&midnight).earliest().or_else(|| {
            let after = midnight + chrono::TimeDelta::hours(1);
            timezone.from_local_datetime(&after).earliest()
        });
        start
            .map(|start| start.with_timezone(&Utc).into())
            .ok_or_else(|| AshError::unknown(format!("{midnight} does not exist in {name}")))
    }
}
impl Function for StartOfDay {
    signatures! {
        ["datetime"] => "utc_datetime",
        ["datetime", "string"] => "utc_datetime",
        ["date"] => "utc_datetime",
        ["date", "string"] => "utc_datetime",
    }
    fn name(&self) -> Atom {
        atom!("start_of_day")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        let start = |date: NaiveDate| date.and_time(NaiveTime::MIN).and_utc();
        Ok(match args {
            [Value::DateTime(datetime)] => start(datetime.date_naive()).into(),
            [Value::Date(date)] => start(*date).into(),
            [Value::DateTime(datetime), timezone] => {
                let date = |timezone| datetime.with_timezone(&timezone).date_naive();
                StartOfDay::in_timezone(date, timezone.as_str().unwrap_or_default())?.into()
            }
            [Value::Date(date), timezone] => {
                StartOfDay::in_timezone(|_| *date, timezone.as_str().unwrap_or_default())?.into()
            }
            _ => Evaluated::Unknown,
        })
    }
    fn can_return_nil(&self, _args: &[Expr]) -> bool {
        false
    }
}

/// Whether a function depends on the current time: `now`, `today`, `ago` and `from_now`.
pub(crate) fn is_relative_time_function(name: Atom) -> bool {
    [atom!("now"), atom!("today"), atom!("ago"), atom!("from_now")].contains(&name)
}
/// The value of a function that depends on the current time, as of another time. When the amount is
/// not known yet, this is an expression that adds it to `as_of`.
pub(crate) fn anchor_relative_time(
    name: Atom,
    args: &[Expr],
    as_of: DateTime<Utc>,
) -> Option<Result<Expr>> {
    let negate = name == atom!("ago");
    match (name.as_str(), args) {
        ("now", []) => Some(Ok(as_of.into())),
        ("today", []) => Some(Ok(as_of.date_naive().into())),
        ("ago" | "from_now", [_] | [_, _]) => {
            let values: Option<Vec<Value>> = args.iter().map(Expr::to_value).collect();
            if let Some(values) = values.filter(|values| duration_from(values).is_some()) {
                return Some(shift_by(&as_of.into(), &values, negate).map(|result| match result {
                    Evaluated::Known(value) => Expr::Value(value),
                    Evaluated::Unknown => Expr::Value(Value::Nil),
                }));
            }
            let mut args = args.to_vec();
            if negate {
                let amount = args[0].clone();
                args[0] = Expr::function(&super::Minus, vec![amount]);
            }
            args.insert(0, as_of.into());
            Some(Ok(Expr::Function(Arc::new(FunctionExpr::new(&DateTimeAdd, args)))))
        }
        _ => None,
    }
}
