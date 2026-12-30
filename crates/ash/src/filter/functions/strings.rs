//! Functions on strings. Case insensitive strings are accounted for in every argument.

use super::{any_can_return_nil, first_can_return_nil};
use crate::config::LengthCount;
use crate::expr::function::Evaluated;
use crate::expr::{Function, FunctionExpr, FunctionRef};
use crate::value::{CiString, lowercase};
use crate::{AshError, Atom, Expr, Keyword, Result, Value, atom, kw, signatures};
use std::borrow::Cow;
use unicode_segmentation::UnicodeSegmentation;

fn is_case_insensitive(value: &Value) -> bool {
    matches!(value, Value::CiString(_))
}
/// The two strings in the form to compare them, or `None` when one is not a string.
fn comparable_strings<'a>(
    left: &'a Value,
    right: &'a Value,
) -> Option<(Cow<'a, str>, Cow<'a, str>)> {
    let fold = is_case_insensitive(left) || is_case_insensitive(right);
    let comparable = |value: &'a Value| {
        let text = value.as_str()?;
        Some(if fold { Cow::Owned(lowercase(text)) } else { Cow::Borrowed(text) })
    };
    Some((comparable(left)?, comparable(right)?))
}
/// Evaluates a test on two strings.
fn test(args: &[Value], test: impl Fn(&str, &str) -> bool) -> Result<Evaluated> {
    Ok(match args {
        [left, right] => comparable_strings(left, right)
            .map_or(Evaluated::Unknown, |(left, right)| test(&left, &right).into()),
        _ => Evaluated::Unknown,
    })
}

