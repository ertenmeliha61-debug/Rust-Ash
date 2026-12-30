use super::*;
use crate::config::{self, LengthCount};
use crate::generator::Gen;
use crate::gettext::error_message;
use crate::types::{Atomic, ConstraintKind, ConstraintSpec};
use crate::value::{Casing, CiString, lowercase};
use rand::Rng;
use rand::rngs::StdRng;
use unicode_segmentation::UnicodeSegmentation;

/// `:string`. Trimmed, and `nil` when blank, unless the constraints say otherwise.
pub struct StringType;
/// `:ci_string`: a string that is compared without regard to case, see [`CiString`].
pub struct CiStringType;

/// The length of a string in the given unit.
pub fn string_length(text: &str, count: LengthCount) -> usize {
    match count {
        LengthCount::Graphemes => text.graphemes(true).count(),
        LengthCount::Codepoints => text.chars().count(),
        LengthCount::Bytes => text.len(),
    }
}
fn explicit_count(constraints: &Keyword) -> Option<LengthCount> {
    match constraints.get("length_count")?.as_text()? {
        "graphemes" => Some(LengthCount::Graphemes),
        "codepoints" => Some(LengthCount::Codepoints),
        "bytes" => Some(LengthCount::Bytes),
        _ => None,
    }
}
fn length_count(constraints: &Keyword) -> LengthCount {
    explicit_count(constraints).unwrap_or_else(|| config::get().default_string_length_count)
}
/// The minimum and maximum length.
fn limits(constraints: &Keyword) -> (Option<i128>, Option<i128>) {
    (constraints.get_int("min_length"), constraints.get_int("max_length"))
}

const TOO_LONG: &str = error_message("length must be less than or equal to %{max}");
const TOO_SHORT: &str = error_message("length must be greater than or equal to %{min}");

fn constraint_specs() -> Vec<ConstraintSpec> {
    let units = ["graphemes", "codepoints", "bytes"].map(Value::atom).to_vec();
    vec![
        ConstraintSpec::new(
            "max_length",
            ConstraintKind::NonNegInteger,
            "Enforces a maximum length on the value",
        ),
        ConstraintSpec::new(
            "min_length",
            ConstraintKind::NonNegInteger,
            "Enforces a minimum length on the value",
        ),
        ConstraintSpec::new(
            "length_count",
            ConstraintKind::OneOf(units),
            "The unit used by `min_length` and `max_length`: `:graphemes`, `:codepoints` or \
             `:bytes`. Defaults to `default_string_length_count` of the configuration. A single \
             grapheme can contain any number of codepoints, so prefer the other units for limits \
             on the size of a value.",
        ),
        ConstraintSpec::new(
            "match",
            ConstraintKind::Regex,
            "Enforces that the string matches a passed in regex",
        ),
        ConstraintSpec::new("trim?", ConstraintKind::Bool, "Trims the value.").default(true),
        ConstraintSpec::new(
            "allow_empty?",
            ConstraintKind::Bool,
            "If false, the value is set to `nil` if it's empty.",
        )
        .default(false),
    ]
}

