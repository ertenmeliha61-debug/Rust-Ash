use super::grid::{self, Base, Grid, Step};
use super::*;
use crate::comparable;
use crate::generator::Gen;
use crate::gettext::error_message;
use crate::types::{self, ConstraintFn, ConstraintKind, ConstraintSpec};
use crate::value::{Bounds, Range};
use std::cmp::Ordering;
use std::sync::Arc;

/// `:range`: a range of integers, dates or datetimes, see [`Range`].
///
/// ```
/// use ash::prelude::*;
///
/// resource! {
///     pub Booking, domain: Hotel, data_layer: Ets;
///     attributes {
///         uuid_primary_key :id
///         attribute :stay, :range, public?: true, constraints: [inner_type: :date]
///     }
///     actions { defaults [:read, create: :*] }
/// }
/// # domain! { pub Hotel; resources { resource Booking } }
///
/// # fn main() -> ash::Result<()> {
/// let stay = map! { lower: "2024-05-01", upper: "2024-05-03", bounds: "[]" };
/// ash::create_input(Booking, map! { stay: stay }, ())?;
/// let on = |date: &str| Query::new(Booking).filter(expr!(range_contains(stay, type(^date, :date))));
/// assert_eq!(ash::count(on("2024-05-03"), ())?, 1);
/// assert_eq!(ash::count(on("2024-05-04"), ())?, 0);
/// # Ok(())
/// # }
/// ```
///
/// Ranges of integers and dates, and ranges with a `resolution`, are converted to the form `[)`.
pub struct RangeType;

const INNER_TYPES: [&str; 4] =
    ["Ash.Type.Date", "Ash.Type.Integer", "Ash.Type.NaiveDatetime", "Ash.Type.DateTime"];

/// The type below any new types.
pub(super) fn base_type(type_: &TypeRef) -> TypeRef {
    match type_.module().and_then(Type::new_type) {
        Some(new_type) => base_type(&new_type.subtype_of()),
        None => type_.clone(),
    }
}
fn validate_inner_type(value: Value) -> Result<Value, String> {
    let type_ = types::constraints::type_from_value(&value)
        .filter(|type_| INNER_TYPES.contains(&base_type(type_).name().as_str()));
    type_.map(Value::Type).ok_or_else(|| {
        format!(
            "expected one of [:date, :integer, :naive_datetime, :datetime], or a NewType of one \
             of them, got: {value:?}"
        )
    })
}

/// The inner type with its constraints.
fn inner(constraints: &Keyword) -> Option<(TypeRef, Keyword)> {
    let type_ = constraints.get("inner_type").and_then(types::constraints::type_from_value)?;
    Some((type_, constraints.get_keyword("inner_constraints").cloned().unwrap_or_default()))
}
type Convert = fn(&TypeRef, Value, &Keyword) -> TypeResult;

/// Converts a bound with the inner type. Infinite bounds stay infinite.
fn convert(value: Option<Value>, f: Convert, constraints: &Keyword) -> TypeResult<Option<Value>> {
    let Some(value) = value else { return Ok(None) };
    let (type_, constraints) = inner(constraints).ok_or(TypeError::Invalid)?;
    f(&type_, value, &constraints).map(Value::into_option)
}
fn convert_range(mut range: Range, f: Convert, constraints: &Keyword) -> TypeResult<Range> {
    range.lower = convert(range.lower, f, constraints)?;
    range.upper = convert(range.upper, f, constraints)?;
    Ok(range)
}
/// The constraints of the `lower` or `upper` bound.
fn bound_constraints<'a>(constraints: &'a Keyword, end: &str) -> Option<&'a Keyword> {
    constraints.get_keyword(end)
}
fn limit(constraints: &Keyword, end: &str) -> Option<Value> {
    bound_constraints(constraints, end)?.get("limit").cloned().and_then(Value::into_option)
}

