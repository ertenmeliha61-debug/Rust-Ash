//! Values and records as bytes, and back, exactly as they were.
//!
//! JSON would lose the difference between a text and an atom, or between 1.0 and 1.00.

use ash::process::with_stack;
use ash::value::{
    Bounds, Casing, CiString, Duration, ForbiddenField, NotLoaded, NotLoadedType, Range,
    RecordState, StructValue, Union, Vector,
};
use ash::{Atom, Keyword, Map, Record, Resource, UtcDateTime, Value};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

/// Why something is not cached.
pub(crate) type Reason = Cow<'static, str>;

/// Tells the formats of different versions apart.
const FORMAT: u8 = 1;

pub(crate) fn records_to_bytes(records: &[Record]) -> Result<Vec<u8>, Reason> {
    let mut writer = Writer::new();
    writer.byte(FORMAT);
    writer.all(records, Writer::record)?;
    Ok(writer.bytes)
}
/// `None` when these are no records that this program has.
pub(crate) fn records_from_bytes(bytes: &[u8]) -> Option<Vec<Record>> {
    let mut reader = Reader::new(bytes)?;
    let records = reader.all(Reader::record)?;
    reader.bytes.is_empty().then_some(records)
}
pub(crate) fn value_to_bytes(value: &Value) -> Result<Vec<u8>, Reason> {
    let mut writer = Writer::new();
    writer.byte(FORMAT);
    writer.value(value)?;
    Ok(writer.bytes)
}
pub(crate) fn value_from_bytes(bytes: &[u8]) -> Option<Value> {
    let mut reader = Reader::new(bytes)?;
    let value = reader.value()?;
    reader.bytes.is_empty().then_some(value)
}

