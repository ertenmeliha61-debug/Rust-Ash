//! `Debug` renders values like Elixir's `inspect/1`; `Display` like `to_string/1`.

use super::datetime::nanoseconds;
use super::{
    Encrypted, Hmac, Opaque, Range, Record, StructValue, Union, UtcDateTime, Value, decimal,
};
use crate::process::with_stack_for_value;
use crate::query::{Aggregate, QueryCalculation};
use crate::{Atom, Keyword, atom};
use jiff::civil;
use std::cell::Cell;
use std::fmt::{self, Write as _};

thread_local! {
    /// Whether a record is being shown, which already names the resource of its fields.
    static IN_RECORD: Cell<bool> = const { Cell::new(false) };
}
struct InRecord {
    before: bool,
}
impl InRecord {
    fn enter() -> Self {
        Self { before: IN_RECORD.replace(true) }
    }
}
impl Drop for InRecord {
    fn drop(&mut self) {
        IN_RECORD.set(self.before);
    }
}

fn list(f: &mut fmt::Formatter<'_>, open: &str, items: &[Value], close: &str) -> fmt::Result {
    f.write_str(open)?;
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{item:?}")?;
    }
    f.write_str(close)
}

fn inspect_bytes(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    let bytes: Vec<String> = bytes.iter().map(u8::to_string).collect();
    write!(f, "<<{}>>", bytes.join(", "))
}
/// Whether a character is not a control character without a name.
fn is_printable(c: char) -> bool {
    !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}')
        || matches!(c, '\x07'..='\r' | '\x1b' | '\x7f')
}
/// Text with control characters that have no name is shown as bytes.
fn inspect_str(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    match text.chars().all(is_printable) {
        true => quote(f, text),
        false => inspect_bytes(f, text.as_bytes()),
    }
}
/// Text between quotes.
pub(crate) fn quote(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    f.write_char('"')?;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '#' if chars.peek() == Some(&'{') => f.write_str("\\#")?,
            '\x07' => f.write_str("\\a")?,
            '\x08' => f.write_str("\\b")?,
            '\x7f' => f.write_str("\\d")?,
            '\x1b' => f.write_str("\\e")?,
            '\x0c' => f.write_str("\\f")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            '\x0b' => f.write_str("\\v")?,
            c if is_confusing(c) => write!(f, "\\u{:04X}", c as u32)?,
            c if is_printable(c) => f.write_char(c)?,
            '\0' => f.write_str("\\0")?,
            c if c as u32 <= 0xff => write!(f, "\\x{:02X}", c as u32)?,
            c => write!(f, "\\x{{{:X}}}", c as u32)?,
        }
    }
    f.write_char('"')
}
/// The name of a value that is an atom in Elixir, but not a module.
pub(crate) fn name(value: &Value) -> Option<Atom> {
    match value {
        Value::Atom(name) => Some(*name),
        Value::Nil => Some(atom!("nil")),
        Value::Bool(true) => Some(atom!("true")),
        Value::Bool(false) => Some(atom!("false")),
        _ => None,
    }
}
/// `[{:a, 1}, {:b, 2}]` is the keyword list `[a: 1, b: 2]`.
fn pairs(items: &[Value]) -> Option<Keyword> {
    let pair = |item: &Value| match item.as_tuple()? {
        [key, value] => Some((name(key)?, value.clone())),
        _ => None,
    };
    let pairs: Option<Vec<_>> = items.iter().map(pair).collect();
    pairs.filter(|pairs| !pairs.is_empty()).map(Keyword)
}
fn inspect_regex(f: &mut fmt::Formatter<'_>, source: &str, flags: &str) -> fmt::Result {
    f.write_str("~r/")?;
    let mut escaped = false;
    for c in source.chars() {
        match c {
            '/' if !escaped => f.write_str("\\/")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            c if is_confusing(c) => write!(f, "\\u{:04X}", c as u32)?,
            c => f.write_char(c)?,
        }
        escaped = c == '\\' && !escaped;
    }
    write!(f, "/{flags}")
}
/// Characters that can not be seen, or that change how others are shown.
fn is_confusing(c: char) -> bool {
    matches!(
        c,
        '\u{a0}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{2000}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{205f}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffc}'
    )
}

/// Like `inspect/1`: whole numbers are written with all digits up to `1.0e16`.
fn inspect_float(value: f64) -> String {
    if (1.0..1.0e16).contains(&value.abs()) && value.trunc() == value {
        format!("{value:.1}")
    } else {
        shortest_float(value)
    }
}
/// Like `Float.to_string/1`: the shorter one of the notations with and without an exponent, and
/// always the one with an exponent for numbers that are too large to be exact.
pub(crate) fn shortest_float(value: f64) -> String {
    const EXACT: f64 = (1u64 << 53) as f64;
    if !value.is_finite() {
        return value.to_string();
    }
    let scientific = format!("{value:e}");
    let scientific = match scientific.split_once('e') {
        Some((digits, exponent)) if !digits.contains('.') => format!("{digits}.0e{exponent}"),
        _ => scientific,
    };
    let plain = format!("{value}");
    let plain = if plain.contains('.') { plain } else { format!("{plain}.0") };
    if value.abs() >= EXACT || scientific.len() < plain.len() && value != 0.0 {
        scientific
    } else {
        plain
    }
}