/// Reads the forms of input: a range, a `{lower, upper}` tuple, or a map.
fn extract(value: Value) -> TypeResult<Range> {
    let not_a_range = || TypeError::message(error_message("is not a valid range"));
    match &value {
        Value::Range(range) => Ok((**range).clone()),
        Value::Tuple(parts) => match &parts[..] {
            [lower, upper] => Ok(Range::new(lower, upper)),
            _ => Err(not_a_range()),
        },
        Value::Map(map) => {
            let get = |name: &str| map.get_name(name).cloned().unwrap_or_default();
            let bounds = match get("bounds") {
                Value::Nil => Bounds::default(),
                bounds => bounds.as_text().and_then(Bounds::parse).ok_or_else(|| {
                    TypeError::message(error_message("bounds is not a valid bounds specifier"))
                })?,
            };
            let mut range = Range::new(get("lower"), get("upper")).with_bounds(bounds);
            range.empty = get("empty?").is_truthy();
            Ok(range)
        }
        _ => Err(not_a_range()),
    }
}
/// `:start` and `:end` name the limits, and are infinite where there is none.
fn resolve_limit(
    end: &str,
    value: Option<Value>,
    constraints: &Keyword,
) -> TypeResult<Option<Value>> {
    let name = match &value {
        Some(Value::Atom(name)) => name.as_str(),
        _ => return Ok(value),
    };
    match (end, name) {
        ("lower", "start") | ("upper", "end") => Ok(limit(constraints, end)),
        (_, "start" | "end") => Err(format!(":{name} cannot be the {end} bound").into()),
        _ => Ok(value),
    }
}
fn cast_value(value: Option<Value>, constraints: &Keyword) -> Option<Value> {
    convert(value, types::cast_input, constraints).ok().flatten()
}
/// Gives a calculated value the precision of the inner type. It can be beyond the limits of the
/// inner type.
fn normalize(value: Value, constraints: &Keyword) -> Value {
    cast_value(Some(value.clone()), constraints).unwrap_or(value)
}
/// The value after one period. `None` when there is no such value.
fn successor(value: &Value, grid: &Grid, constraints: &Keyword) -> Option<Value> {
    grid.successor(value).map(|next| normalize(next, constraints))
}

/// Whether the bounds are equal and do not both include their value. Unlike [`Range::is_empty`],
/// inverted ranges are not empty but invalid.
fn has_empty_bounds(range: &Range) -> bool {
    match (&range.lower, &range.upper) {
        (Some(lower), Some(upper)) => {
            range.bounds != Bounds::Inclusive && comparable::equal(lower, upper)
        }
        _ => false,
    }
}
/// Gives ranges with the same values the same form.
fn canonicalize(range: Range, constraints: &Keyword) -> Range {
    // Moving the bounds can hide that a range is empty, or make it empty.
    if range.empty || has_empty_bounds(&range) {
        return Range::empty();
    }
    let range = match Grid::of(constraints).filter(Grid::is_discrete) {
        Some(grid) => to_half_open(range, &grid, constraints),
        None => range,
    };
    if has_empty_bounds(&range) { Range::empty() } else { range }
}
fn to_half_open(range: Range, grid: &Grid, constraints: &Keyword) -> Range {
    if let (Some(lower), Some(upper)) = (&range.lower, &range.upper)
        && comparable::less_than(upper, lower)
    {
        return range;
    }
    let Range { lower, upper, bounds, .. } = range;
    let next = |value: Value| successor(&value, grid, constraints);
    let lower = match lower {
        Some(lower) if !bounds.lower_inclusive() => match next(lower) {
            None => return Range::empty(),
            next => next,
        },
        lower => lower,
    };
    // A range that includes the last value has no end.
    let upper = if bounds.upper_inclusive() { upper.and_then(next) } else { upper };
    let bounds = Bounds::new(lower.is_some(), false);
    Range { lower, upper, bounds, empty: false }
}

