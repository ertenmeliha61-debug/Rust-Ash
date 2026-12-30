//! A compact binary form of values, for signed keysets and what they are bound to.
//!
//! Only plain data can be encoded: no functions, expressions, definitions or records. Decoding
//! never panics, never allocates more than the input justifies, and never creates atoms.

use crate::value::{Bounds, CiString, Duration, Range, StructValue, Union, Vector, decimal};
use crate::{Atom, Keyword, Map, Value};
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike};

const MAX_DEPTH: usize = 32;

/// `None` when the value contains something that is not plain data.
pub(super) fn encode(value: &Value) -> Option<Vec<u8>> {
    let mut out = vec![];
    write(value, &mut out).then_some(out)
}
/// `None` when the bytes are not what [`encode`] produces.
pub(super) fn decode(bytes: &[u8]) -> Option<Value> {
    let mut reader = Reader(bytes);
    let value = reader.value(0)?;
    reader.0.is_empty().then_some(value)
}

pub(super) fn write_uint(mut value: u128, out: &mut Vec<u8>) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}
fn write_int(value: i128, out: &mut Vec<u8>) {
    write_uint(((value << 1) ^ (value >> 127)) as u128, out)
}
pub(super) fn write_bytes(bytes: &[u8], out: &mut Vec<u8>) {
    write_uint(bytes.len() as u128, out);
    out.extend_from_slice(bytes);
}
fn write_time(time: NaiveTime, out: &mut Vec<u8>) {
    write_uint(time.num_seconds_from_midnight().into(), out);
    write_uint(time.nanosecond().into(), out);
}
fn write_all<'a>(items: impl ExactSizeIterator<Item = &'a Value>, out: &mut Vec<u8>) -> bool {
    write_uint(items.len() as u128, out);
    let mut items = items;
    items.all(|item| write(item, out))
}