macro_rules! string_test {
    ($(#[$doc:meta])* $type_:ident, $name:literal, $test:expr) => {
        $(#[$doc])*
        pub struct $type_;
        impl Function for $type_ {
            signatures! {
                ["string", "string"] => "boolean",
                ["string", "ci_string"] => "boolean",
                ["ci_string", "string"] => "boolean",
                ["ci_string", "ci_string"] => "boolean",
            }
            fn name(&self) -> Atom {
                atom!($name)
            }
            fn predicate(&self) -> bool {
                true
            }
            fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
                test(args, $test)
            }
            fn can_return_nil(&self, args: &[Expr]) -> bool {
                any_can_return_nil(args)
            }
        }
    };
}
string_test!(
    /// `contains(string, substring)`
    Contains,
    "contains",
    |left, right| left.contains(right)
);
string_test!(
    /// `string_starts_with(string, prefix)`
    StringStartsWith,
    "string_starts_with",
    |left, right| left.starts_with(right)
);
string_test!(
    /// `string_ends_with(string, suffix)`
    StringEndsWith,
    "string_ends_with",
    |left, right| left.ends_with(right)
);

macro_rules! string_map {
    ($(#[$doc:meta])* $type_:ident, $name:literal, $map:expr) => {
        $(#[$doc])*
        pub struct $type_;
        impl Function for $type_ {
            signatures! {
                ["string"] => "string",
                ["ci_string"] => "ci_string",
            }
            fn name(&self) -> Atom {
                atom!($name)
            }
            fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
                let map: fn(&str) -> String = $map;
                Ok(match args {
                    [Value::CiString(value)] => CiString::new(map(value.as_str())).into(),
                    [Value::Str(value)] => map(value).into(),
                    _ => Evaluated::Unknown,
                })
            }
            fn can_return_nil(&self, args: &[Expr]) -> bool {
                first_can_return_nil(args)
            }
        }
    };
}
string_map!(
    /// `string_downcase(string)`
    StringDowncase,
    "string_downcase",
    lowercase
);
string_map!(
    /// `string_trim(string)`: removes whitespace from both ends.
    StringTrim,
    "string_trim",
    |value| value.trim().to_owned()
);

/// `string_join(strings)` or `string_join(strings, joiner)`: joins the strings that are not `nil`.
pub struct StringJoin;
impl Function for StringJoin {
    signatures! {
        ["[string]"] => "string",
        ["[string]", "string"] => "string",
        ["[string]", "ci_string"] => "ci_string",
        ["[ci_string]"] => "ci_string",
        ["[ci_string]", "ci_string"] => "ci_string",
    }
    fn name(&self) -> Atom {
        atom!("string_join")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        let empty = Value::str("");
        let (values, joiner) = match args {
            [Value::List(values)] => (values, &empty),
            [Value::List(values), joiner] => (values, joiner),
            _ => return Ok(Evaluated::Unknown),
        };
        let texts: Vec<&str> = values.iter().filter_map(Value::as_str).collect();
        let joined = texts.join(joiner.as_str().unwrap_or_default());
        let is_ci = is_case_insensitive(joiner) || values.iter().any(is_case_insensitive);
        Ok(if is_ci { CiString::new(joined).into() } else { joined.into() })
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}

const LENGTH_UNITS: [&str; 3] = ["graphemes", "codepoints", "bytes"];

/// The number of graphemes, codepoints or bytes of a string.
pub fn string_length(value: &str, count: LengthCount) -> usize {
    match count {
        LengthCount::Graphemes => value.graphemes(true).count(),
        LengthCount::Codepoints => value.chars().count(),
        LengthCount::Bytes => value.len(),
    }
}

/// `string_length(string)` or `string_length(string, unit)`, where the unit is `:graphemes`,
/// `:codepoints` or `:bytes`. The default is
/// [`default_string_length_count`](crate::config::Config::default_string_length_count).
///
/// Data layers can usually not count graphemes. A grapheme can consist of any number of codepoints,
/// so use one of the other units to limit the size of a value.
pub struct StringLength;
impl StringLength {
    fn unit() -> Keyword {
        kw! { one_of: LENGTH_UNITS.map(Atom::new) }
    }
}
impl Function for StringLength {
    signatures! {
        ["string"] => "integer",
        ["ci_string"] => "integer",
        ["string", ("atom", StringLength::unit())] => "integer",
        ["ci_string", ("atom", StringLength::unit())] => "integer",
    }
    fn name(&self) -> Atom {
        atom!("string_length")
    }
    fn build(&self, this: FunctionRef, args: Vec<Expr>) -> Result<Expr> {
        if let [_, unit] = &args[..]
            && !unit
                .as_value()
                .and_then(Value::as_atom)
                .is_some_and(|unit| LENGTH_UNITS.contains(&unit.as_str()))
        {
            return Err(AshError::unknown(format!(
                "Invalid unit {unit:?} for string_length/2. Expected one of {:?}",
                Value::from(LENGTH_UNITS.map(Atom::new))
            )));
        }
        Ok(Expr::function(this, args))
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        let count = match args.get(1).and_then(Value::as_text) {
            Some("graphemes") => LengthCount::Graphemes,
            Some("codepoints") => LengthCount::Codepoints,
            Some("bytes") => LengthCount::Bytes,
            _ => crate::config::get().default_string_length_count,
        };
        Ok(match args.first().and_then(Value::as_str) {
            Some(value) => string_length(value, count).into(),
            None => Evaluated::Unknown,
        })
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}

/// `string_position(string, substring)`: where a string contains another one, starting at 0, or
/// `nil`.
pub struct StringPosition;
impl Function for StringPosition {
    signatures! {
        ["string", "string"] => "integer",
        ["string", "ci_string"] => "integer",
        ["ci_string", "string"] => "integer",
        ["ci_string", "ci_string"] => "integer",
    }
    fn name(&self) -> Atom {
        atom!("string_position")
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        let [left, right] = args else { return Ok(Evaluated::Unknown) };
        let Some((left, right)) = comparable_strings(left, right) else {
            return Ok(Evaluated::Unknown);
        };
        let position = left
            .split_once(&*right)
            .map(|(before, _)| string_length(before, LengthCount::Graphemes));
        Ok(position.into())
    }
}

/// `string_split(string)`, `string_split(string, delimiter)` or
/// `string_split(string, delimiter, trim?: true)`: splits by a delimiter, a space by default. With
/// `trim?`, empty strings are removed. When one of the strings is case insensitive, the result is
/// the case insensitive string without the delimiters.
pub struct StringSplit;
impl StringSplit {
    fn options() -> Keyword {
        let doc = "Whether or not to trim empty strings from the beginning or end of the result. \
                   Equivalent to the `trim` option to `String.split/3`";
        let trim = kw! { type: atom!("boolean"), default: false, doc: doc };
        kw! { fields: kw! { "trim?": trim } }
    }
}
impl Function for StringSplit {
    signatures! {
        ["string"] => "string",
        ["string", "string"] => "string",
        ["string", "string", ("keyword", StringSplit::options())] => "string",
        ["ci_string"] => "ci_string",
        ["ci_string", "string"] => "ci_string",
        ["ci_string", "ci_string"] => "ci_string",
        ["ci_string", "string", ("keyword", StringSplit::options())] => "ci_string",
        ["ci_string", "ci_string", ("keyword", StringSplit::options())] => "ci_string",
        ["string", "ci_string", ("keyword", StringSplit::options())] => "ci_string",
    }
    fn name(&self) -> Atom {
        atom!("string_split")
    }
    fn build(&self, this: FunctionRef, mut args: Vec<Expr>) -> Result<Expr> {
        if args.len() == 1 {
            args.push(" ".into());
        }
        if args.len() == 2 {
            args.push(Keyword::new().into());
        }
        Ok(Expr::function(this, args))
    }
    fn evaluate(&self, args: &[Value], _call: &FunctionExpr) -> Result<Evaluated> {
        let [value, delimiter, options @ ..] = args else { return Ok(Evaluated::Unknown) };
        let is_ci = is_case_insensitive(value) || is_case_insensitive(delimiter);
        let Some((value, delimiter)) = comparable_strings(value, delimiter) else {
            return Ok(Evaluated::Unknown);
        };
        let trim = options.first().is_some_and(|options| options.field("trim?").is_truthy());
        let mut parts: Vec<&str> = if delimiter.is_empty() {
            let graphemes = value.graphemes(true);
            std::iter::once("").chain(graphemes).chain(std::iter::once("")).collect()
        } else {
            value.split(&*delimiter).collect()
        };
        if trim {
            parts.retain(|part| !part.is_empty());
        }
        Ok(if is_ci { CiString::new(parts.concat()).into() } else { parts.into() })
    }
    fn can_return_nil(&self, args: &[Expr]) -> bool {
        first_can_return_nil(args)
    }
}