pub(crate) struct Writer {
    pub bytes: Vec<u8>,
    /// The names that were written already, with their number.
    atoms: HashMap<Atom, u64>,
    /// Whether nobody reads this again. Then the names of types and the like are enough.
    is_key: bool,
}
impl Writer {
    pub fn new() -> Self {
        Writer { bytes: vec![], atoms: HashMap::new(), is_key: false }
    }
    pub fn for_key() -> Self {
        Writer { is_key: true, ..Writer::new() }
    }
    pub fn byte(&mut self, byte: u8) {
        self.bytes.push(byte);
    }
    /// Small numbers need one byte.
    pub fn number(&mut self, mut number: u64) {
        while number >= 0x80 {
            self.byte(number as u8 | 0x80);
            number >>= 7;
        }
        self.byte(number as u8);
    }
    pub fn block(&mut self, bytes: &[u8]) {
        self.number(bytes.len() as u64);
        self.bytes.extend_from_slice(bytes);
    }
    pub fn text(&mut self, text: &str) {
        self.block(text.as_bytes());
    }
    /// The same name comes many times, once for each record.
    pub fn atom(&mut self, atom: Atom) {
        match self.atoms.get(&atom) {
            Some(number) => self.number(number + 1),
            None => {
                self.atoms.insert(atom, self.atoms.len() as u64);
                self.number(0);
                self.text(atom.as_str());
            }
        }
    }
    pub fn all<T>(
        &mut self,
        items: impl IntoIterator<Item = T, IntoIter: ExactSizeIterator>,
        write: impl Fn(&mut Self, T) -> Result<(), Reason>,
    ) -> Result<(), Reason> {
        let items = items.into_iter();
        self.number(items.len() as u64);
        items.into_iter().try_for_each(|item| write(self, item))
    }
    pub fn option<T>(
        &mut self,
        item: Option<T>,
        write: impl FnOnce(&mut Self, T) -> Result<(), Reason>,
    ) -> Result<(), Reason> {
        self.byte(item.is_some().into());
        item.map_or(Ok(()), |item| write(self, item))
    }
    fn fields<'a>(
        &mut self,
        fields: impl IntoIterator<Item = (&'a Atom, &'a Value), IntoIter: ExactSizeIterator>,
    ) -> Result<(), Reason> {
        self.all(fields, |writer, (name, value)| {
            writer.atom(*name);
            writer.value(value)
        })
    }
    pub fn map(&mut self, map: &Map) -> Result<(), Reason> {
        self.all(map.iter(), |writer, (key, value)| {
            writer.value(key)?;
            writer.value(value)
        })
    }
    pub fn value(&mut self, value: &Value) -> Result<(), Reason> {
        with_stack(|| self.parts(value))
    }
    fn parts(&mut self, value: &Value) -> Result<(), Reason> {
        match value {
            Value::Nil => self.byte(0),
            Value::Bool(false) => self.byte(1),
            Value::Bool(true) => self.byte(2),
            Value::Int(number) => {
                self.byte(3);
                match i64::try_from(*number) {
                    // Small negative numbers are short as well.
                    Ok(number) => self.number(((number << 1) ^ (number >> 63)) as u64),
                    Err(_) => {
                        self.bytes.pop();
                        self.byte(4);
                        self.bytes.extend(number.to_le_bytes());
                    }
                }
            }
            Value::Float(number) => {
                self.byte(5);
                self.bytes.extend(number.to_bits().to_le_bytes());
            }
            Value::Decimal(number) => {
                self.byte(6);
                // The number of digits after the point is a part of it.
                let (digits, scale) = number.as_bigint_and_exponent();
                self.text(&format!("{digits}e{}", -i128::from(scale)));
            }
            Value::Atom(atom) => {
                self.byte(7);
                self.atom(*atom);
            }
            Value::Str(text) => {
                self.byte(8);
                self.text(text);
            }
            Value::Binary(bytes) => {
                self.byte(9);
                self.block(bytes);
            }
            Value::CiString(text) => {
                self.byte(10);
                self.text(&text.string);
                self.byte(text.casted.into());
                self.byte(match text.case {
                    None => 0,
                    Some(Casing::Lower) => 1,
                    Some(Casing::Upper) => 2,
                });
            }
            Value::Date(date) => {
                self.byte(11);
                self.text(&date.to_string());
            }
            Value::Time(time) => {
                self.byte(12);
                self.text(&time.to_string());
            }
            Value::NaiveDateTime(datetime) => {
                self.byte(13);
                self.text(&datetime.to_string());
            }
            Value::DateTime(datetime) => {
                self.byte(14);
                self.text(&datetime.civil().to_string());
            }
            Value::Duration(duration) => {
                self.byte(15);
                let Duration { year, month, week, day, hour, minute, second, microsecond } =
                    **duration;
                for part in [year, month, week, day, hour, minute, second, microsecond.0] {
                    self.bytes.extend(part.to_le_bytes());
                }
                self.byte(microsecond.1);
            }
            Value::List(items) => {
                self.byte(16);
                self.all(&**items, Writer::value)?;
            }
            Value::Tuple(items) => {
                self.byte(17);
                self.all(&**items, Writer::value)?;
            }
            Value::Map(map) => {
                self.byte(18);
                self.map(map)?;
            }
            Value::Keyword(keyword) => {
                self.byte(19);
                self.fields(keyword.0.iter().map(|(name, value)| (name, value)))?;
            }
            Value::Record(record) => {
                self.byte(20);
                self.record(record)?;
            }
            Value::Struct(value) => {
                self.byte(21);
                self.atom(value.name);
                self.fields(&value.fields)?;
            }
            Value::Union(union) => {
                self.byte(22);
                self.atom(union.type_name);
                self.value(&union.value)?;
            }
            Value::Range(range) => {
                self.byte(23);
                self.option(range.lower.as_ref(), Writer::value)?;
                self.option(range.upper.as_ref(), Writer::value)?;
                self.byte(match range.bounds {
                    Bounds::IncludeLower => 0,
                    Bounds::Inclusive => 1,
                    Bounds::Exclusive => 2,
                    Bounds::IncludeUpper => 3,
                });
                self.byte(range.empty.into());
            }
            Value::Vector(vector) => {
                self.byte(24);
                self.number(vector.0.len() as u64);
                self.bytes
                    .extend(vector.0.iter().flat_map(|number| number.to_bits().to_le_bytes()));
            }
            Value::NotLoaded(field) => {
                self.byte(25);
                self.atom(field.field);
                self.byte(kind_to_byte(field.kind));
                self.option(field.resource, |writer, resource| {
                    writer.atom(resource.name());
                    Ok(())
                })?;
            }
            Value::ForbiddenField(field) => {
                self.byte(26);
                self.atom(field.field);
                self.byte(kind_to_byte(field.kind));
                self.value(&field.original_value)?;
            }
            Value::Type(type_) if self.is_key => {
                self.byte(101);
                self.atom(type_.name());
            }
            Value::Resource(resource) if self.is_key => {
                self.byte(102);
                self.atom(resource.name());
            }
            Value::Domain(domain) if self.is_key => {
                self.byte(103);
                self.atom(domain.name());
            }
            Value::Regex(regex) if self.is_key => {
                self.byte(104);
                self.text(regex.0.as_str());
            }
            Value::Encrypted(_) | Value::Hmac(_) => return Err("it has encrypted values".into()),
            Value::Function(_) | Value::Regex(_) | Value::Expr(_) | Value::File(_) => {
                return Err("it has functions, files or expressions as values".into());
            }
            _ => return Err("it has values of a kind that can not be written".into()),
        }
        Ok(())
    }
    pub fn record(&mut self, record: &Record) -> Result<(), Reason> {
        let Record { resource, fields, calculations, aggregates, metadata, state } = record;
        self.atom(resource.name());
        self.byte(match state {
            RecordState::Built => 0,
            RecordState::Loaded => 1,
            RecordState::Deleted => 2,
        });
        self.fields(fields)?;
        self.map(calculations)?;
        self.map(aggregates)?;
        self.map(metadata)
    }
}
fn kind_to_byte(kind: NotLoadedType) -> u8 {
    match kind {
        NotLoadedType::Relationship => 0,
        NotLoadedType::Calculation => 1,
        NotLoadedType::Aggregate => 2,
        NotLoadedType::Attribute => 3,
    }
}

