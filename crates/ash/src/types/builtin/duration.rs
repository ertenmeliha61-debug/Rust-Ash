use super::*;
use crate::generator::Gen;
use crate::gettext::error_message;
use crate::types::enums::{self, EnumType, EnumValue};
use crate::types::{Atomic, ConstraintKind, ConstraintSpec};
use crate::value::Duration;
use rand::seq::IndexedRandom;
use std::cmp::Ordering;

/// `:duration`. Durations are always expressed in the largest units that hold them exactly.
pub struct DurationType;
/// `:duration_name`: the name of a unit of time, for functions such as `ago(7, :day)`.
pub struct DurationNameType;

/// A unit, and its size in the smallest unit of its bucket. Units convert only within a bucket: a
/// month is not a fixed number of days, and a day not a fixed number of hours.
type Unit = (&'static str, i128);
const YEAR_MONTH: [Unit; 2] = [("year", 12), ("month", 1)];
const WEEK_DAY: [Unit; 2] = [("week", 7), ("day", 1)];
const TIME: [Unit; 4] =
    [("hour", 3_600_000_000), ("minute", 60_000_000), ("second", 1_000_000), ("microsecond", 1)];

fn all_units() -> impl Iterator<Item = &'static str> {
    YEAR_MONTH.iter().chain(&WEEK_DAY).chain(&TIME).map(|(name, _)| *name)
}
/// The units that the `units` constraint permits.
fn permitted_units(constraints: &Keyword) -> Vec<&'static str> {
    let calendar = |unit: &&str| YEAR_MONTH.iter().any(|(name, _)| name == unit);
    match constraints.get("units") {
        None | Some(Value::Nil) => all_units().collect(),
        Some(Value::Atom(shorthand)) if shorthand == "year_month" => {
            all_units().filter(calendar).collect()
        }
        Some(Value::Atom(shorthand)) if shorthand == "day_time" => {
            all_units().filter(|unit| !calendar(unit)).collect()
        }
        Some(units) => {
            let units = units.clone().wrap_list();
            let named = |unit: &&str| units.iter().any(|u| u.as_text() == Some(*unit));
            // In the order that they were given, which is the order in error messages.
            let mut permitted: Vec<&str> = all_units().filter(named).collect();
            permitted.sort_by_key(|unit| units.iter().position(|u| u.as_text() == Some(*unit)));
            permitted
        }
    }
}
fn unit_mut<'a>(duration: &'a mut Duration, unit: &str) -> &'a mut i64 {
    match unit {
        "year" => &mut duration.year,
        "month" => &mut duration.month,
        "week" => &mut duration.week,
        "day" => &mut duration.day,
        "hour" => &mut duration.hour,
        "minute" => &mut duration.minute,
        "second" => &mut duration.second,
        _ => &mut duration.microsecond.0,
    }
}
/// Expresses the total of a bucket in the permitted units, the largest first. Leaves the duration
/// as it is when that is not possible exactly.
fn redistribute(duration: &mut Duration, bucket: &[Unit], total: i128, permitted: &[&str]) {
    let mut result = *duration;
    let mut rest = total;
    for (unit, size) in bucket {
        let amount = if permitted.contains(unit) { rest / size } else { 0 };
        rest -= amount * size;
        let Ok(amount) = i64::try_from(amount) else { return };
        *unit_mut(&mut result, unit) = amount;
    }
    if rest == 0 {
        *duration = result;
    }
}
fn normalize(mut duration: Duration, permitted: &[&str]) -> Duration {
    let (months, days) = (duration.total_months(), duration.total_days());
    let microseconds = duration.time_microseconds();
    redistribute(&mut duration, &YEAR_MONTH, months, permitted);
    redistribute(&mut duration, &WEEK_DAY, days, permitted);
    redistribute(&mut duration, &TIME, microseconds, permitted);
    duration
}
fn sign(duration: &Duration) -> &'static str {
    match duration.compare(&Duration::default()) {
        Ordering::Greater => "positive",
        Ordering::Less => "negative",
        Ordering::Equal => "zero",
    }
}

/// Normalizes a duration, and checks its units and sign.
pub(super) fn check(duration: Duration, constraints: &Keyword) -> TypeResult<Duration> {
    let permitted = permitted_units(constraints);
    let mut normalized = normalize(duration, &permitted);
    let disallowed: Vec<&str> = all_units()
        .filter(|unit| !permitted.contains(unit) && *unit_mut(&mut normalized, unit) != 0)
        .collect();
    if !disallowed.is_empty() {
        return Err(TypeError::detail(
            error_message("must only use the units %{units}"),
            crate::kw! { units: permitted.join(", "), disallowed: disallowed.join(", ") },
        ));
    }
    let signs = constraints.fetch("signs").into_option().map(Value::wrap_list);
    if let Some(signs) = signs
        && !signs.iter().any(|s| s.as_text() == Some(sign(&normalized)))
    {
        let signs: Vec<String> = signs.iter().map(Value::to_string).collect();
        return Err(TypeError::detail(
            error_message("must be %{signs}"),
            crate::kw! { signs: signs.join(" or "), sign: sign(&normalized) },
        ));
    }
    Ok(normalized)
}

