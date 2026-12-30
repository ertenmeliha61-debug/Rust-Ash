//! Comparison of values as Ash sees it (`Comp`): numbers of any kind compare by value, dates and
//! times chronologically, case insensitive strings without case.
//!
//! This is not the ordering of [`Value`] itself ([`Ord`]), which is consistent with `==` and does
//! not treat values of different kinds as equal.

use crate::error::{AshError, Result};
use crate::process::with_stack_for_value;
use crate::value::{CiString, Record, StructValue, decimal, keyword_items, lowercase};
use crate::{Atom, Value};
use indexmap::IndexMap;
use parking_lot::RwLock;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::LazyLock;

pub type Comparator = fn(&Value, &Value) -> Ordering;

static COMPARATORS: LazyLock<RwLock<HashMap<(Atom, Atom), Comparator>>> =
    LazyLock::new(Default::default);

/// Defines how a custom struct ([`Value::Struct`]) compares with another kind of value
/// (`defcomparable`), in both directions. `right` is the name of a struct, a kind of value such as
/// `integer` (see [`Value::kind`]), or `any` for everything without a comparator of its own.
pub fn register(left: impl Into<Atom>, right: impl Into<Atom>, comparator: Comparator) {
    COMPARATORS.write().insert((left.into(), right.into()), comparator);
}
fn kind(value: &Value) -> Atom {
    match value {
        Value::Struct(value) => value.name,
        value => Atom::new(value.kind()),
    }
}
/// Uses a comparator for the exact kinds, or one that compares with anything.
fn compare_custom(left: &Value, right: &Value) -> Option<Ordering> {
    let comparators = COMPARATORS.read();
    if comparators.is_empty() {
        return None;
    }
    let (left_kind, right_kind) = (kind(left), kind(right));
    let find = |left, right| comparators.get(&(left, right)).copied();
    let any = crate::atom!("any");
    let (comparator, reverse) = find(left_kind, right_kind)
        .map(|found| (found, false))
        .or_else(|| find(right_kind, left_kind).map(|found| (found, true)))
        .or_else(|| find(left_kind, any).map(|found| (found, false)))
        .or_else(|| find(right_kind, any).map(|found| (found, true)))?;
    drop(comparators);
    Some(if reverse { comparator(right, left).reverse() } else { comparator(left, right) })
}

/// Compares two values. Values that [`try_compare`] can not compare are compared by their
/// [`Ord`] implementation, so use that one when the values come from attributes.
pub fn compare(left: &Value, right: &Value) -> Ordering {
    try_compare(left, right).unwrap_or_else(|_| left.cmp(right))
}