/// `None` everywhere means that the bytes were written by something else.
struct Reader<'a> {
    bytes: &'a [u8],
    atoms: Vec<Atom>,
}
impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        let bytes = bytes.strip_prefix(&[FORMAT])?;
        Some(Reader { bytes, atoms: vec![] })
    }
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.bytes.split_at_checked(length)?;
        self.bytes = rest;
        Some(taken)
    }
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }
    fn byte(&mut self) -> Option<u8> {
        Some(self.array::<1>()?[0])
    }
    fn bool(&mut self) -> Option<bool> {
        match self.byte()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
    fn number(&mut self) -> Option<u64> {
        let mut number = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            number |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Some(number);
            }
        }
        None
    }
    fn length(&mut self) -> Option<usize> {
        let length = usize::try_from(self.number()?).ok()?;
        // Nothing is shorter than a byte.
        (length <= self.bytes.len()).then_some(length)
    }
    fn block(&mut self) -> Option<&'a [u8]> {
        let length = self.length()?;
        self.take(length)
    }
    fn text(&mut self) -> Option<&'a str> {
        std::str::from_utf8(self.block()?).ok()
    }
    fn parsed<T: std::str::FromStr>(&mut self) -> Option<T> {
        self.text()?.parse().ok()
    }
    fn atom(&mut self) -> Option<Atom> {
        match self.number()?.checked_sub(1) {
            Some(number) => self.atoms.get(usize::try_from(number).ok()?).copied(),
            None => {
                let atom = Atom::new(self.text()?);
                self.atoms.push(atom);
                Some(atom)
            }
        }
    }
    fn all<T>(&mut self, read: impl Fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let length = self.length()?;
        (0..length).map(|_| read(self)).collect()
    }
    fn option<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<Option<T>> {
        if self.bool()? { read(self).map(Some) } else { Some(None) }
    }
    fn field(&mut self) -> Option<(Atom, Value)> {
        Some((self.atom()?, self.value()?))
    }
    fn map(&mut self) -> Option<Map> {
        let pairs = self.all(|reader| Some((reader.value()?, reader.value()?)))?;
        Some(Map(pairs.into_iter().collect()))
    }
    fn resource(&mut self) -> Option<Resource> {
        Resource::lookup(self.atom()?)
    }
    fn kind(&mut self) -> Option<NotLoadedType> {
        Some(match self.byte()? {
            0 => NotLoadedType::Relationship,
            1 => NotLoadedType::Calculation,
            2 => NotLoadedType::Aggregate,
            3 => NotLoadedType::Attribute,
            _ => return None,
        })
    }
    fn value(&mut self) -> Option<Value> {
        with_stack(|| self.parts())
    }
    fn parts(&mut self) -> Option<Value> {
        Some(match self.byte()? {
            0 => Value::Nil,
            1 => Value::Bool(false),
            2 => Value::Bool(true),
            3 => {
                let number = self.number()?;
                Value::Int(i128::from((number >> 1) as i64 ^ -((number & 1) as i64)))
            }
            4 => Value::Int(i128::from_le_bytes(self.array()?)),
            5 => Value::Float(f64::from_bits(u64::from_le_bytes(self.array()?))),
            6 => Value::Decimal(Arc::new(self.parsed()?)),
            7 => Value::Atom(self.atom()?),
            8 => Value::str(self.text()?),
            9 => Value::binary(self.block()?),
            10 => {
                let string = self.text()?.to_owned();
                let casted = self.bool()?;
                let case = match self.byte()? {
                    0 => None,
                    1 => Some(Casing::Lower),
                    2 => Some(Casing::Upper),
                    _ => return None,
                };
                Value::CiString(Arc::new(CiString { string, casted, case }))
            }
            11 => Value::Date(self.parsed()?),
            12 => Value::Time(self.parsed()?),
            13 => Value::NaiveDateTime(self.parsed()?),
            14 => Value::DateTime(UtcDateTime::from_civil(self.parsed()?)),
            15 => {
                let mut part = || Some(i64::from_le_bytes(self.array()?));
                let mut duration = Duration {
                    year: part()?,
                    month: part()?,
                    week: part()?,
                    day: part()?,
                    hour: part()?,
                    minute: part()?,
                    second: part()?,
                    microsecond: (part()?, 0),
                };
                duration.microsecond.1 = self.byte()?;
                Value::Duration(Arc::new(duration))
            }
            16 => Value::List(Arc::new(self.all(Reader::value)?)),
            17 => Value::Tuple(Arc::new(self.all(Reader::value)?)),
            18 => Value::map(self.map()?),
            19 => Value::keyword(Keyword(self.all(Reader::field)?)),
            20 => Value::Record(Arc::new(self.record()?)),
            21 => {
                let mut value = StructValue::new(self.atom()?);
                value.fields = self.all(Reader::field)?.into_iter().collect();
                Value::Struct(Arc::new(value))
            }
            22 => {
                let type_name = self.atom()?;
                Value::Union(Arc::new(Union { type_name, value: self.value()? }))
            }
            23 => {
                let lower = self.option(Reader::value)?;
                let upper = self.option(Reader::value)?;
                let bounds = match self.byte()? {
                    0 => Bounds::IncludeLower,
                    1 => Bounds::Inclusive,
                    2 => Bounds::Exclusive,
                    3 => Bounds::IncludeUpper,
                    _ => return None,
                };
                Value::Range(Arc::new(Range { lower, upper, bounds, empty: self.bool()? }))
            }
            24 => {
                let numbers =
                    self.all(|reader| Some(f32::from_bits(u32::from_le_bytes(reader.array()?))))?;
                Value::Vector(Arc::new(Vector(numbers)))
            }
            25 => {
                let (field, kind) = (self.atom()?, self.kind()?);
                let resource = self.option(Reader::resource)?;
                Value::NotLoaded(Arc::new(NotLoaded { field, kind, resource }))
            }
            26 => {
                let (field, kind) = (self.atom()?, self.kind()?);
                let original_value = self.value()?;
                Value::ForbiddenField(Arc::new(ForbiddenField { field, kind, original_value }))
            }
            _ => return None,
        })
    }
    fn record(&mut self) -> Option<Record> {
        Some(Record {
            resource: self.resource()?,
            state: match self.byte()? {
                0 => RecordState::Built,
                1 => RecordState::Loaded,
                2 => RecordState::Deleted,
                _ => return None,
            },
            fields: self.all(Reader::field)?.into_iter().collect(),
            calculations: self.map()?,
            aggregates: self.map()?,
            metadata: self.map()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether everything about a value comes back, also what `==` does not look at.
    #[track_caller]
    fn comes_back(value: Value) {
        let bytes = value_to_bytes(&value).unwrap();
        let read = value_from_bytes(&bytes).unwrap();
        assert_eq!(value, read);
        assert_eq!(format!("{value:?}"), format!("{read:?}"));
        // Every cut leads to nothing, and not to a panic.
        assert!((0..bytes.len()).all(|end| value_from_bytes(&bytes[..end]).is_none()));
    }

    #[test]
    fn values_come_back_as_they_were() {
        let numbers = [0, 1, -1, 63, -64, 300, i128::from(i64::MIN), i128::MAX, i128::MIN];
        comes_back(Value::list(numbers));
        comes_back(Value::list([0.0, -0.0, 1.5, f64::INFINITY]));
        for number in ["1.50", "150", "-0.001", "1.5e10", "0.00", "12345678901234567890.123456789"]
        {
            comes_back(Value::Decimal(Arc::new(number.parse().unwrap())));
        }
        comes_back(Value::tuple([Value::atom("paid"), "paid".into(), Value::Nil, true.into()]));
        comes_back(Value::binary([0, 255]));
        for case in [None, Some(Casing::Lower)] {
            comes_back(Value::CiString(Arc::new(CiString::with_case("Ada@Example.com", case))));
        }
        comes_back(Value::Date("2026-02-28".parse().unwrap()));
        comes_back(Value::Time("23:59:59.000001".parse().unwrap()));
        comes_back(Value::NaiveDateTime("2026-02-28T01:02:03".parse().unwrap()));
        comes_back(Value::DateTime(UtcDateTime::now()));
        let duration =
            Duration { month: 1, second: -5, microsecond: (120_000, 2), ..Duration::default() };
        comes_back(Value::Duration(Arc::new(duration)));
        let range = Range { lower: Some(1.into()), bounds: Bounds::Exclusive, ..Range::default() };
        comes_back(Value::Range(Arc::new(range)));
        comes_back(Value::union("text", "hello"));
        comes_back(Value::Vector(Arc::new(Vector(vec![0.5, -1.0]))));
        comes_back(Value::keyword(Keyword::new().with("a", 1).with("a", 2)));
        comes_back(Value::map(Map::new().with("a", Value::Nil).with("b", Map::new())));
        let mut value = StructValue::new("MyApp.Address");
        value.fields.insert(Atom::new("city"), "Taipei".into());
        comes_back(Value::Struct(Arc::new(value)));
        let hidden = |original_value: Value| ForbiddenField {
            field: Atom::new("price"),
            kind: NotLoadedType::Attribute,
            original_value,
        };
        let bytes = value_to_bytes(&Value::ForbiddenField(Arc::new(hidden(5.into())))).unwrap();
        let Some(Value::ForbiddenField(read)) = value_from_bytes(&bytes) else { panic!() };
        assert_eq!(read.original_value, 5.into());
    }
    #[test]
    fn what_can_not_be_written_is_refused() {
        assert!(value_to_bytes(&Value::list([Value::opaque(1)])).is_err());
        assert!(value_from_bytes(&[FORMAT, 200]).is_none());
        assert!(value_from_bytes(&[FORMAT + 1, 0]).is_none());
    }
}