/// Trims and validates a string. `None` when it is blank and must not be.
fn apply(text: &str, constraints: &Keyword, always_match: bool) -> TypeResult<Option<String>> {
    let trim = constraints.get_bool("trim?").unwrap_or(true);
    let allow_empty = constraints.get_bool("allow_empty?").unwrap_or(false);
    let trimmed = text.trim();
    if trimmed.is_empty() && !allow_empty {
        return Ok(None);
    }
    let text = if trim { trimmed } else { text };

    let (min, max) = limits(constraints);
    let length = match (min, max) {
        (None, None) => 0,
        _ => string_length(text, length_count(constraints)) as i128,
    };
    let has_length = min.is_none_or(|min| length >= min) && max.is_none_or(|max| length <= max);
    let mut errors = vec![];
    // The error of the last constraint comes first.
    for (name, limit) in constraints.iter().rev() {
        match (name.as_str(), limit) {
            ("max_length", Value::Int(max)) if length > *max => {
                errors.push(detail(TOO_LONG, crate::kw! { max: *max }));
            }
            ("min_length", Value::Int(min)) if length < *min => {
                errors.push(detail(TOO_SHORT, crate::kw! { min: *min }));
            }
            // The regex of a string does not run when its length is wrong.
            ("match", pattern)
                if (always_match || has_length) && !matches_pattern(text, pattern) =>
            {
                let regex = match pattern {
                    Value::Str(source) => format!("~r/{source}/"),
                    regex => format!("{regex:?}"),
                };
                errors.push(detail(
                    error_message("must match the pattern %{regex}"),
                    crate::kw! { regex: regex },
                ));
            }
            _ => {}
        }
    }
    if errors.is_empty() { Ok(Some(text.to_owned())) } else { Err(TypeError::Details(errors)) }
}
/// Patterns are compiled when the constraints are initialized; sources are supported for
/// constraints that were not.
fn matches_pattern(text: &str, pattern: &Value) -> bool {
    match pattern {
        Value::Regex(regex) => regex.0.is_match(text),
        Value::Str(source) => regex::Regex::new(source).is_ok_and(|regex| regex.is_match(text)),
        _ => true,
    }
}
fn to_text(value: Value) -> TypeResult {
    match value {
        Value::Nil | Value::Str(_) => Ok(value),
        Value::Binary(bytes) => {
            std::str::from_utf8(&bytes).map(Value::str).map_err(|_| TypeError::Invalid)
        }
        _ => Err(TypeError::Invalid),
    }
}
/// Generates strings that satisfy the length constraints, also after trimming.
fn text_generator(constraints: &Keyword) -> impl Fn(&mut StdRng) -> String + Send + Sync + 'static {
    let count = length_count(constraints);
    let trim = constraints.get_bool("trim?").unwrap_or(false);
    let (min, max) = limits(constraints);
    let limit = |limit: Option<i128>| limit.and_then(|limit| usize::try_from(limit).ok());
    let min = limit(min).unwrap_or(0);
    let max = limit(max).unwrap_or(min + 20).max(min);
    // Every character is one byte, codepoint and grapheme, except for some of these.
    const WIDE: [char; 6] = ['é', 'ß', 'Ж', '中', '한', '😀'];
    move |rng| loop {
        let length = rng.random_range(min..=max);
        let text: String = (0..length)
            .map(|_| match rng.random_range(0..20) {
                0 if count != LengthCount::Bytes => WIDE[rng.random_range(0..WIDE.len())],
                1 => ' ',
                _ => char::from(rng.random_range(b'!'..=b'~')),
            })
            .collect();
        let checked = if trim { text.trim() } else { &text };
        if string_length(checked, count) >= min {
            return text;
        }
    }
}

