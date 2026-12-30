//! The binary form of stored values.

use crate::value::{
    Bounds, Casing, CiString, Duration, Encrypted, Hmac, Range, StructValue, Union, Vector,
};
use crate::{Atom, Keyword, Map, Value};
use bigdecimal::BigDecimal;
use bigdecimal::num_bigint::BigInt;
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use std::sync::Arc;

/// Appends values to a buffer.
#[derive(Default)]
pub(super) struct Encoder(pub Vec<u8>);

/// The value is of a kind that only exists in a running program.
#[derive(Debug)]
pub(super) struct NotStorable(pub &'static str);

impl Encoder {
    pub fn byte(&mut self, byte: u8) {
        self.0.push(byte)
    }
    pub fn length(&mut self, length: usize) {
        // Seven bits at a time, so that short strings and lists need a single byte.
        let mut rest = length as u64;
        while rest >= 0x80 {
            self.byte(rest as u8 | 0x80);
            rest >>= 7;
        }
        self.byte(rest as u8);
    }
    pub fn bytes(&mut self, bytes: &[u8]) {
        self.length(bytes.len());
        self.0.extend_from_slice(bytes);
    }
    pub fn atom(&mut self, atom: Atom) {
        self.bytes(atom.as_bytes())
    }
    fn fixed<const N: usize>(&mut self, bytes: [u8; N]) {
        self.0.extend_from_slice(&bytes)
    }
    fn optional(&mut self, value: Option<&Value>) -> Result<(), NotStorable> {
        self.byte(value.is_some() as u8);
        value.map_or(Ok(()), |value| self.value(value))
    }
    pub fn values(&mut self, values: &[Value]) -> Result<(), NotStorable> {
        self.length(values.len());
        values.iter().try_for_each(|value| self.value(value))
    }
    pub fn fields<'a>(
        &mut self,
        fields: impl ExactSizeIterator<Item = (&'a Atom, &'a Value)>,
    ) -> Result<(), NotStorable> {
        self.length(fields.len());
        for (name, value) in fields {
            self.atom(*name);
            self.value(value)?;
        }
        Ok(())
    }
    fn keyword(&mut self, keyword: &Keyword) -> Result<(), NotStorable> {
        self.fields(keyword.0.iter().map(|(name, value)| (name, value)))
    }
    fn date(&mut self, date: &NaiveDate) {
        use chrono::Datelike;
        self.fixed(date.num_days_from_ce().to_le_bytes())
    }
    fn time(&mut self, time: &NaiveTime) {
        self.fixed(time.num_seconds_from_midnight().to_le_bytes());
        self.fixed(time.nanosecond().to_le_bytes());
    }

    pub fn value(&mut self, value: &Value) -> Result<(), NotStorable> {
        match value {
            Value::Nil => self.byte(0),
            Value::Bool(false) => self.byte(1),
            Value::Bool(true) => self.byte(2),
            Value::Int(int) => match i64::try_from(*int) {
                Ok(int) => {
                    self.byte(3);
                    self.fixed(int.to_le_bytes());
                }
                Err(_) => {
                    self.byte(4);
                    self.fixed(int.to_le_bytes());
                }
            },
            Value::Float(float) => {
                self.byte(5);
                self.fixed(float.to_bits().to_le_bytes());
            }
            Value::Decimal(decimal) => {
                let (digits, exponent) = decimal.as_bigint_and_exponent();
                self.byte(6);
                self.fixed(exponent.to_le_bytes());
                self.bytes(&digits.to_signed_bytes_le());
            }
            Value::Atom(atom) => {
                self.byte(7);
                self.atom(*atom);
            }
            Value::Str(string) => {
                self.byte(8);
                self.bytes(string.as_bytes());
            }
            Value::Binary(bytes) => {
                self.byte(9);
                self.bytes(bytes);
            }
            Value::CiString(string) => {
                self.byte(10);
                self.byte(string.casted as u8);
                self.byte(match string.case {
                    None => 0,
                    Some(Casing::Lower) => 1,
                    Some(Casing::Upper) => 2,
                });
                self.bytes(string.string.as_bytes());
            }
            Value::Date(date) => {
                self.byte(11);
                self.date(date);
            }
            Value::Time(time) => {
                self.byte(12);
                self.time(time);
            }
            Value::NaiveDateTime(datetime) => {
                self.byte(13);
                self.date(&datetime.date());
                self.time(&datetime.time());
            }
            Value::DateTime(datetime) => {
                self.byte(14);
                self.fixed(datetime.timestamp().to_le_bytes());
                self.fixed(datetime.timestamp_subsec_nanos().to_le_bytes());
            }
            Value::Duration(duration) => {
                self.byte(15);
                let Duration { year, month, week, day, hour, minute, second, microsecond } =
                    **duration;
                for part in [year, month, week, day, hour, minute, second, microsecond.0] {
                    self.fixed(part.to_le_bytes());
                }
                self.byte(microsecond.1);
            }
            Value::List(values) => {
                self.byte(16);
                self.values(values)?;
            }
            Value::Tuple(values) => {
                self.byte(17);
                self.values(values)?;
            }
            Value::Map(map) => {
                self.byte(18);
                self.length(map.len());
                for (key, value) in &**map {
                    self.value(key)?;
                    self.value(value)?;
                }
            }
            Value::Keyword(keyword) => {
                self.byte(19);
                self.keyword(keyword)?;
            }
            Value::Union(union) => {
                self.byte(20);
                self.atom(union.type_name);
                self.value(&union.value)?;
            }
            Value::Range(range) => {
                self.byte(21);
                self.byte(range.empty as u8);
                self.byte(match range.bounds {
                    Bounds::IncludeLower => 0,
                    Bounds::Inclusive => 1,
                    Bounds::Exclusive => 2,
                    Bounds::IncludeUpper => 3,
                });
                self.optional(range.lower.as_ref())?;
                self.optional(range.upper.as_ref())?;
            }
            Value::Vector(vector) => {
                self.byte(22);
                self.length(vector.0.len());
                vector.0.iter().for_each(|float| self.fixed(float.to_le_bytes()));
            }
            Value::Encrypted(encrypted) => {
                self.byte(23);
                self.bytes(&encrypted.ciphertext);
                self.keyword(&encrypted.constraints)?;
            }
            Value::Hmac(hmac) => {
                self.byte(24);
                self.bytes(&hmac.hash);
                self.keyword(&hmac.constraints)?;
            }
            Value::Struct(fields) => {
                self.byte(25);
                self.atom(fields.name);
                self.fields(fields.fields.iter())?;
            }
            other => return Err(NotStorable(other.kind())),
        }
        Ok(())
    }
}