/// ISO 8601 with microseconds only when they are present, like `DateTime.to_iso8601/1`.
pub(crate) fn format_datetime(value: &UtcDateTime) -> String {
    format!("{}Z", format_naive(&value.civil(), 'T'))
}
/// Four digits for the year, also when it is negative.
pub(crate) fn format_date(value: civil::Date) -> String {
    let sign = if value.year() < 0 { "-" } else { "" };
    format!("{sign}{:04}-{:02}-{:02}", value.year().unsigned_abs(), value.month(), value.day())
}
pub(crate) fn format_naive(value: &civil::DateTime, separator: char) -> String {
    format!("{}{}{}", format_date(value.date()), separator, format_time(&value.time()))
}
/// ISO 8601 with microseconds, also when there are none.
pub(crate) fn format_time_usec(value: &civil::Time) -> String {
    format!("{}.{:06}", format_seconds(value), nanoseconds(*value) / 1000)
}
fn format_seconds(value: &civil::Time) -> String {
    format!("{:02}:{:02}:{:02}", value.hour(), value.minute(), value.second())
}
pub(crate) fn format_time(value: &civil::Time) -> String {
    if nanoseconds(*value) / 1000 == 0 { format_seconds(value) } else { format_time_usec(value) }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::List(_)
            | Value::Tuple(_)
            | Value::Map(_)
            | Value::Keyword(_)
            | Value::Record(_)
            | Value::Struct(_)
            | Value::Union(_)
            | Value::Opaque(_) => with_stack_for_value(|| self.fmt_parts(f)),
            value => value.fmt_parts(f),
        }
    }
}
impl Value {
    fn fmt_parts(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Nil => f.write_str("nil"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(i) => write!(f, "{i}"),
            Value::Float(v) => f.write_str(&inspect_float(*v)),
            Value::Decimal(d) => write!(f, "Decimal.new(\"{}\")", decimal::to_string(d)),
            Value::Atom(a) => write!(f, "{a:?}"),
            Value::Str(s) => inspect_str(f, s),
            // Text is a binary, too.
            Value::Binary(b) => match std::str::from_utf8(b) {
                Ok(text) => inspect_str(f, text),
                Err(_) => inspect_bytes(f, b),
            },
            Value::CiString(s) => {
                f.write_str("#Ash.CiString<")?;
                inspect_str(f, s.as_str())?;
                f.write_str(">")
            }
            Value::Date(d) => write!(f, "~D[{}]", format_date(*d)),
            Value::Time(t) => write!(f, "~T[{}]", format_time(t)),
            Value::NaiveDateTime(d) => write!(f, "~N[{}]", format_naive(d, ' ')),
            Value::DateTime(d) => write!(f, "~U[{}Z]", format_naive(&d.civil(), ' ')),
            Value::Duration(d) => write!(f, "{d:?}"),
            Value::List(l) => match pairs(l) {
                Some(pairs) => write!(f, "{pairs:?}"),
                None => list(f, "[", l, "]"),
            },
            Value::Tuple(l) => list(f, "{", l, "}"),
            Value::Map(m) => write!(f, "{m:?}"),
            Value::Keyword(k) => write!(f, "{k:?}"),
            Value::Record(r) => write!(f, "{r:?}"),
            Value::Struct(s) => write!(f, "{s:?}"),
            Value::Union(u) => write!(f, "{u:?}"),
            Value::Range(r) => write!(f, "{r:?}"),
            Value::Vector(v) => write!(f, "Ash.Vector.new({:?})", v.0),
            Value::Encrypted(e) => write!(f, "{e:?}"),
            Value::Hmac(e) => write!(f, "{e:?}"),
            Value::File(v) => write!(f, "{v:?}"),
            Value::Regex(r) => {
                let source = r.0.as_str();
                let flags = source.strip_prefix("(?").and_then(|rest| rest.split_once(')'));
                match flags {
                    Some((flags, source)) if flags.chars().all(|c| c.is_ascii_lowercase()) => {
                        inspect_regex(f, source, flags)
                    }
                    _ => inspect_regex(f, source, ""),
                }
            }
            Value::Function(v) => write!(f, "{v:?}"),
            Value::Type(t) => write!(f, "{t:?}"),
            Value::Resource(r) => write!(f, "{r:?}"),
            Value::Domain(d) => write!(f, "{d:?}"),
            Value::Expr(e) => write!(f, "{e:?}"),
            Value::NotLoaded(n) => {
                write!(f, "#Ash.NotLoaded<:{}, field: {:?}", n.kind.as_str(), n.field)?;
                if let Some(resource) = n.resource.filter(|_| !IN_RECORD.get()) {
                    write!(f, ", resource: {resource:?}")?;
                }
                f.write_char('>')
            }
            Value::ForbiddenField(n) => {
                write!(
                    f,
                    "#Ash.ForbiddenField<field: {:?}, type: :{}, ...>",
                    n.field,
                    n.kind.as_str()
                )
            }
            Value::Opaque(o) => write!(f, "{o:?}"),
        }
    }
}