/// Compares two values. Encrypted values that are not decrypted, and hashes of different types,
/// can not be compared.
pub fn try_compare(left: &Value, right: &Value) -> Result<Ordering> {
    use Value::*;
    match left {
        List(_) | Tuple(_) | Map(_) | Keyword(_) | Record(_) | Struct(_) | Union(_) => {
            with_stack_for_value(|| compare_parts(left, right))
        }
        _ => compare_parts(left, right),
    }
}
fn compare_parts(left: &Value, right: &Value) -> Result<Ordering> {
    use Value::*;
    if matches!((left, right), (Struct(_), _) | (_, Struct(_)))
        && let Some(ordering) = compare_custom(left, right)
    {
        return Ok(ordering);
    }
    Ok(match (left, right) {
        (Encrypted(_), _) | (_, Encrypted(_)) => {
            return Err(AshError::unknown(
                "Cannot compare a value that is not decrypted. Decrypt it with \
                 `Ash.Encrypted.decrypt/1`, or set `decrypt?: true`.",
            ));
        }
        (Hmac(left), right) => left.compare(right)?,
        (left, Hmac(right)) => right.compare(left)?.reverse(),
        (Int(a), Int(b)) => a.cmp(b),
        (Int(_) | Float(_), Int(_) | Float(_)) => left.loose_cmp(right),
        (Decimal(_), Decimal(_) | Int(_) | Float(_)) | (Int(_) | Float(_), Decimal(_)) => {
            match (decimal::from_number(left), decimal::from_number(right)) {
                (Some(left), Some(right)) => left.cmp(&right),
                _ => left.cmp(right),
            }
        }
        (Decimal(a), Str(b)) => match decimal::parse(b) {
            Some(b) => (**a).cmp(&b),
            None => left.cmp(right),
        },
        (Str(_), Decimal(_)) => try_compare(right, left)?.reverse(),
        (Str(a), CiString(b)) => compare_ci(a, b),
        (CiString(a), Str(b)) => compare_ci(b, a).reverse(),
        (Binary(a), CiString(b)) => {
            lowercase_bytes(a).as_slice().cmp(b.to_comparable_string().as_bytes())
        }
        (CiString(_), Binary(_)) => try_compare(right, left)?.reverse(),
        // Atoms compare with strings by their text, where `nil` is empty.
        (Str(a), Atom(_) | Bool(_) | Nil | Type(_) | Resource(_) | Domain(_)) => {
            (**a).cmp(right.to_string().as_str())
        }
        (Binary(a), Atom(_) | Bool(_) | Nil | Type(_) | Resource(_) | Domain(_)) => {
            (**a).cmp(right.to_string().as_bytes())
        }
        (Atom(_) | Bool(_) | Nil | Type(_) | Resource(_) | Domain(_), Str(_) | Binary(_)) => {
            try_compare(right, left)?.reverse()
        }
        (Duration(a), Duration(b)) => a.compare(b),
        (Range(a), Range(b)) => a.compare(b),
        (List(a), List(b)) => compare_lists(a, b)?,
        (Tuple(a), Tuple(b)) => a.len().cmp(&b.len()).then(compare_lists(a, b)?),
        (List(items), Keyword(pairs)) => compare_lists(items, &keyword_items(pairs))?,
        (Keyword(pairs), List(items)) => compare_lists(&keyword_items(pairs), items)?,
        (Keyword(a), Keyword(b)) => {
            for ((left_key, left), (right_key, right)) in a.iter().zip(b.iter()) {
                match left_key.cmp(right_key).then(try_compare(left, right)?) {
                    Ordering::Equal => {}
                    other => return Ok(other),
                }
            }
            a.len().cmp(&b.len())
        }
        (Map(a), Map(b)) => {
            if a.len() != b.len() {
                return Ok(a.len().cmp(&b.len()));
            }
            match compare_all(a.keys().zip(b.keys()))? {
                Ordering::Equal => compare_all(a.values().zip(b.values()))?,
                other => other,
            }
        }
        (Record(a), Record(b)) if a.resource == b.resource => compare_records(a, b)?,
        (Struct(a), Struct(b)) if a.name == b.name => compare_structs(a, b)?,
        (Union(a), Union(b)) => {
            a.type_name.cmp(&b.type_name).then(try_compare(&a.value, &b.value)?)
        }
        _ => left.loose_cmp(right),
    })
}

