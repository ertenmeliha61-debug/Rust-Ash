//! Time travel: `as_of`, and writing to temporal resources.

use crate::expr::Expr;
use crate::filter::functions;
use crate::types;
use crate::value::Range;
use crate::{Action, AshError, Atom, ErrorKind, Keyword, Resource, Result, Value};
use chrono::{DateTime, SubsecRound, Utc};
use std::sync::Arc;

/// The current time with microsecond precision.
pub fn utc_now() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(6)
}

/// The point in time, or for writes the period, that an action applies to.
#[derive(Clone, Debug, PartialEq)]
pub enum AsOf {
    Now,
    Instant(DateTime<Utc>),
    /// Writes only.
    Range(Range),
    /// Anything else that the period attribute can cast.
    Value(Value),
}
impl From<DateTime<Utc>> for AsOf {
    fn from(value: DateTime<Utc>) -> Self {
        AsOf::Instant(value)
    }
}
impl From<Range> for AsOf {
    fn from(value: Range) -> Self {
        AsOf::Range(value)
    }
}
/// The form an `as_of` has in a context, where it is shared with related reads.
impl From<AsOf> for Value {
    fn from(value: AsOf) -> Self {
        match value {
            AsOf::Now => Value::atom("now"),
            AsOf::Instant(instant) => Value::DateTime(instant),
            AsOf::Range(range) => Value::from(range),
            AsOf::Value(value) => value,
        }
    }
}
impl From<Value> for AsOf {
    fn from(value: Value) -> Self {
        match value {
            Value::Atom(name) if name.as_str() == "now" => AsOf::Now,
            Value::DateTime(instant) => AsOf::Instant(instant),
            Value::Range(range) => AsOf::Range(Arc::unwrap_or_clone(range)),
            other => AsOf::Value(other),
        }
    }
}
impl AsOf {
    /// `None` when this is `nil`, which stands for no particular time.
    pub fn into_option(self) -> Option<Self> {
        (!matches!(self, AsOf::Value(Value::Nil))).then_some(self)
    }
    /// The instant a read answers at (`Ash.Temporal.resolve_read_as_of/1`). Fails for anything that
    /// names no instant.
    pub fn read_instant(&self) -> Result<DateTime<Utc>> {
        match self {
            AsOf::Now => Ok(utc_now()),
            AsOf::Instant(instant) => Ok(*instant),
            other => Err(AshError::new(ErrorKind::AsOfNotAnInstant)
                .with("as_of", Value::from(other.clone()))),
        }
    }
    /// When a write takes effect (`Ash.Temporal.resolve_write_as_of/1`): the lower bound of a
    /// range, or `None` when it has none.
    pub fn write_instant(&self) -> Option<Value> {
        match self {
            AsOf::Now => Some(Value::DateTime(utc_now())),
            AsOf::Range(range) => {
                range.lower.clone().and_then(|lower| AsOf::from(lower).write_instant())
            }
            other => Some(Value::from(other.clone())),
        }
    }
}

/// Casts the `as_of` of a write to what the period of a temporal resource holds. Returned unchanged
/// when that is not possible, and for resources that are not temporal.
pub fn cast_write_as_of(resource: Resource, as_of: AsOf) -> AsOf {
    match &as_of {
        AsOf::Range(_) => write_period(resource, &as_of).map(AsOf::Range),
        _ => write_instant(resource, &as_of).map(AsOf::from),
    }
    .unwrap_or(as_of)
}
/// Like [`cast_write_as_of`], but says why the `as_of` is refused when that
/// is not possible. Resources that are not temporal accept anything.
pub fn check_write_as_of(resource: Resource, as_of: AsOf) -> Result<AsOf> {
    let Some(period) = resource.temporal_period() else {
        return Ok(as_of);
    };
    let refuse = |message: &str, vars: Keyword| {
        AshError::new(ErrorKind::InvalidAsOf)
            .resource(resource)
            .with("as_of", as_of.clone())
            .message(message)
            .vars(&vars)
    };
    let cast = match &as_of {
        AsOf::Range(_) => write_period(resource, &as_of).map(AsOf::Range),
        _ => write_instant(resource, &as_of).map(AsOf::from),
    };
    let cast = cast.ok_or_else(|| {
        refuse(
            "an `as_of` is an instant of the resource's period, `:now`, or a range",
            Keyword::new(),
        )
    })?;
    if let AsOf::Range(range) = &cast
        && let Err(error) =
            types::apply_constraints(&period.type_, range.clone().into(), &period.constraints)
    {
        return Err(match error.into_details().into_iter().next() {
            Some(Ok(detail)) => refuse(&detail.message, detail.vars),
            _ => refuse("invalid", Keyword::new()),
        });
    }
    Ok(cast)
}

/// The period that a write covers: the range itself, or everything from the instant on. `None` when
/// `as_of` can not be cast to the period of the resource.
pub fn write_period(resource: Resource, as_of: &AsOf) -> Option<Range> {
    let AsOf::Range(range) = as_of else {
        let lower = write_instant(resource, as_of)?;
        return Some(Range { lower: Some(lower), ..Default::default() });
    };
    let period = resource.temporal_period()?;
    let bound = |bound: &Option<Value>| {
        bound.clone().map(|bound| match AsOf::from(bound) {
            AsOf::Now => Value::now(),
            other => other.into(),
        })
    };
    let range = Range { lower: bound(&range.lower), upper: bound(&range.upper), ..range.clone() };
    match types::cast_input(&period.type_, range.into(), &period.constraints) {
        Ok(Value::Range(range)) => Some(Arc::unwrap_or_clone(range)),
        _ => None,
    }
}
/// The instant that a write starts at, as a value of the bounds of the period.
pub fn write_instant(resource: Resource, as_of: &AsOf) -> Option<Value> {
    let (type_, constraints) = resource.temporal_inner_type()?;
    let instant = as_of.write_instant().filter(|i| matches!(i, Value::DateTime(_)))?;
    types::cast_input(&type_, instant, &constraints).ok().filter(|value| !value.is_nil())
}

/// Checks that a change, validation or preparation declared that it works on temporal resources
/// before it is used with one.
pub(crate) fn assert_temporal_safe(
    kind: &str,
    name: Atom,
    temporal_safe: impl FnOnce() -> bool,
    resource: Resource,
    action: Option<&Arc<Action>>,
) -> Result<()> {
    if !resource.is_temporal()
        || temporal_safe()
        || crate::config::get().temporal_safe.contains(&name)
    {
        return Ok(());
    }
    let error = AshError::new(ErrorKind::NotTemporalSafe)
        .resource(resource)
        .with("action", action.map(|a| a.name))
        .with("module", name)
        .with("type", Atom::new(kind));
    Err(crate::error::to_error_class(error))
}

/// Whether an expression is a function of the current time: `now`, `today`, `ago` or `from_now`.
pub fn is_relative_time_function(expr: &Expr) -> bool {
    match expr {
        Expr::Function(function) => functions::is_relative_time_function(function.func.name()),
        Expr::Call(call) => !call.operator && functions::is_relative_time_function(call.name),
        _ => false,
    }
}
/// Replaces a function of the current time with its result at `as_of`. Other expressions are
/// returned unchanged; their children are not visited.
pub fn anchor_relative_time(expr: &Expr, as_of: Option<DateTime<Utc>>) -> Result<Expr> {
    let (Some(as_of), Expr::Function(function)) = (as_of, expr) else { return Ok(expr.clone()) };
    functions::anchor_relative_time(function.func.name(), &function.args, as_of)
        .unwrap_or_else(|| Ok(expr.clone()))
}