fn check_bound(end: &'static str, range: &Range, constraints: &Keyword) -> TypeResult<()> {
    let bound = bound_constraints(constraints, end).cloned().unwrap_or_default();
    let limit = limit(constraints, end);
    let error = |message: &str, vars: Keyword| {
        let bound = crate::kw! { bound: Atom::new(end) };
        Err(TypeError::detail(message, bound.merge(&vars)))
    };
    let (value, inclusive) = match end {
        "lower" => (&range.lower, range.bounds.lower_inclusive()),
        _ => (&range.upper, range.bounds.upper_inclusive()),
    };
    let Some(value) = value else {
        // An infinite bound is beyond any limit.
        return if limit.is_some() || bound.get_bool("required?") == Some(true) {
            error(error_message("range must have a %{bound} bound"), Keyword::new())
        } else {
            Ok(())
        };
    };
    if let Some(required) = bound.get_bool("inclusive?")
        && required != inclusive
    {
        let required = if required { "inclusive" } else { "exclusive" };
        return error(
            error_message("range %{bound} bound must be %{required}"),
            crate::kw! { required: required },
        );
    }
    if Grid::of(constraints).is_some_and(|grid| !grid.contains(value)) {
        return error(
            error_message(
                "range %{bound} bound must be on the grid of its resolution, %{resolution}",
            ),
            crate::kw! { resolution: constraints.fetch("resolution") },
        );
    }
    // The values between the limits are `[lower limit, upper limit)`.
    let within = |limit: &Value| match (end, comparable::compare(value, limit)) {
        ("lower", ordering) => ordering.is_ge(),
        (_, ordering) => ordering.is_lt() || (ordering.is_eq() && !inclusive),
    };
    match limit {
        Some(limit) if !within(&limit) => error(
            error_message("range %{bound} bound must be within its limit %{limit}"),
            crate::kw! { limit: limit },
        ),
        _ => Ok(()),
    }
}

fn from_embedded(value: Value, f: Convert, constraints: &Keyword) -> TypeResult<Range> {
    let invalid = || TypeError::message(error_message("is not a valid range"));
    let Value::Map(map) = &value else { return Err(invalid()) };
    let get = |name: &str| map.get(&Value::str(name));
    if map.len() == 1 && get("empty") == Some(&Value::Bool(true)) {
        return Ok(Range::empty());
    }
    match (
        get("lower"),
        get("upper"),
        get("bounds").and_then(Value::as_str).and_then(Bounds::parse),
    ) {
        (Some(lower), Some(upper), Some(bounds)) => {
            convert_range(Range::new(lower, upper).with_bounds(bounds), f, constraints)
        }
        _ => Err(invalid()),
    }
}

/// The period that contains `value`: from its start on the grid to the next one. Takes constraints
/// from [`types::init`].
pub fn period(value: Value, constraints: &Keyword) -> TypeResult<Range> {
    let invalid = || TypeError::message(error_message("is not a value of the range's inner type"));
    let value = cast_value(value.into_option(), constraints).ok_or_else(invalid)?;
    let grid = Grid::of(constraints).ok_or_else(invalid)?;
    let start = grid.floor(&value).map_or(value, |start| normalize(start, constraints));
    let end = successor(&start, &grid, constraints);
    Ok(Range::new(start, end))
}
/// The length of a period: the `resolution`, or one unit of the precision of the inner type. A
/// duration, or an integer for ranges of integers.
pub fn resolution(constraints: &Keyword) -> Value {
    match Step::of(constraints).or_else(|| Base::of(constraints).map(Base::precision)) {
        Some(step) => step.to_value(),
        None => Value::Nil,
    }
}

// Initialization of the constraints