/// Reads back what an [`Encoder`] wrote. Every method returns `None` when the data is damaged.
pub(super) struct Decoder<'a>(pub &'a [u8]);

impl<'a> Decoder<'a> {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }
    fn fixed<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }
    pub fn byte(&mut self) -> Option<u8> {
        self.fixed::<1>().map(|[byte]| byte)
    }
    pub fn length(&mut self) -> Option<usize> {
        let mut length = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            length |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return usize::try_from(length).ok();
            }
        }
        None
    }
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let length = self.length()?;
        self.take(length)
    }
    fn text(&mut self) -> Option<&'a str> {
        std::str::from_utf8(self.bytes()?).ok()
    }
    pub fn atom(&mut self) -> Option<Atom> {
        self.text().map(Atom::new)
    }
    fn optional(&mut self) -> Option<Option<Value>> {
        match self.byte()? {
            0 => Some(None),
            _ => self.value().map(Some),
        }
    }
    pub fn values(&mut self) -> Option<Vec<Value>> {
        (0..self.length()?).map(|_| self.value()).collect()
    }
    pub fn fields<T: FromIterator<(Atom, Value)>>(&mut self) -> Option<T> {
        (0..self.length()?).map(|_| Some((self.atom()?, self.value()?))).collect()
    }
    fn date(&mut self) -> Option<NaiveDate> {
        NaiveDate::from_num_days_from_ce_opt(i32::from_le_bytes(self.fixed()?))
    }
    fn time(&mut self) -> Option<NaiveTime> {
        let seconds = u32::from_le_bytes(self.fixed()?);
        let nanoseconds = u32::from_le_bytes(self.fixed()?);
        NaiveTime::from_num_seconds_from_midnight_opt(seconds, nanoseconds)
    }
    fn long(&mut self) -> Option<i64> {
        self.fixed().map(i64::from_le_bytes)
    }

    pub fn value(&mut self) -> Option<Value> {
        Some(match self.byte()? {
            0 => Value::Nil,
            1 => Value::Bool(false),
            2 => Value::Bool(true),
            3 => Value::Int(self.long()?.into()),
            4 => Value::Int(i128::from_le_bytes(self.fixed()?)),
            5 => Value::Float(f64::from_bits(u64::from_le_bytes(self.fixed()?))),
            6 => {
                let exponent = self.long()?;
                let digits = BigInt::from_signed_bytes_le(self.bytes()?);
                Value::decimal(BigDecimal::new(digits, exponent))
            }
            7 => Value::Atom(self.atom()?),
            8 => Value::str(self.text()?),
            9 => Value::Binary(Arc::from(self.bytes()?)),
            10 => {
                let casted = self.byte()? != 0;
                let case = match self.byte()? {
                    0 => None,
                    1 => Some(Casing::Lower),
                    _ => Some(Casing::Upper),
                };
                CiString { casted, case, string: self.text()?.to_owned() }.into()
            }
            11 => Value::Date(self.date()?),
            12 => Value::Time(self.time()?),
            13 => Value::NaiveDateTime(NaiveDateTime::new(self.date()?, self.time()?)),
            14 => {
                let seconds = self.long()?;
                let nanoseconds = u32::from_le_bytes(self.fixed()?);
                Value::DateTime(DateTime::from_timestamp(seconds, nanoseconds)?)
            }
            15 => Duration {
                year: self.long()?,
                month: self.long()?,
                week: self.long()?,
                day: self.long()?,
                hour: self.long()?,
                minute: self.long()?,
                second: self.long()?,
                microsecond: (self.long()?, self.byte()?),
            }
            .into(),
            16 => Value::List(Arc::new(self.values()?)),
            17 => Value::Tuple(Arc::new(self.values()?)),
            18 => {
                let entries = (0..self.length()?).map(|_| Some((self.value()?, self.value()?)));
                Value::map(entries.collect::<Option<Map>>()?)
            }
            19 => Value::keyword(self.fields()?),
            20 => Union { type_name: self.atom()?, value: self.value()? }.into(),
            21 => {
                let empty = self.byte()? != 0;
                let bounds = match self.byte()? {
                    0 => Bounds::IncludeLower,
                    1 => Bounds::Inclusive,
                    2 => Bounds::Exclusive,
                    _ => Bounds::IncludeUpper,
                };
                Range { lower: self.optional()?, upper: self.optional()?, bounds, empty }.into()
            }
            22 => {
                let floats = (0..self.length()?).map(|_| self.fixed().map(f32::from_le_bytes));
                Vector(floats.collect::<Option<_>>()?).into()
            }
            23 => {
                let ciphertext = self.bytes()?.to_vec();
                Encrypted { ciphertext, constraints: self.fields()? }.into()
            }
            24 => Hmac { hash: self.bytes()?.to_vec(), constraints: self.fields()? }.into(),
            25 => StructValue { name: self.atom()?, fields: self.fields()? }.into(),
            _ => return None,
        })
    }
}