/// Lowercases the text in bytes that are not completely text.
fn lowercase_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.extend(lowercase(chunk.valid()).bytes());
        out.extend(chunk.invalid());
    }
    out
}
fn compare_ci(left: &str, right: &CiString) -> Ordering {
    lowercase(left).cmp(&right.to_comparable_string())
}
fn compare_all<'a>(pairs: impl Iterator<Item = (&'a Value, &'a Value)>) -> Result<Ordering> {
    for (left, right) in pairs {
        match try_compare(left, right)? {
            Ordering::Equal => {}
            other => return Ok(other),
        }
    }
    Ok(Ordering::Equal)
}
/// Item by item; when one list is the start of the other, the shorter one is less.
fn compare_lists(left: &[Value], right: &[Value]) -> Result<Ordering> {
    Ok(compare_all(left.iter().zip(right))?.then(left.len().cmp(&right.len())))
}
fn compare_records(left: &Record, right: &Record) -> Result<Ordering> {
    compare_fields(&left.fields, &right.fields)
}
fn compare_structs(left: &StructValue, right: &StructValue) -> Result<Ordering> {
    compare_fields(&left.fields, &right.fields)
}
fn compare_fields(left: &IndexMap<Atom, Value>, right: &IndexMap<Atom, Value>) -> Result<Ordering> {
    if left.len() != right.len() {
        return Ok(left.len().cmp(&right.len()));
    }
    let mut keys: Vec<(Atom, Atom)> = left.keys().copied().zip(right.keys().copied()).collect();
    if keys.iter().any(|(a, b)| a != b) {
        let (mut left, mut right): (Vec<Atom>, Vec<Atom>) = keys.into_iter().unzip();
        left.sort();
        right.sort();
        match left.cmp(&right) {
            Ordering::Equal => keys = left.into_iter().zip(right).collect(),
            other => return Ok(other),
        }
    } else {
        keys.sort();
    }
    compare_all(keys.iter().map(|(key, _)| (&left[key], &right[key])))
}