impl Type for StringType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.String")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::String
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        constraint_specs()
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::Str(_))
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value.as_str() {
            Some(text) => apply(text, constraints, false).map(Value::from),
            None => Ok(value),
        }
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil => Ok(Value::Nil),
            Value::CiString(text) => Ok(Value::str(text.as_str())),
            value if is_atom(&value) => Ok(value.to_string().into()),
            value => to_text(value),
        }
    }
    /// Converts anything that has an obvious text.
    fn coerce(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if let Ok(value) = self.cast_input(value.clone(), constraints) {
            return Ok(value);
        }
        value.to_text().map(Value::from).ok_or_else(|| "could not be coerced".into())
    }
    fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        to_text(value)
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_stored(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        to_text(value)
    }
    fn cast_atomic(&self, value: Expr, constraints: &Keyword) -> TypeResult<Atomic> {
        if let Some(value) = value.to_value() {
            return self.cast_input(value, constraints).map(|v| Atomic::Atomic(Expr::Value(v)));
        }
        if constraints.get("match").is_some_and(|pattern| !pattern.is_nil()) {
            return Ok(Atomic::NotAtomic(
                "cannot use the `match` string constraint atomically with an expression".into(),
            ));
        }
        if limits(constraints) != (None, None)
            && explicit_count(constraints) == Some(LengthCount::Graphemes)
        {
            return Ok(Atomic::NotAtomic(
                "cannot count graphemes atomically with an expression. Set `length_count: \
                 :codepoints` or `length_count: :bytes`, or provide a literal value"
                    .into(),
            ));
        }
        let value = if constraints.get_bool("trim?") == Some(true) {
            Expr::call("string_trim", vec![value])
        } else {
            value
        };
        Ok(Atomic::Atomic(if constraints.get_bool("allow_empty?") == Some(true) {
            value
        } else {
            let empty = value.clone().eq("");
            Expr::call("if", vec![empty, Expr::Value(Value::Nil), value])
        }))
    }
    fn apply_atomic_constraints(&self, value: Expr, constraints: &Keyword) -> TypeResult<Expr> {
        if let Some(value) = value.to_value() {
            return self.apply_constraints(value, constraints).map(Expr::Value);
        }
        // Without an explicit unit, count like the data layer does.
        let count = explicit_count(constraints).or_else(|| {
            Some(config::get().default_string_length_count)
                .filter(|count| *count != LengthCount::Graphemes)
        });
        let mut args = vec![value.clone()];
        args.extend(count.map(|count| {
            Expr::Value(Value::atom(match count {
                LengthCount::Graphemes => "graphemes",
                LengthCount::Codepoints => "codepoints",
                LengthCount::Bytes => "bytes",
            }))
        }));
        let length = Expr::call("string_length", args);
        let (min, max) = limits(constraints);
        let mut checked = value;
        if let Some(max) = max {
            let too_long = Expr::op(">", length.clone(), max);
            checked = error_if(too_long, TOO_LONG, crate::map! { max: max }, checked);
        }
        if let Some(min) = min {
            let too_short = Expr::op("<", length, min);
            checked = error_if(too_short, TOO_SHORT, crate::map! { min: min }, checked);
        }
        Ok(checked)
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let text = text_generator(constraints);
        Some(Gen::new(move |rng| text(rng).into()))
    }
}

fn casing(constraints: &Keyword) -> Option<Casing> {
    match constraints.get("casing")?.as_text()? {
        "lower" => Some(Casing::Lower),
        "upper" => Some(Casing::Upper),
        _ => None,
    }
}

impl Type for CiStringType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.CiString")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::CiString
    }
    fn acts_as(&self, _constraints: &Keyword) -> Option<TypeRef> {
        Some(StringType::type_ref())
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        let mut specs = constraint_specs();
        let casings = vec![Value::atom("upper"), Value::atom("lower"), Value::Nil];
        specs.push(
            ConstraintSpec::new(
                "casing",
                ConstraintKind::OneOf(casings),
                "Lowercases or uppercases the value, fully discarding case information. When not \
                 set, the value keeps its case in the data layer, and is only compared without it.",
            )
            .default(Value::Nil),
        );
        specs
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        matches!(value, Value::CiString(_))
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let Some(text) = value.as_str() else { return Ok(value) };
        let casing = casing(constraints);
        let folded = CiString::with_case(text, casing);
        Ok(apply(folded.as_str(), constraints, true)?
            .map(|text| CiString::with_case(text, casing))
            .into())
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil | Value::CiString(_) => Ok(value),
            value => match to_text(value)? {
                Value::Str(text) => Ok(Value::ci_string(&*text)),
                _ => Err(TypeError::Invalid),
            },
        }
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_stored(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match value {
            Value::CiString(text) => Ok(Value::str(text.as_str())),
            value => to_text(value),
        }
    }
    fn cast_atomic(&self, value: Expr, _constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(value))
    }
    fn equal(&self, left: &Value, right: &Value, _constraints: &Keyword) -> bool {
        match (left.as_str(), right.as_str()) {
            (Some(left), Some(right)) => lowercase(left) == lowercase(right),
            _ => left == right,
        }
    }
    fn simple_equality(&self) -> bool {
        false
    }
    fn simple_equality_comparable(&self) -> bool {
        true
    }
    fn to_simple_equality_comparable(&self, value: Value) -> Option<Value> {
        Some(match value.as_str() {
            Some(text) => lowercase(text).into(),
            None => value,
        })
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let casing = casing(constraints);
        let text = text_generator(constraints);
        Some(Gen::new(move |rng| CiString::with_case(text(rng), casing).into()))
    }
}
