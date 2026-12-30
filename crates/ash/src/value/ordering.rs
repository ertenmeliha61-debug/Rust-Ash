//! Total ordering (Erlang term order), strict equality and hashing.

use super::{CiString, FunctionValue, Opaque, Record, RegexValue, StructValue, Value, Vector};
use crate::process::with_stack_for_value;
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};

/// The position of each kind of value in term order: numbers < atoms < functions < tuples < maps
/// and structs < lists < strings. `nil` and booleans are atoms.
fn rank(value: &Value) -> u8 {
    use Value::*;
    match value {
        Int(_) | Float(_) => 0,
        Nil | Bool(_) | Atom(_) | Type(_) | Resource(_) | Domain(_) => 1,
        Function(_) => 2,
        Tuple(_) => 3,
        CiString(_) => 4,
        Decimal(_) => 5,
        Date(_) => 6,
        Time(_) => 7,
        NaiveDateTime(_) => 8,
        DateTime(_) => 9,
        Duration(_) => 10,
        Map(_) => 11,
        Record(_) => 12,
        Struct(_) => 13,
        Union(_) => 14,
        Range(_) => 15,
        Vector(_) => 16,
        Encrypted(_) => 17,
        Hmac(_) => 18,
        File(_) => 19,
        Regex(_) => 20,
        Expr(_) => 21,
        NotLoaded(_) => 22,
        ForbiddenField(_) => 23,
        Opaque(_) => 24,
        List(_) => 25,
        Keyword(_) => 26,
        Str(_) => 27,
        Binary(_) => 28,
    }
}

/// The ranks of maps and structs.
const STRUCTS: std::ops::RangeInclusive<u8> = 4..=24;

fn atom_text(value: &Value) -> String {
    match value {
        Value::Nil => "nil".into(),
        Value::Bool(b) => b.to_string(),
        Value::Atom(a) => a.to_string(),
        Value::Type(t) => t.name().to_string(),
        Value::Resource(r) => r.name().to_string(),
        Value::Domain(d) => d.name().to_string(),
        _ => unreachable!("not an atom"),
    }
}
fn atom_kind(value: &Value) -> u8 {
    match value {
        Value::Nil => 0,
        Value::Bool(_) => 1,
        Value::Atom(_) => 2,
        Value::Type(_) => 3,
        Value::Resource(_) => 4,
        _ => 5,
    }
}

/// The names of the fields of the structs that have a kind of their own, sorted.
fn builtin_fields(value: &Value) -> Option<&'static [&'static str]> {
    Some(match value {
        Value::CiString(_) => &["__struct__", "case", "casted?", "string"],
        Value::Decimal(_) => &["__struct__", "coef", "exp", "sign"],
        Value::Date(_) => &["__struct__", "calendar", "day", "month", "year"],
        Value::Time(_) => &["__struct__", "calendar", "hour", "microsecond", "minute", "second"],
        Value::NaiveDateTime(_) => &[
            "__struct__",
            "calendar",
            "day",
            "hour",
            "microsecond",
            "minute",
            "month",
            "second",
            "year",
        ],
        Value::DateTime(_) => &[
            "__struct__",
            "calendar",
            "day",
            "hour",
            "microsecond",
            "minute",
            "month",
            "second",
            "std_offset",
            "time_zone",
            "utc_offset",
            "year",
            "zone_abbr",
        ],
        Value::Duration(_) => &[
            "__struct__",
            "day",
            "hour",
            "microsecond",
            "minute",
            "month",
            "second",
            "week",
            "year",
        ],
        Value::Union(_) => &["__struct__", "type", "value"],
        Value::Range(_) => &["__struct__", "bounds", "empty?", "lower", "upper"],
        Value::Vector(_) => &["__struct__", "data", "dimensions"],
        Value::Encrypted(_) => &["__struct__", "ciphertext", "constraints"],
        Value::Hmac(_) => &["__struct__", "constraints", "hash"],
        Value::File(_) => &["__struct__", "implementation", "source"],
        Value::Regex(_) => &["__struct__", "opts", "re_pattern", "source"],
        Value::NotLoaded(_) => &["__struct__", "field", "resource", "type"],
        Value::ForbiddenField(_) => &["__struct__", "field", "original_value", "type"],
        _ => return None,
    })
}
/// What every record has next to its fields.
const RECORD_FIELDS: [&str; 7] = [
    "__lateral_join_source__",
    "__meta__",
    "__metadata__",
    "__order__",
    "__struct__",
    "aggregates",
    "calculations",
];
/// The number of entries of a map or struct, and its keys.
fn keys(value: &Value) -> Option<(usize, Vec<Value>)> {
    let atoms = |names: &[&str]| names.iter().map(|name| Value::atom(*name)).collect::<Vec<_>>();
    let mut keys = match value {
        Value::Map(map) => map.keys().cloned().collect(),
        Value::Record(record) => {
            let mut keys = atoms(&RECORD_FIELDS);
            keys.extend(record.fields.keys().map(|name| Value::Atom(*name)));
            keys
        }
        Value::Struct(value) => {
            let mut keys = atoms(&["__struct__"]);
            keys.extend(value.fields.keys().map(|name| Value::Atom(*name)));
            keys
        }
        value => atoms(builtin_fields(value)?),
    };
    keys.sort();
    Some((keys.len(), keys))
}
/// Maps and structs of different kinds are compared by their size, then by their keys. Kinds that
/// have no counterpart in Elixir come after all others.
fn cmp_kinds(left: &Value, right: &Value) -> Ordering {
    match (keys(left), keys(right)) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
    .then_with(|| rank(left).cmp(&rank(right)))
}