/// CRC-32 (IEEE 802.3), to find records that were only written in part.
pub(super) fn checksum(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < 256 {
            let mut entry = index as u32;
            let mut bit = 0;
            while bit < 8 {
                entry = if entry & 1 == 1 { (entry >> 1) ^ 0xEDB8_8320 } else { entry >> 1 };
                bit += 1;
            }
            table[index] = entry;
            index += 1;
        }
        table
    };
    !bytes
        .iter()
        .fold(!0, |crc, byte| (crc >> 8) ^ TABLE[((crc ^ u32::from(*byte)) & 0xff) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{kw, list, map};

    #[test]
    fn values_are_read_back_as_they_were() {
        let datetime = DateTime::from_timestamp(1_700_000_000, 123_456_000).unwrap();
        let values = [
            Value::Nil,
            true.into(),
            false.into(),
            (-5).into(),
            i128::MAX.into(),
            1.5.into(),
            Value::decimal("-12345678901234567890.0100".parse::<BigDecimal>().unwrap()),
            Value::atom("active?"),
            "héllo".into(),
            Value::binary(vec![0, 255]),
            Value::from(CiString::with_case("ABC", Some(Casing::Lower))),
            datetime.into(),
            datetime.date_naive().into(),
            datetime.time().into(),
            datetime.naive_utc().into(),
            Duration { day: -3, microsecond: (5, 6), ..Default::default() }.into(),
            list![1, list!["a"], Value::Nil],
            Value::tuple([1, 2]),
            map! { a: 1, ("b"): map! { c: 2 } }.into(),
            kw! { a: 1, b: "two" }.into(),
            Value::union("number", 1),
            Range { lower: Some(1.into()), bounds: Bounds::IncludeUpper, ..Default::default() }
                .into(),
            Vector(vec![0.5, -1.0]).into(),
            Encrypted { ciphertext: vec![1, 2, 3], constraints: kw! { key: "a" } }.into(),
            Hmac { hash: vec![4, 5], constraints: kw! {} }.into(),
        ];
        let mut encoder = Encoder::default();
        encoder.values(&values).unwrap();
        let mut decoder = Decoder(&encoder.0);
        assert_eq!(decoder.values().unwrap(), values);
        assert!(decoder.is_empty());
        for length in 0..encoder.0.len() {
            assert_eq!(Decoder(&encoder.0[..length]).values(), None);
        }
    }
    #[test]
    fn values_that_can_not_be_stored() {
        let function = crate::value::FunctionValue::new("f", 0, |_| Ok(Value::Nil));
        let error = Encoder::default().value(&Value::Function(function)).unwrap_err();
        assert_eq!(error.0, "function");
    }
    #[test]
    fn checksums() {
        assert_eq!(checksum(b"123456789"), 0xCBF4_3926);
    }
}