/// Casts a limit, so that it can be compared with bounds.
fn init_limit(end: &str, constraints: &mut Keyword) -> TypeResult<()> {
    let mut bound = bound_constraints(constraints, end).cloned().unwrap_or_default();
    if let Some(limit) = limit(constraints, end) {
        let cast = cast_value(Some(limit.clone()), constraints).ok_or_else(|| {
            let message = format!("the {end} limit {limit:?} is not a value of the inner type");
            TypeError::message(message)
        })?;
        bound.put_first("limit", cast);
    }
    constraints.put_first(end, bound);
    Ok(())
}
fn cast_resolution(base: Base, resolution: &Value) -> TypeResult<Step> {
    if base == Base::Integer {
        return match resolution {
            Value::Int(step) if *step > 0 => Ok(Step::Integer(*step)),
            _ => Err(format!(
                "the resolution of an integer range is a positive integer, got: {resolution:?}"
            )
            .into()),
        };
    }
    let positive = crate::kw! { signs: Value::list([Value::atom("positive")]) };
    let duration = DurationType
        .cast_input(resolution.clone(), &Keyword::new())
        .and_then(|value| DurationType.apply_constraints(value, &positive));
    let Ok(Value::Duration(duration)) = duration else {
        let message = format!("the resolution is a positive duration, got: {resolution:?}");
        return Err(message.into());
    };
    let microseconds = grid::microseconds(&duration);
    if grid::is_calendar(&duration) {
        if microseconds != 0 {
            let message = "a resolution is in months and years, or in weeks and finer, not both";
            return Err(message.into());
        }
    } else if let Step::Duration(precision) = base.precision()
        && microseconds % grid::microseconds(&precision) != 0
    {
        return Err(format!(
            "the resolution {duration:?} is not a whole number of the inner type's precision, \
             {precision:?}"
        )
        .into());
    }
    Ok(Step::Duration(*duration))
}
fn cast_anchor(anchor: Value, step: Step, constraints: &Keyword) -> TypeResult {
    let calendar = matches!(&step, Step::Duration(step) if grid::is_calendar(step));
    if anchor.is_nil() {
        return if calendar {
            Err("a resolution in months or years needs an anchor".into())
        } else {
            Ok(anchor)
        };
    }
    let zoned = grid::zoned(&anchor);
    let given = zoned.as_ref().map_or_else(|| anchor.clone(), |(instant, _)| (*instant).into());
    let cast = cast_value(Some(given.clone()), constraints).ok_or_else(|| {
        TypeError::message(format!("the anchor {anchor:?} is not a value of the inner type"))
    })?;
    // Casting must not move the grid.
    let is_calendar_value =
        matches!(given, Value::Date(_) | Value::DateTime(_) | Value::NaiveDateTime(_));
    if is_calendar_value && given != cast || zoned.is_some() && !matches!(cast, Value::DateTime(_))
    {
        return Err(format!(
            "the anchor {anchor:?} is not a value of the inner type as it holds it, {cast:?}"
        )
        .into());
    }
    let day = match (&cast, &zoned) {
        (_, Some((instant, zone))) => grid::shown(*instant, zone).day(),
        (Value::Date(date), _) => date.day(),
        (Value::NaiveDateTime(naive), _) => naive.day(),
        (Value::DateTime(datetime), _) => datetime.date().day(),
        _ => 1,
    };
    if calendar && day > 28 {
        return Err(format!(
            "an anchor for a resolution in months or years falls on the 28th of a month or \
             earlier, got: {anchor:?}"
        )
        .into());
    }
    let (Some((instant, zone)), Step::Duration(step)) = (zoned, step) else { return Ok(cast) };
    let name = zone.iana_name().unwrap_or_default();
    if !grid::follows_wall_clock(&step) {
        return Ok(anchor);
    }
    if !calendar && grid::microseconds(&step) % grid::DAY != 0 {
        return Err(format!(
            "a resolution of a day or longer on an anchor in {name} is a whole number of days, \
             got: {step:?}"
        )
        .into());
    }
    if grid::time_is_in_a_transition(instant, &zone) {
        let time = Value::from(grid::shown(instant, &zone).time());
        return Err(format!(
            "the anchor's time of day, {time}, falls in a gap or an overlap of {name}"
        )
        .into());
    }
    Ok(anchor)
}
/// Refuses inclusivity that the form `[)` can never have.
fn check_inclusivity(constraints: &Keyword) -> TypeResult<()> {
    let inclusive =
        |end| bound_constraints(constraints, end).and_then(|bound| bound.get_bool("inclusive?"));
    let problem = match (inclusive("lower"), inclusive("upper")) {
        (Some(false), _) => ("lower", false, "lower", "inclusive"),
        (_, Some(true)) => ("upper", true, "upper", "exclusive"),
        _ => return Ok(()),
    };
    let (end, value, bound, form) = problem;
    let article = if end == "lower" { "a lower" } else { "an upper" };
    Err(format!(
        "`{end}: [inclusive?: {value}]` would refuse every range with {article} bound: a range of \
         integers or dates, or with a resolution, is cast to `[)`, so its {bound} bound is {form}"
    )
    .into())
}