/// Compares by numeric value, exactly: the integer is never rounded to a float.
fn cmp_int_float(int: i128, float: f64) -> Ordering {
    const LIMIT: f64 = (1u128 << 127) as f64;
    if float.is_nan() {
        // Consistent with `f64::total_cmp`.
        return if float.is_sign_negative() { Ordering::Greater } else { Ordering::Less };
    }
    if float >= LIMIT {
        return Ordering::Less;
    }
    if float < -LIMIT {
        return Ordering::Greater;
    }
    let truncated = float.trunc();
    int.cmp(&(truncated as i128))
        .then_with(|| truncated.partial_cmp(&float).unwrap_or(Ordering::Equal))
}

impl Ord for Value {
    fn cmp(&self, other: &Self) -> Ordering {
        use Value::*;
        match (self, other) {
            (Int(a), Int(b)) => a.cmp(b),
            (Float(a), Float(b)) => {
                if a == b {
                    Ordering::Equal
                } else {
                    a.total_cmp(b)
                }
            }
            (Int(a), Float(b)) => cmp_int_float(*a, *b).then(Ordering::Less),
            (Float(a), Int(b)) => cmp_int_float(*b, *a).reverse().then(Ordering::Greater),
            (Atom(a), Atom(b)) => a.cmp(b),
            (Str(a), Str(b)) => a.cmp(b),
            (Binary(a), Binary(b)) => a.cmp(b),
            (Decimal(a), Decimal(b)) => a.cmp(b),
            (CiString(a), CiString(b)) => a.cmp(b),
            (Date(a), Date(b)) => a.cmp(b),
            (Time(a), Time(b)) => a.cmp(b),
            (NaiveDateTime(a), NaiveDateTime(b)) => a.cmp(b),
            (DateTime(a), DateTime(b)) => a.cmp(b),
            (Duration(a), Duration(b)) => a.cmp(b),
            (List(a), List(b)) => with_stack_for_value(|| a.cmp(b)),
            (Tuple(a), Tuple(b)) => {
                a.len().cmp(&b.len()).then_with(|| with_stack_for_value(|| a.cmp(b)))
            }
            (Map(a), Map(b)) => a.len().cmp(&b.len()).then_with(|| {
                with_stack_for_value(|| {
                    a.keys().cmp(b.keys()).then_with(|| a.values().cmp(b.values()))
                })
            }),
            (Keyword(a), Keyword(b)) => with_stack_for_value(|| a.cmp(b)),
            (Record(a), Record(b)) if a.resource == b.resource => with_stack_for_value(|| a.cmp(b)),
            (Record(a), Record(b)) => {
                cmp_kinds(self, other).then_with(|| with_stack_for_value(|| a.cmp(b)))
            }
            (Struct(a), Struct(b)) if a.name == b.name => with_stack_for_value(|| a.cmp(b)),
            (Struct(a), Struct(b)) => {
                cmp_kinds(self, other).then_with(|| with_stack_for_value(|| a.cmp(b)))
            }
            (Union(a), Union(b)) => with_stack_for_value(|| a.cmp(b)),
            (Range(a), Range(b)) => a.cmp(b),
            (Vector(a), Vector(b)) => a.cmp(b),
            (Encrypted(a), Encrypted(b)) => a.cmp(b),
            (Hmac(a), Hmac(b)) => a.cmp(b),
            (File(a), File(b)) => a.address().cmp(&b.address()),
            (Regex(a), Regex(b)) => a.0.as_str().cmp(b.0.as_str()),
            (Function(a), Function(b)) => a.cmp(b),
            (NotLoaded(a), NotLoaded(b)) => a.cmp(b),
            (ForbiddenField(a), ForbiddenField(b)) => a.cmp(b),
            (Opaque(a), Opaque(b)) => a.address().cmp(&b.address()),
            (Expr(a), Expr(b)) => {
                if a == b {
                    Ordering::Equal
                } else {
                    format!("{a:?}").cmp(&format!("{b:?}"))
                }
            }
            _ => {
                let (left, right) = (rank(self), rank(other));
                if left == 1 && right == 1 {
                    atom_text(self)
                        .cmp(&atom_text(other))
                        .then_with(|| atom_kind(self).cmp(&atom_kind(other)))
                } else if STRUCTS.contains(&left) && STRUCTS.contains(&right) {
                    cmp_kinds(self, other)
                } else {
                    left.cmp(&right)
                }
            }
        }
    }
}
impl PartialOrd for Value {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Value {}

impl Hash for Value {
    fn hash<H: Hasher>(&self, state: &mut H) {
        use Value::*;
        match self {
            Nil | Bool(_) | Atom(_) | Type(_) | Resource(_) | Domain(_) => {
                atom_kind(self).hash(state);
                match self {
                    Atom(a) => a.hash(state),
                    Bool(b) => b.hash(state),
                    Nil => {}
                    other => atom_text(other).hash(state),
                }
                return;
            }
            _ => std::mem::discriminant(self).hash(state),
        }
        match self {
            Int(i) => i.hash(state),
            Float(f) => (if *f == 0.0 { 0.0 } else { *f }).to_bits().hash(state),
            Decimal(d) => d.normalized().hash(state),
            Str(s) => s.hash(state),
            Binary(b) => b.hash(state),
            CiString(s) => s.hash(state),
            Date(d) => d.hash(state),
            Time(t) => t.hash(state),
            NaiveDateTime(d) => d.hash(state),
            DateTime(d) => d.hash(state),
            Duration(d) => d.hash(state),
            List(l) | Tuple(l) => with_stack_for_value(|| l.hash(state)),
            Map(m) => with_stack_for_value(|| m.hash(state)),
            Keyword(k) => with_stack_for_value(|| k.hash(state)),
            Record(r) => {
                r.resource.hash(state);
                r.primary_key().hash(state);
            }
            Struct(s) => {
                s.name.hash(state);
                s.fields.len().hash(state);
            }
            Union(u) => with_stack_for_value(|| u.hash(state)),
            Range(r) => r.hash(state),
            Vector(v) => v.0.iter().for_each(|f| f.to_bits().hash(state)),
            Encrypted(e) => e.hash(state),
            Hmac(e) => e.hash(state),
            File(f) => f.address().hash(state),
            Regex(r) => r.0.as_str().hash(state),
            Function(f) => f.name.hash(state),
            NotLoaded(n) => n.field.hash(state),
            ForbiddenField(n) => n.field.hash(state),
            Opaque(o) => o.address().hash(state),
            // Expressions only guarantee that equal ones hash equally.
            _ => {}
        }
    }
}

/// Elixir's `==`: numbers of different kinds compare by value, also inside of containers.
pub(super) fn loose_eq(left: &Value, right: &Value) -> bool {
    use Value::*;
    let all = |a: &[Value], b: &[Value]| {
        a.len() == b.len() && with_stack_for_value(|| a.iter().zip(b).all(|(a, b)| loose_eq(a, b)))
    };
    match (left, right) {
        (List(a), List(b)) | (Tuple(a), Tuple(b)) => all(a, b),
        (Map(a), Map(b)) => {
            let same = |(k, v): (&Value, &Value)| b.get(k).is_some_and(|other| loose_eq(v, other));
            a.len() == b.len() && with_stack_for_value(|| a.iter().all(same))
        }
        (Keyword(a), Keyword(b)) => {
            let mut pairs = a.iter().zip(b.iter());
            a.len() == b.len()
                && with_stack_for_value(|| {
                    pairs.all(|((ka, va), (kb, vb))| ka == kb && loose_eq(va, vb))
                })
        }
        (List(list), Keyword(keyword)) | (Keyword(keyword), List(list)) => {
            all(list, &keyword_items(keyword))
        }
        _ => loose_cmp(left, right).is_eq(),
    }
}
/// Term order where numbers of different kinds can be equal, and where strings and binaries, and
/// atoms and modules, are the same kind of value, as they are in Elixir. Containers are compared
/// strictly.
pub(super) fn loose_cmp(left: &Value, right: &Value) -> Ordering {
    use Value::*;
    match (left, right) {
        (Int(a), Float(b)) => cmp_int_float(*a, *b),
        (Float(a), Int(b)) => cmp_int_float(*b, *a).reverse(),
        (Str(a), Binary(b)) => a.as_bytes().cmp(b),
        (Binary(a), Str(b)) => (**a).cmp(b.as_bytes()),
        (Atom(a), Atom(b)) => a.cmp(b),
        (List(list), Keyword(keyword)) => (**list).cmp(&keyword_items(keyword)),
        (Keyword(keyword), List(list)) => keyword_items(keyword).cmp(list),
        _ if rank(left) == 1 && rank(right) == 1 => atom_text(left).cmp(&atom_text(right)),
        _ => left.cmp(right),
    }
}
/// A keyword list as the list of tuples that it is in Elixir.
pub(crate) fn keyword_items(keyword: &crate::Keyword) -> Vec<Value> {
    keyword.iter().map(|(key, value)| Value::from((*key, value.clone()))).collect()
}

impl PartialEq for CiString {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for CiString {}
impl PartialOrd for CiString {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for CiString {
    fn cmp(&self, other: &Self) -> Ordering {
        self.to_comparable_string().cmp(&other.to_comparable_string())
    }
}
impl Hash for CiString {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.to_comparable_string().hash(state)
    }
}
impl PartialEq for RegexValue {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_str() == other.0.as_str()
    }
}
impl PartialEq for FunctionValue {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for FunctionValue {}
impl PartialOrd for FunctionValue {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for FunctionValue {
    fn cmp(&self, other: &Self) -> Ordering {
        self.name.cmp(&other.name).then(self.arity.cmp(&other.arity))
    }
}
impl PartialEq for Opaque {
    fn eq(&self, other: &Self) -> bool {
        self.address() == other.address()
    }
}
impl Eq for Vector {}
impl PartialOrd for Vector {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
/// By the bytes of [`Vector::to_binary`].
impl Ord for Vector {
    fn cmp(&self, other: &Self) -> Ordering {
        let bits = |vector: &Self| vector.0.iter().map(|item| item.to_bits()).collect::<Vec<_>>();
        self.0.len().cmp(&other.0.len()).then_with(|| bits(self).cmp(&bits(other)))
    }
}

/// Records are equal when all of their fields are, like structs. Metadata is ignored.
impl PartialEq for Record {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Record {}
impl PartialOrd for Record {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Record {
    fn cmp(&self, other: &Self) -> Ordering {
        self.resource
            .cmp(&other.resource)
            .then_with(|| cmp_fields(&self.fields, &other.fields))
            .then_with(|| self.calculations.cmp(&other.calculations))
            .then_with(|| self.aggregates.cmp(&other.aggregates))
    }
}
impl PartialOrd for StructValue {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for StructValue {
    fn cmp(&self, other: &Self) -> Ordering {
        self.name.cmp(&other.name).then_with(|| cmp_fields(&self.fields, &other.fields))
    }
}

fn cmp_fields(
    left: &indexmap::IndexMap<crate::Atom, Value>,
    right: &indexmap::IndexMap<crate::Atom, Value>,
) -> Ordering {
    left.len().cmp(&right.len()).then_with(|| {
        // Field order is irrelevant to equality, so compare in name order.
        let mut left: Vec<_> = left.iter().collect();
        let mut right: Vec<_> = right.iter().collect();
        left.sort_by_key(|(k, _)| **k);
        right.sort_by_key(|(k, _)| **k);
        left.cmp(&right)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Keyword, atom, kw, list, map};
    use std::collections::HashSet;
    use std::hash::DefaultHasher;

    fn hash(value: &Value) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }
    fn decimal(text: &str) -> Value {
        Value::decimal(crate::value::decimal::parse(text).unwrap())
    }
    /// Different values in ascending order.
    fn samples() -> Vec<Value> {
        vec![
            Value::Float(f64::NEG_INFINITY),
            Value::Int(-1),
            Value::Float(-0.5),
            Value::Int(0),
            Value::Float(0.0),
            Value::Int(1),
            Value::Float(1.0),
            Value::Float(1.5),
            Value::Int(9_007_199_254_740_992),
            Value::Float(9_007_199_254_740_992.0),
            Value::Int(9_007_199_254_740_993),
            Value::Int(i128::MAX),
            Value::Float(1e300),
            Value::Float(f64::INFINITY),
            Value::Float(f64::NAN),
            Value::atom("a"),
            Value::Bool(false),
            Value::Nil,
            Value::Bool(true),
            Value::tuple([1]),
            Value::tuple([0, 0]),
            Value::map(map! {}),
            Value::map(map! { b: 1 }),
            Value::map(map! { a: 1, b: 1 }),
            Value::map(map! { a: 0, c: 0 }),
            Value::ci_string("a"),
            Value::ci_string("B"),
            decimal("1.5"),
            decimal("2"),
            Value::map(map! { a: 1, b: 1, c: 1, d: 1, e: 1 }),
            Value::now(),
            Value::List(Default::default()),
            list![1],
            list![1, 2],
            list![2],
            Value::keyword(kw! { a: 1 }),
            Value::str(""),
            Value::str("a"),
            Value::str("ab"),
            Value::str("b"),
            Value::binary(*b"a"),
        ]
    }

    #[test]
    fn ordering_is_total() {
        let samples = samples();
        for (i, left) in samples.iter().enumerate() {
            for (j, right) in samples.iter().enumerate() {
                assert_eq!(left.cmp(right), i.cmp(&j), "{left:?} <=> {right:?}");
                assert_eq!(left == right, i == j);
            }
        }
    }

    #[test]
    fn equal_values_have_equal_hashes() {
        let pairs = [
            (Value::Float(0.0), Value::Float(-0.0)),
            (decimal("1.0"), decimal("1.000")),
            (decimal("100"), decimal("1e2")),
            (Value::ci_string("Straße"), Value::ci_string("STRAßE")),
            (list![1, "a"], list![1, "a"]),
            (Value::map(map! { a: 1, b: 2 }), Value::map(map! { b: 2, a: 1 })),
            (Value::Regex(regex("a+")), Value::Regex(regex("a+"))),
        ];
        for (left, right) in pairs {
            assert_eq!(left, right);
            assert_eq!(hash(&left), hash(&right), "{left:?} {right:?}");
        }
        let distinct: HashSet<Value> = samples().into_iter().collect();
        assert_eq!(distinct.len(), samples().len());
    }
    fn regex(source: &str) -> std::sync::Arc<RegexValue> {
        std::sync::Arc::new(RegexValue(regex::Regex::new(source).unwrap()))
    }

    #[test]
    fn loose_equality() {
        let equal = [
            (Value::Int(1), Value::Float(1.0)),
            (list![1, 2.0], list![1.0, 2]),
            (Value::map(map! { a: 1 }), Value::map(map! { a: 1.0 })),
            (Value::str("a"), Value::binary(*b"a")),
            (Value::atom("true"), Value::Bool(true)),
            (Value::keyword(Keyword::new()), Value::List(Default::default())),
            (Value::keyword(kw! { a: 1 }), list![(atom!("a"), 1.0)]),
        ];
        for (left, right) in equal {
            assert!(left.loose_eq(&right), "{left:?} == {right:?}");
            assert!(right.loose_eq(&left), "{right:?} == {left:?}");
        }
        let different = [
            (Value::Int(1), Value::str("1")),
            (Value::Int(1), decimal("1")),
            (Value::Int(9_007_199_254_740_993), Value::Float(9_007_199_254_740_992.0)),
            (Value::str("a"), Value::atom("a")),
            (Value::Float(f64::NAN), Value::Int(1)),
            (list![1], list![1, 1]),
        ];
        for (left, right) in different {
            assert!(!left.loose_eq(&right), "{left:?} != {right:?}");
        }
    }
}