impl Type for DurationType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Duration")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Duration
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        let one_of = |names: Vec<&'static str>| {
            ConstraintKind::OneOf(names.into_iter().map(Value::atom).collect())
        };
        vec![
            ConstraintSpec::new(
                "signs",
                ConstraintKind::WrapList(Box::new(one_of(vec!["positive", "negative", "zero"]))),
                "The signs the value may have: any combination of `:positive`, `:negative` and \
                 `:zero`. This is the sign of the duration as a whole, where a month is 30 days and \
                 a day is 24 hours, not of each unit.",
            ),
            ConstraintSpec::new(
                "units",
                ConstraintKind::Or(vec![
                    one_of(vec!["year_month", "day_time"]),
                    ConstraintKind::WrapList(Box::new(one_of(all_units().collect()))),
                ]),
                "The units the value may be expressed in: a unit, a list of units, `:year_month` or \
                 `:day_time`. Durations are converted to the largest permitted units, within \
                 year/month, week/day, and hour down to microsecond. A duration that the units can \
                 not express exactly is invalid.",
            ),
        ]
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Duration(_))
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value {
            Value::Duration(duration) => check(*duration, constraints).map(Value::from),
            value => Ok(value),
        }
    }
    /// Accepts ISO 8601 durations such as `P1DT12H`.
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match &value {
            Value::Nil | Value::Duration(_) => Ok(value),
            Value::Str(text) => {
                Duration::from_iso8601(text).map(Value::from).ok_or(TypeError::Invalid)
            }
            _ => Err(TypeError::Invalid),
        }
    }
    /// Stored values are normalized and checked like input is.
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.apply_constraints(self.cast_input(value, constraints)?, constraints)
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_from_embedded(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil | Value::Duration(_) => Ok(value),
            _ => Err(TypeError::Invalid),
        }
    }
    /// ISO 8601
    fn dump_to_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        Ok(match self.dump_to_native(value, constraints)? {
            Value::Duration(duration) => duration.to_iso8601().into(),
            nil => nil,
        })
    }
    /// The units can not be checked in an expression.
    fn may_support_atomic_update(&self, constraints: &Keyword) -> bool {
        constraints.fetch("units").is_nil()
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        // The default, or whatever else the constraints allow.
        let half_hour = Duration::of(30, "minute")?;
        let candidates = std::iter::once(half_hour)
            .chain(all_units().filter_map(|unit| Duration::of(1, unit)))
            .chain(all_units().filter_map(|unit| Duration::of(-1, unit)))
            .chain([Duration::default()]);
        candidates
            .into_iter()
            .find_map(|duration| check(duration, constraints).ok())
            .map(Gen::constant)
    }
}

const NAMES: [&str; 9] =
    ["year", "month", "week", "day", "hour", "minute", "second", "millisecond", "microsecond"];

impl EnumType for DurationNameType {
    fn values(&self) -> Vec<EnumValue> {
        NAMES.map(|name| EnumValue::new(Atom::new(name))).to_vec()
    }
    fn match_value(&self, input: &Value) -> Option<Value> {
        let input = input.to_text()?;
        NAMES.into_iter().find(|name| name.eq_ignore_ascii_case(&input)).map(Value::atom)
    }
}
impl Type for DurationNameType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.DurationName")
    }
    fn enum_type(&self) -> Option<&dyn EnumType> {
        Some(self)
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::String
    }
    fn acts_as(&self, _constraints: &Keyword) -> Option<TypeRef> {
        Some(AtomType::type_ref())
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        value.as_atom().is_some_and(|name| NAMES.contains(&name.as_str()))
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil => Ok(Value::Nil),
            value => self.match_value(&value).ok_or(TypeError::Invalid),
        }
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        enums::to_native(value)
    }
    fn cast_atomic(&self, value: Expr, constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(match value.to_value() {
            Some(value) => Expr::Value(self.cast_input(value, constraints)?),
            None => Expr::call("string_downcase", vec![value]),
        }))
    }
    fn apply_atomic_constraints(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Expr> {
        if !value.is_expr() {
            return Ok(value);
        }
        Ok(enums::check_atomic(value, &NAMES.map(Value::atom), false))
    }
    fn generator(&self, _constraints: &Keyword) -> Option<Gen> {
        Some(Gen::new(|rng| NAMES.choose(rng).copied().map(Value::atom).unwrap_or_default()))
    }
}