/// Whether two values are equal. Fails for values that can not be compared.
pub fn try_equal(left: &Value, right: &Value) -> Result<bool> {
    try_compare(left, right).map(Ordering::is_eq)
}
/// Whether a value is one of `items`. Fails for values that can not be compared.
pub fn try_contains(items: &[Value], value: &Value) -> Result<bool> {
    for item in items {
        if try_equal(item, value)? {
            return Ok(true);
        }
    }
    Ok(false)
}
pub fn equal(left: &Value, right: &Value) -> bool {
    compare(left, right).is_eq()
}
pub fn less_than(left: &Value, right: &Value) -> bool {
    compare(left, right).is_lt()
}
pub fn less_or_equal(left: &Value, right: &Value) -> bool {
    compare(left, right).is_le()
}
pub fn greater_than(left: &Value, right: &Value) -> bool {
    compare(left, right).is_gt()
}
pub fn greater_or_equal(left: &Value, right: &Value) -> bool {
    compare(left, right).is_ge()
}
/// The greater value, or `left` when they are equal.
pub fn max<'a>(left: &'a Value, right: &'a Value) -> &'a Value {
    if less_than(left, right) { right } else { left }
}
/// The smaller value, or `left` when they are equal.
pub fn min<'a>(left: &'a Value, right: &'a Value) -> &'a Value {
    if greater_than(left, right) { right } else { left }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::{Duration, StructValue};
    use crate::{kw, list, map};

    fn check(left: impl Into<Value>, right: impl Into<Value>, expected: Ordering) {
        let (left, right) = (left.into(), right.into());
        assert_eq!(compare(&left, &right), expected, "{left:?} <=> {right:?}");
        assert_eq!(compare(&right, &left), expected.reverse(), "{right:?} <=> {left:?}");
    }
    fn d(text: &str) -> Value {
        Value::decimal(decimal::parse(text).unwrap())
    }

    #[test]
    fn numbers_compare_by_value() {
        check(1, 1.0, Ordering::Equal);
        check(d("1.0"), 1, Ordering::Equal);
        check(d("1.0"), d("1"), Ordering::Equal);
        check(d("1"), "1", Ordering::Equal);
        check(d("1.5"), 1.5, Ordering::Equal);
        check(d("1.5"), 1.0, Ordering::Greater);
        check(d("0.5"), 1.0, Ordering::Less);
        check(1, 2.0, Ordering::Less);
    }

    #[test]
    fn strings_and_atoms() {
        check(CiString::new("Hello"), "hello", Ordering::Equal);
        check(CiString::new("Hello"), CiString::new("hELLO"), Ordering::Equal);
        check("a", "a", Ordering::Equal);
        check("a", Atom::new("a"), Ordering::Equal);
        check("a", Atom::new("b"), Ordering::Less);
        check("", Value::Nil, Ordering::Equal);
        check(1, Atom::new("a"), Ordering::Less);
        // Values without a comparator of their own have some order
        check(CiString::new("a"), d("1"), Ordering::Less);
    }

    #[test]
    fn containers_compare_their_items() {
        check(list![1, d("2.0")], list![1.0, 2], Ordering::Equal);
        check(list![1, 2], list![1, 2, 0], Ordering::Less);
        check(list![2], list![1, 2], Ordering::Greater);
        check(Value::tuple([2]), Value::tuple([1, 1]), Ordering::Less);
        check(map! { a: 1 }, map! { a: 1.0 }, Ordering::Equal);
        check(map! { a: 5 }, map! { b: 1 }, Ordering::Less);
        check(map! { a: 5 }, map! { a: 1, b: 1 }, Ordering::Less);
        check(kw! { a: 1 }, kw! { a: d("1.0") }, Ordering::Equal);
        let struct_ = |value: Value| {
            let mut out = StructValue::new("ComparableTest.Plain");
            out.fields.insert(Atom::new("value"), value);
            out
        };
        check(struct_(1.into()), struct_(1.0.into()), Ordering::Equal);
        check(struct_(1.into()), struct_(2.into()), Ordering::Less);
    }

    #[test]
    fn dates_and_times() {
        let date = |text: &str| Value::Date(text.parse().unwrap());
        check(date("2020-01-01"), date("2020-01-01"), Ordering::Equal);
        check(date("2020-01-01"), date("2020-01-02"), Ordering::Less);
        let at = |text: &str| Value::DateTime(text.parse().unwrap());
        check(at("2020-01-01T00:00:00Z"), at("2026-01-01T00:00:00Z"), Ordering::Less);
        check(at("2020-01-01T00:00:00.000000Z"), at("2020-01-01T00:00:00Z"), Ordering::Equal);
    }

    #[test]
    fn durations_and_ranges() {
        let of = |amount, unit| Duration::of(amount, unit).unwrap();
        check(of(60, "minute"), of(1, "hour"), Ordering::Equal);
        check(of(25, "hour"), of(1, "day"), Ordering::Greater);
        let range = |lower, upper| crate::value::Range::new(lower, upper);
        check(range(1, 9), range(5, 9), Ordering::Less);
        check(range(5, 5), range(1, 9), Ordering::Less);
    }

    #[test]
    fn encrypted_values_can_not_be_compared() {
        let encrypted = Value::from(crate::value::Encrypted {
            ciphertext: b"x".to_vec(),
            constraints: Default::default(),
        });
        for (left, right) in [(encrypted.clone(), "x".into()), ("x".into(), encrypted)] {
            let error = try_compare(&left, &right).unwrap_err();
            let message = error.message_text();
            assert!(message.contains("Cannot compare a value that is not decrypted"), "{message}");
        }
    }

    #[test]
    fn custom_comparators() {
        let wrap = |name: &str, value: Value| {
            let mut out = StructValue::new(name);
            out.fields.insert(Atom::new("value"), value);
            out
        };
        register("ComparableTest.Wildcard", "any", |left, right| {
            compare(&left.field("value"), right)
        });
        register("ComparableTest.Wildcard", "ComparableTest.Specific", |_, _| Ordering::Equal);
        let wildcard = |value: i32| wrap("ComparableTest.Wildcard", value.into());
        let day = Value::from(chrono::NaiveDate::from_ymd_opt(2026, 12, 3).unwrap());
        check(wrap("ComparableTest.Wildcard", day.clone()), day, Ordering::Equal);
        check(wildcard(1), 1, Ordering::Equal);
        check(wildcard(1), 2, Ordering::Less);
        check(wildcard(1), wrap("ComparableTest.Specific", 2.into()), Ordering::Equal);
    }

    #[test]
    fn min_and_max() {
        let (one, two) = (Value::from(1), Value::from(2.0));
        assert_eq!((max(&one, &two), min(&one, &two)), (&two, &one));
        let float = Value::from(1.0);
        assert_eq!((max(&one, &float), min(&float, &one)), (&one, &float));
    }
}