impl Value {
    /// The text of values that have one (`String.Chars`): everything that is not a container,
    /// struct or function, and lists of characters and strings. `nil` is the empty string.
    pub fn to_text(&self) -> Option<String> {
        use Value::*;
        match self {
            Nil | Bool(_) | Int(_) | Float(_) | Decimal(_) | Atom(_) | Str(_) | CiString(_)
            | Date(_) | Time(_) | NaiveDateTime(_) | DateTime(_) | Type(_) | Resource(_)
            | Domain(_) => Some(self.to_string()),
            Binary(bytes) => String::from_utf8(bytes.to_vec()).ok(),
            List(items) => items
                .iter()
                .map(|item| match item {
                    Int(codepoint) => {
                        char::from_u32(u32::try_from(*codepoint).ok()?).map(String::from)
                    }
                    Str(_) | Binary(_) | List(_) => item.to_text(),
                    _ => None,
                })
                .collect(),
            _ => None,
        }
    }
}

impl super::NotLoadedType {
    pub fn as_str(&self) -> &'static str {
        match self {
            super::NotLoadedType::Relationship => "relationship",
            super::NotLoadedType::Calculation => "calculation",
            super::NotLoadedType::Aggregate => "aggregate",
            super::NotLoadedType::Attribute => "attribute",
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Nil => Ok(()),
            Value::Atom(a) => f.write_str(a.as_str()),
            Value::Str(s) => f.write_str(s),
            Value::CiString(s) => f.write_str(s.as_str()),
            Value::Decimal(d) => f.write_str(&decimal::to_string(d)),
            Value::Date(d) => f.write_str(&format_date(*d)),
            Value::Time(t) => f.write_str(&format_time(t)),
            Value::Float(v) => f.write_str(&shortest_float(*v)),
            Value::Duration(d) => write!(f, "{d}"),
            Value::NaiveDateTime(d) => f.write_str(&format_naive(d, ' ')),
            Value::DateTime(d) => write!(f, "{}Z", format_naive(&d.civil(), ' ')),
            other => write!(f, "{other:?}"),
        }
    }
}

/// Shows the fields that the resource wants to show, without sensitive ones.
impl fmt::Debug for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let _in_record = InRecord::enter();
        let fields = self.resource.inspect_fields().iter();
        let mut parts: Vec<String> =
            fields.filter_map(|name| Some(format!("{name}: {:?}", self.get(*name)?))).collect();
        let mut calculations = self.calculations.clone();
        calculations.0.retain(|name, _| !crate::query::is_internal(name));
        for (name, extra) in [("calculations", &calculations), ("aggregates", &self.aggregates)] {
            if !extra.is_empty() {
                parts.push(format!("{name}: {extra:?}"));
            }
        }
        write!(f, "%{:?}{{{}}}", self.resource, parts.join(", "))
    }
}
impl fmt::Debug for StructValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "%{}{{", self.name)?;
        for (i, (name, value)) in self.fields.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{name}: {value:?}")?;
        }
        f.write_str("}")
    }
}
impl fmt::Debug for Union {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "%Ash.Union{{value: {:?}, type: {:?}}}", self.value, self.type_name)
    }
}
impl fmt::Debug for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bound = |bound: &Option<Value>| bound.clone().unwrap_or_default();
        write!(
            f,
            "%Ash.Range{{lower: {:?}, upper: {:?}, bounds: :{:?}, empty?: {}}}",
            bound(&self.lower),
            bound(&self.upper),
            self.bounds.as_str(),
            self.empty
        )
    }
}
impl fmt::Debug for Encrypted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("#Ash.Encrypted<...>")
    }
}
impl fmt::Debug for Hmac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#Ash.HMAC<hash: {:?}, ...>", Value::binary(self.hash.clone()))
    }
}
impl fmt::Debug for Opaque {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(resource) = self.downcast_ref::<crate::ResourceRef>() {
            write!(f, "{resource:?}")
        } else if let Some(query) = self.downcast_ref::<crate::Query>() {
            write!(f, "{query:?}")
        } else if let Some(calculation) = self.downcast_ref::<QueryCalculation>() {
            write!(f, "{calculation:?}")
        } else if let Some(aggregate) = self.downcast_ref::<Aggregate>() {
            write!(f, "{aggregate:?}")
        } else {
            write!(f, "#Opaque<{:#x}>", self.address())
        }
    }
}