fn write(value: &Value, out: &mut Vec<u8>) -> bool {
    let mut tag = |tag: u8| out.push(tag);
    match value {
        Value::Nil => tag(0),
        Value::Bool(false) => tag(1),
        Value::Bool(true) => tag(2),
        Value::Int(value) => {
            tag(3);
            write_int(*value, out);
        }
        Value::Float(value) => {
            tag(4);
            out.extend_from_slice(&value.to_be_bytes());
        }
        Value::Decimal(value) => {
            tag(5);
            write_bytes(decimal::to_string(value).as_bytes(), out);
        }
        Value::Atom(value) => {
            tag(6);
            write_bytes(value.as_bytes(), out);
        }
        Value::Str(value) => {
            tag(7);
            write_bytes(value.as_bytes(), out);
        }
        Value::Binary(value) => {
            tag(8);
            write_bytes(value, out);
        }
        Value::CiString(value) => {
            tag(9);
            write_bytes(value.as_str().as_bytes(), out);
        }
        Value::Date(value) => {
            tag(10);
            write_int(value.num_days_from_ce().into(), out);
        }
        Value::Time(value) => {
            tag(11);
            write_time(*value, out);
        }
        Value::NaiveDateTime(value) => {
            tag(12);
            write_int(value.date().num_days_from_ce().into(), out);
            write_time(value.time(), out);
        }
        Value::DateTime(value) => {
            tag(13);
            write_int(value.timestamp().into(), out);
            write_uint(value.timestamp_subsec_nanos().into(), out);
        }
        Value::Duration(value) => {
            tag(14);
            let Duration { year, month, week, day, hour, minute, second, microsecond } = **value;
            for part in [year, month, week, day, hour, minute, second, microsecond.0] {
                write_int(part.into(), out);
            }
            out.push(microsecond.1);
        }
        Value::List(items) => {
            tag(15);
            return write_all(items.iter(), out);
        }
        Value::Tuple(items) => {
            tag(16);
            return write_all(items.iter(), out);
        }
        Value::Map(map) => {
            tag(17);
            write_uint(map.len() as u128, out);
            return map.iter().all(|(key, value)| write(key, out) && write(value, out));
        }
        Value::Keyword(keyword) => {
            tag(18);
            write_uint(keyword.len() as u128, out);
            return keyword.iter().all(|(name, value)| {
                write_bytes(name.as_bytes(), out);
                write(value, out)
            });
        }
        Value::Struct(value) => {
            tag(19);
            write_bytes(value.name.as_bytes(), out);
            write_uint(value.fields.len() as u128, out);
            return value.fields.iter().all(|(name, value)| {
                write_bytes(name.as_bytes(), out);
                write(value, out)
            });
        }
        Value::Union(union) => {
            tag(20);
            write_bytes(union.type_name.as_bytes(), out);
            return write(&union.value, out);
        }
        Value::Range(range) => {
            tag(21);
            out.push(match range.bounds {
                Bounds::IncludeLower => 0,
                Bounds::Inclusive => 1,
                Bounds::Exclusive => 2,
                Bounds::IncludeUpper => 3,
            });
            out.push(range.empty.into());
            return [&range.lower, &range.upper]
                .into_iter()
                .all(|bound| write(bound.as_ref().unwrap_or(&Value::Nil), out));
        }
        Value::Vector(vector) => {
            tag(22);
            write_uint(vector.0.len() as u128, out);
            vector.0.iter().for_each(|value| out.extend_from_slice(&value.to_be_bytes()));
        }
        _ => return false,
    }
    true
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }
    fn uint(&mut self) -> Option<u128> {
        let mut value = 0u128;
        for shift in (0..128).step_by(7) {
            let byte = self.byte()?;
            value |= u128::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
    fn int(&mut self) -> Option<i128> {
        let value = self.uint()?;
        Some((value >> 1) as i128 ^ -((value & 1) as i128))
    }
    fn small<T: TryFrom<i128>>(&mut self) -> Option<T> {
        T::try_from(self.int()?).ok()
    }
    /// A number of items. Every item takes at least one byte, so it can not exceed the rest of the
    /// input.
    fn count(&mut self) -> Option<usize> {
        usize::try_from(self.uint()?).ok().filter(|count| *count <= self.0.len())
    }
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let length = self.count()?;
        self.take(length)
    }
    fn text(&mut self) -> Option<&'a str> {
        std::str::from_utf8(self.bytes()?).ok()
    }
    fn atom(&mut self) -> Option<Atom> {
        Atom::existing(self.text()?)
    }
    fn date(&mut self) -> Option<NaiveDate> {
        NaiveDate::from_num_days_from_ce_opt(self.small()?)
    }
    fn time(&mut self) -> Option<NaiveTime> {
        let seconds = u32::try_from(self.uint()?).ok()?;
        NaiveTime::from_num_seconds_from_midnight_opt(seconds, u32::try_from(self.uint()?).ok()?)
    }
    fn values(&mut self, depth: usize) -> Option<Vec<Value>> {
        (0..self.count()?).map(|_| self.value(depth)).collect()
    }
    fn fields(&mut self, depth: usize) -> Option<Vec<(Atom, Value)>> {
        (0..self.count()?).map(|_| Some((self.atom()?, self.value(depth)?))).collect()
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > MAX_DEPTH {
            return None;
        }
        let depth = depth + 1;
        Some(match self.byte()? {
            0 => Value::Nil,
            1 => Value::Bool(false),
            2 => Value::Bool(true),
            3 => Value::Int(self.int()?),
            4 => Value::Float(f64::from_be_bytes(self.take(8)?.try_into().ok()?)),
            5 => Value::decimal(decimal::parse_stored(self.text()?)?),
            6 => Value::Atom(self.atom()?),
            7 => Value::str(self.text()?),
            8 => Value::binary(self.bytes()?),
            9 => Value::from(CiString::new(self.text()?)),
            10 => Value::Date(self.date()?),
            11 => Value::Time(self.time()?),
            12 => Value::NaiveDateTime(NaiveDateTime::new(self.date()?, self.time()?)),
            13 => {
                let seconds = self.small()?;
                let nanoseconds = u32::try_from(self.uint()?).ok()?;
                Value::DateTime(DateTime::from_timestamp(seconds, nanoseconds)?)
            }
            14 => Value::from(Duration {
                year: self.small()?,
                month: self.small()?,
                week: self.small()?,
                day: self.small()?,
                hour: self.small()?,
                minute: self.small()?,
                second: self.small()?,
                microsecond: (self.small()?, self.byte()?),
            }),
            15 => Value::list(self.values(depth)?),
            16 => Value::tuple(self.values(depth)?),
            17 => {
                let mut map = Map::new();
                for _ in 0..self.count()? {
                    let key = self.value(depth)?;
                    map.insert(key, self.value(depth)?);
                }
                Value::from(map)
            }
            18 => Value::from(Keyword(self.fields(depth)?)),
            19 => {
                let mut value = StructValue::new(self.atom()?);
                value.fields = self.fields(depth)?.into_iter().collect();
                Value::from(value)
            }
            20 => Value::from(Union { type_name: self.atom()?, value: self.value(depth)? }),
            21 => Value::from(Range {
                bounds: match self.byte()? {
                    0 => Bounds::IncludeLower,
                    1 => Bounds::Inclusive,
                    2 => Bounds::Exclusive,
                    3 => Bounds::IncludeUpper,
                    _ => return None,
                },
                empty: match self.byte()? {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
                lower: self.value(depth)?.into_option(),
                upper: self.value(depth)?.into_option(),
            }),
            22 => {
                let count = self.count()?;
                let bytes = self.take(count.checked_mul(4)?)?;
                let (floats, _) = bytes.as_chunks::<4>();
                Value::from(Vector(floats.iter().map(|b| f32::from_be_bytes(*b)).collect()))
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{list, map};

    fn values() -> Vec<Value> {
        vec![
            Value::Nil,
            Value::from(true),
            Value::from(false),
            Value::Int(0),
            Value::Int(-1),
            Value::Int(i128::MAX),
            Value::Int(i128::MIN),
            Value::from(1.5),
            Value::decimal("-12.340".parse::<bigdecimal::BigDecimal>().unwrap()),
            Value::atom("some_atom"),
            Value::from("tëxt"),
            Value::binary([0, 159, 146]),
            Value::ci_string("CaSe"),
            Value::Date("2024-02-29".parse().unwrap()),
            Value::Time("23:59:59.123456".parse().unwrap()),
            Value::NaiveDateTime("1900-01-01T00:00:01".parse().unwrap()),
            Value::now(),
            Value::from(Duration { month: -3, microsecond: (5, 6), ..Default::default() }),
            list![1, "a", list![]],
            list![],
            Value::from(map! {}),
            Value::tuple([1, 2]),
            Value::from(map! { a: 1, ("b"): list![2] }),
            Value::from(crate::kw! { a: 1, b: "c" }),
            Value::union("text", "x"),
            Value::from(Range { lower: Some(1.into()), ..Default::default() }),
            Value::from(Vector(vec![1.0, -0.5])),
        ]
    }

    #[test]
    fn values_survive_a_round_trip() {
        for value in values() {
            let bytes = encode(&value).unwrap();
            assert_eq!(decode(&bytes).as_ref(), Some(&value));
        }
    }

    #[test]
    fn only_plain_data_is_encoded() {
        assert_eq!(encode(&Value::opaque(1)), None);
        assert_eq!(encode(&list![1, Value::opaque(1)]), None);
        assert_eq!(encode(&Value::Expr(crate::Expr::field("name").into())), None);
        let add = crate::value::FunctionValue::new("add", 2, |args| Ok(args[0].clone()));
        assert_eq!(encode(&Value::Function(add)), None);
    }

    #[test]
    fn malformed_input_is_refused() {
        for value in values() {
            let bytes = encode(&value).unwrap();
            for length in 0..bytes.len() {
                decode(&bytes[..length]);
            }
            assert_eq!(decode(&[bytes, vec![0]].concat()), None);
        }
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[255]), None);
        // A list that claims to have more items than there are bytes
        assert_eq!(decode(&[15, 0xff, 0xff, 0xff, 0xff, 0x0f]), None);
        // Deeply nested lists
        assert_eq!(decode(&[[15, 1].repeat(1000), vec![0]].concat()), None);
        // An atom that does not exist
        let mut unknown = vec![6, 24];
        unknown.extend_from_slice(b"never_interned_before_xy");
        assert_eq!(decode(&unknown), None);
    }

    #[test]
    fn arbitrary_bytes_do_not_panic() {
        use crate::generator::Gen;
        for value in Gen::binary(0..=40).sample_seeded(1, 5000) {
            let Value::Binary(bytes) = value else { unreachable!() };
            decode(&bytes);
        }
    }
}