impl Type for RangeType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.Range")
    }
    fn storage_type(&self, constraints: &Keyword) -> StorageType {
        let inner = inner(constraints).map_or(StorageType::Integer, |(type_, constraints)| {
            types::storage_type(&type_, &constraints)
        });
        StorageType::Range(Box::new(inner))
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        let bound = |limit: &'static str| {
            ConstraintKind::Keys(vec![
                ConstraintSpec::new(
                    "required?",
                    ConstraintKind::Bool,
                    "The range must not be infinite at this end.",
                )
                .default(false),
                ConstraintSpec::new(
                    "inclusive?",
                    ConstraintKind::Bool,
                    "`true` requires an inclusive bound, `false` an exclusive one. Infinite bounds \
                     pass either.",
                ),
                ConstraintSpec::new("limit", ConstraintKind::Any, limit),
            ])
        };
        vec![
            ConstraintSpec::new(
                "inner_type",
                ConstraintKind::Custom(ConstraintFn(validate_inner_type)),
                "The type of the bounds: `:integer`, `:date`, `:naive_datetime` or `:datetime`, or a \
                 new type of one of them, such as `:utc_datetime_usec`.",
            )
            .required(),
            ConstraintSpec::new(
                "inner_constraints",
                ConstraintKind::KeywordList,
                "Constraints of the inner type, applied to each bound, limit and anchor.",
            )
            .default(Keyword::new()),
            ConstraintSpec::new(
                "lower",
                bound("The least value the lower bound may take. Written as `:start` in input."),
                "Constraints on the lower bound.",
            )
            .default(Keyword::new()),
            ConstraintSpec::new(
                "upper",
                bound(
                    "The greatest value the upper bound may take; an inclusive bound must be below \
                     it. Written as `:end` in input.",
                ),
                "Constraints on the upper bound.",
            )
            .default(Keyword::new()),
            ConstraintSpec::new(
                "allow_empty?",
                ConstraintKind::Bool,
                "Allow an empty range, one holding no values.",
            )
            .default(false),
            ConstraintSpec::new(
                "resolution",
                ConstraintKind::Any,
                "The length of a period: a positive duration, or a positive integer for integers. \
                 The boundaries of the periods are the grid that bounds and limits must be on.",
            ),
            ConstraintSpec::new(
                "anchor",
                ConstraintKind::Any,
                "A value on the grid, aligning the periods. Without one, the grid starts at `0` or \
                 at `0001-01-01T00:00:00Z`, so weeks start on Monday. Required for a resolution in \
                 months or years. A `{datetime, \"Europe/Berlin\"}` tuple aligns periods of a day or \
                 longer to the wall clock of that timezone.",
            ),
        ]
    }
    fn init(&self, mut constraints: Keyword) -> TypeResult<Keyword> {
        let (type_, of_inner) = inner(&constraints).ok_or(TypeError::Invalid)?;
        let of_inner = types::init(&type_, of_inner)?;
        constraints.put_first("inner_type", type_).put_first("inner_constraints", of_inner);
        init_limit("lower", &mut constraints)?;
        init_limit("upper", &mut constraints)?;

        let base = Base::of(&constraints).ok_or(TypeError::Invalid)?;
        let anchor = constraints.fetch("anchor");
        match constraints.fetch("resolution") {
            Value::Nil if !anchor.is_nil() => return Err("an anchor needs a resolution".into()),
            Value::Nil => {}
            resolution => {
                let step = cast_resolution(base, &resolution)?;
                let anchor = cast_anchor(anchor, step, &constraints)?;
                constraints.put_first("resolution", step.to_value());
                if !anchor.is_nil() {
                    constraints.put_first("anchor", anchor);
                }
            }
        }
        let grid = Grid::of(&constraints).ok_or(TypeError::Invalid)?;
        for end in ["lower", "upper"] {
            if let Some(limit) = limit(&constraints, end)
                && !grid.contains(&limit)
            {
                let message = format!("the {end} limit {limit:?} is not on the resolution's grid");
                return Err(message.into());
            }
        }
        if grid.is_discrete() {
            check_inclusivity(&constraints)?;
        }
        Ok(constraints)
    }
    fn referenced_types(&self, constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
        let via = Value::tuple([Value::atom("inner_type_of"), Value::atom("range")]);
        inner(constraints)
            .map(|(type_, constraints)| (type_, constraints, via))
            .into_iter()
            .collect()
    }
    fn type_parameter(&self, constraints: &Keyword) -> Option<(TypeRef, Keyword)> {
        inner(constraints)
    }
    fn with_type_parameter(&self, constraints: Keyword, parameter: (TypeRef, Keyword)) -> Keyword {
        constraints.with("inner_type", parameter.0).with("inner_constraints", parameter.1)
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Range(_))
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let range = match value {
            Value::Nil => return Ok(Value::Nil),
            Value::Range(range) => Arc::unwrap_or_clone(range),
            _ => return Err(error_message("is not a valid range").into()),
        };
        let check_empty = |range: Range| match constraints.get_bool("allow_empty?") {
            Some(true) => Ok(range.into()),
            _ => Err("range must not be empty".into()),
        };
        if range.empty {
            return check_empty(range);
        }
        let range = convert_range(range, types::apply_constraints, constraints)?;
        if let (Some(lower), Some(upper)) = (&range.lower, &range.upper)
            && comparable::compare(lower, upper) == Ordering::Greater
        {
            return Err("range lower bound must not be greater than upper bound".into());
        }
        let range = canonicalize(range, constraints);
        check_bound("lower", &range, constraints)?;
        check_bound("upper", &range, constraints)?;
        if range.empty { check_empty(range) } else { Ok(range.into()) }
    }
    /// Accepts ranges, `{lower, upper}` tuples, and maps with `lower`, `upper` and `bounds`.
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let mut range = extract(value)?;
        range.lower = resolve_limit("lower", range.lower, constraints)?;
        range.upper = resolve_limit("upper", range.upper, constraints)?;
        let range = convert_range(range, types::cast_input, constraints)?;
        Ok(canonicalize(range, constraints).into())
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let range = convert_range(extract(value)?, types::cast_stored, constraints)?;
        Ok(canonicalize(range, constraints).into())
    }
    fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil => Ok(value),
            Value::Range(range) if range.empty => Ok(Range::empty().into()),
            Value::Range(range) => {
                let range = Arc::unwrap_or_clone(range);
                convert_range(range, types::dump_to_native, constraints).map(Value::from)
            }
            _ => Err(TypeError::Invalid),
        }
    }
    /// A map with the string keys `lower`, `upper` and `bounds`, or only `empty`.
    fn dump_to_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let range = match value {
            Value::Nil => return Ok(value),
            Value::Range(range) => Arc::unwrap_or_clone(range),
            _ => return Err(TypeError::Invalid),
        };
        if range.empty {
            return Ok(crate::map! { ("empty"): true }.into());
        }
        let bounds = range.bounds.as_str();
        let range = convert_range(range, types::dump_to_embedded, constraints)?;
        Ok(crate::map! {
            ("lower"): range.lower,
            ("upper"): range.upper,
            ("bounds"): bounds,
        }
        .into())
    }
    fn cast_from_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let range = from_embedded(value, types::cast_from_embedded, constraints)?;
        Ok(canonicalize(range, constraints).into())
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let range = from_embedded(value, types::cast_from_untrusted_embedded, constraints)?;
        self.apply_constraints(range.into(), constraints)
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let (type_, of_inner) = inner(constraints)?;
        let bound = types::generator(&type_, &of_inner)?;
        let constraints = constraints.clone();
        Some(Gen::new(move |rng| {
            let (a, b) = (bound.generate(rng), bound.generate(rng));
            let (lower, upper) = if comparable::less_or_equal(&a, &b) { (a, b) } else { (b, a) };
            let range = Value::from(Range::new(lower.clone(), upper));
            // Equal bounds are common for dates and times, and grids are rarely hit by chance.
            match RangeType.apply_constraints(range.clone(), &constraints) {
                Ok(range) => range,
                Err(_) => period(lower, &constraints).map_or(range, Value::from),
            }
        }))
    }
}
