//! The options that types accept, and their validation.

use super::{TypeRef, registry};
use crate::value::{RegexValue, keyword_items};
use crate::{Atom, Keyword, Value};
use std::fmt;
use std::sync::Arc;

/// The accepted shape of a constraint value.
#[derive(Clone, Debug, PartialEq)]
pub enum ConstraintKind {
    Any,
    Bool,
    Integer,
    NonNegInteger,
    PosInteger,
    Number,
    Atom,
    String,
    /// A regex, or a string that is compiled to one.
    Regex,
    Function,
    /// A type, or the name of one. Arrays are `{:array, type}` tuples.
    Type,
    Resource,
    Map,
    /// Any list.
    List,
    KeywordList,
    /// A keyword list with these keys.
    Keys(Vec<ConstraintSpec>),
    /// A keyword list where every value is a keyword list with these keys.
    EachKeys(Vec<ConstraintSpec>),
    /// A list of values of one kind.
    ListOf(Box<ConstraintKind>),
    /// Like `ListOf`, but a single value is wrapped in a list.
    WrapList(Box<ConstraintKind>),
    /// One of a set of atoms or values.
    OneOf(Vec<Value>),
    /// Any of several kinds.
    Or(Vec<ConstraintKind>),
    /// Validated and converted by a function that says what is wrong with an invalid value.
    Custom(ConstraintFn),
}
/// See [`ConstraintKind::Custom`].
#[derive(Clone, Copy)]
pub struct ConstraintFn(pub fn(Value) -> Result<Value, String>);
impl fmt::Debug for ConstraintFn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ConstraintFn")
    }
}
impl PartialEq for ConstraintFn {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.0, other.0)
    }
}

/// Describes a supported constraint of a type.
#[derive(Clone, Debug, PartialEq)]
pub struct ConstraintSpec {
    pub name: Atom,
    pub kind: ConstraintKind,
    pub default: Option<Value>,
    pub required: bool,
    pub doc: &'static str,
}
impl ConstraintSpec {
    pub fn new(name: &str, kind: ConstraintKind, doc: &'static str) -> Self {
        ConstraintSpec { name: Atom::new(name), kind, default: None, required: false, doc }
    }
    pub fn default(mut self, value: impl Into<Value>) -> Self {
        self.default = Some(value.into());
        self
    }
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
}

/// The constraints of arrays (`{:array, type}`).
pub fn array_constraints() -> Vec<ConstraintSpec> {
    use ConstraintKind::*;
    vec![
        ConstraintSpec::new("min_length", NonNegInteger, "A minimum length for the items."),
        ConstraintSpec::new("items", Any, "A schema for individual items."),
        ConstraintSpec::new("max_length", NonNegInteger, "A maximum length for the items."),
        ConstraintSpec::new("nil_items?", Bool, "Whether or not the list can contain nil items.")
            .default(false),
        ConstraintSpec::new(
            "remove_nil_items?",
            Bool,
            "Whether or not to remove the nil items from the list instead of adding errors.",
        )
        .default(false),
        ConstraintSpec::new(
            "empty_values",
            List,
            "A set of values that, if encountered, will be considered an empty list.",
        )
        .default(Value::list([""])),
    ]
}

/// Checks and converts constraints, and adds the defaults (`Spark.Options.validate/2`). Reports the
/// first problem.
pub fn validate(specs: &[ConstraintSpec], constraints: Keyword) -> Result<Keyword, String> {
    let received = Value::list(constraints.keys());
    let mut out = Keyword::new();
    for (key, value) in constraints {
        let Some(spec) = specs.iter().find(|spec| spec.name == key) else {
            let valid = Value::list(specs.iter().map(|spec| spec.name));
            return Err(format!("unknown options [{key:?}], valid options are: {valid:?}"));
        };
        out.0.push((key, validate_value(&spec.kind, &Label::Option(key), value)?));
    }
    if let Some(spec) = specs.iter().rfind(|spec| spec.required && !out.has_key(spec.name)) {
        return Err(format!(
            "required {:?} option not found, received options: {received:?}",
            spec.name
        ));
    }
    let given = out.len();
    for spec in specs {
        if let Some(default) = &spec.default
            && !out.0[..given].iter().any(|(name, _)| *name == spec.name)
        {
            let default = match &spec.kind {
                // The defaults of the nested options are only added to what is given.
                ConstraintKind::Keys(_) | ConstraintKind::EachKeys(_) => default.clone(),
                kind => validate_value(kind, &Label::Option(spec.name), default.clone())?,
            };
            out.0.push((spec.name, default));
        }
    }
    Ok(out)
}

/// What an error is about.
enum Label {
    Option(Atom),
    Item(usize),
}
impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Label::Option(name) => write!(f, "{name:?} option"),
            Label::Item(index) => write!(f, "list element at position {index}"),
        }
    }
}
/// Adds the key of an option to an error in its value.
fn at_label(label: &Label, error: String) -> String {
    match label {
        Label::Option(key) => in_options(*key, &error),
        Label::Item(_) => error,
    }
}

fn validate_value(kind: &ConstraintKind, label: &Label, value: Value) -> Result<Value, String> {
    use ConstraintKind::*;
    let invalid = |expected: &str, value: &Value| {
        Err(format!("invalid value for {label}: expected {expected}, got: {value:?}"))
    };
    match kind {
        Any => Ok(value),
        Bool if matches!(value, Value::Bool(_)) => Ok(value),
        Bool => invalid("boolean", &value),
        Integer if matches!(value, Value::Int(_)) => Ok(value),
        Integer => invalid("integer", &value),
        NonNegInteger if value.as_int().is_some_and(|i| i >= 0) => Ok(value),
        NonNegInteger => invalid("non negative integer", &value),
        PosInteger if value.as_int().is_some_and(|i| i > 0) => Ok(value),
        PosInteger => invalid("positive integer", &value),
        Number if matches!(value, Value::Int(_) | Value::Float(_) | Value::Decimal(_)) => Ok(value),
        Number => invalid("integer or float", &value),
        Atom if is_atom(&value) => Ok(value),
        Atom => invalid("atom", &value),
        String if matches!(value, Value::Str(_)) => Ok(value),
        String => invalid("string", &value),
        Regex if value.is_nil() => Ok(value),
        Regex => match to_regex(&value) {
            Some(Ok(regex)) => Ok(Value::Regex(Arc::new(RegexValue(regex)))),
            Some(Err(error)) => {
                Err(format!("invalid value for {label}: could not compile regex. Reason: {error}"))
            }
            None => invalid("regex, string, or {pattern, flags} tuple", &value),
        },
        Function if matches!(value, Value::Function(_)) => Ok(value),
        Function => invalid("function", &value),
        Type => match type_from_value(&value) {
            Some(type_) => Ok(Value::Type(type_)),
            None => invalid("a type", &value),
        },
        Resource if is_resource(&value) => Ok(value),
        Resource => invalid("a resource", &value),
        Map if matches!(value, Value::Map(_)) => Ok(value),
        Map => invalid("map", &value),
        List => match value {
            Value::List(_) | Value::Keyword(_) => Ok(value),
            value => invalid("list", &value),
        },
        KeywordList => match value.to_keyword() {
            Some(keyword) => Ok(Value::keyword(keyword)),
            None => invalid("keyword list", &value),
        },
        Keys(specs) => match value.to_keyword() {
            Some(keyword) => {
                validate(specs, keyword).map(Value::keyword).map_err(|error| at_label(label, error))
            }
            None => invalid("keyword list", &value),
        },
        EachKeys(specs) => match value.to_keyword() {
            Some(entries) => entries
                .into_iter()
                .map(|(name, value)| {
                    let kind = Keys(specs.clone());
                    let value = validate_value(&kind, &Label::Option(name), value);
                    value.map(|value| (name, value)).map_err(|error| at_label(label, error))
                })
                .collect::<Result<Vec<_>, _>>()
                .map(|entries| Value::keyword(Keyword(entries))),
            None => invalid("keyword list", &value),
        },
        ListOf(kind) => match value {
            Value::List(items) => validate_items(kind, label, &items),
            value => invalid("list", &value),
        },
        WrapList(kind) => match value {
            Value::Keyword(pairs) => validate_items(kind, label, &keyword_items(&pairs)),
            value => validate_items(kind, label, &value.wrap_list()),
        },
        OneOf(values) if values.contains(&value) => Ok(value),
        OneOf(values) => invalid(&format!("one of {:?}", Value::from(values.clone())), &value),
        Or(kinds) => {
            let mut reasons = vec![];
            for kind in kinds {
                match validate_value(kind, label, value.clone()) {
                    Ok(value) => return Ok(value),
                    Err(reason) => reasons.push(format!("  * {reason}")),
                }
            }
            reasons.reverse();
            Err(format!(
                "expected {label} to match at least one given type, but didn't match any. Here are \
                 the reasons why it didn't match each of the allowed types:\n\n{}",
                reasons.join("\n")
            ))
        }
        Custom(ConstraintFn(f)) => {
            f(value).map_err(|error| format!("invalid value for {label}: {error}"))
        }
    }
}
/// Adds the key of a nested keyword list to an error.
pub fn in_options(key: Atom, error: &str) -> String {
    match error.rsplit_once(" (in options [") {
        Some((message, path)) => format!("{message} (in options [{key:?}, {path}"),
        None => format!("{error} (in options [{key:?}])"),
    }
}
fn validate_items(kind: &ConstraintKind, label: &Label, items: &[Value]) -> Result<Value, String> {
    let items: Result<Vec<Value>, _> = items
        .iter()
        .enumerate()
        .map(|(index, item)| validate_value(kind, &Label::Item(index), item.clone()))
        .collect();
    items.map(Value::from).map_err(|error| format!("invalid list in {label}: {error}"))
}

fn is_atom(value: &Value) -> bool {
    use Value::*;
    matches!(value, Atom(_) | Bool(_) | Nil | Type(_) | Resource(_) | Domain(_))
}
/// `None` when the value can not be a regex at all. `{source, modifiers}` is accepted as well.
fn to_regex(value: &Value) -> Option<Result<regex::Regex, regex::Error>> {
    match value {
        Value::Regex(regex) => Some(Ok(regex.0.clone())),
        Value::Str(source) => Some(regex::Regex::new(source)),
        Value::Tuple(parts) => match &parts[..] {
            [Value::Str(source), Value::Str(modifiers)] => {
                // `u` is always on in Rust.
                let flags: std::string::String = modifiers.chars().filter(|c| *c != 'u').collect();
                Some(match flags.as_str() {
                    "" => regex::Regex::new(source),
                    flags => regex::Regex::new(&format!("(?{flags}){source}")),
                })
            }
            _ => None,
        },
        _ => None,
    }
}

/// Whether a value is a resource, or a lazy reference to one as written by the macros. The reference
/// is not resolved, since definitions can refer to each other.
fn is_resource(value: &Value) -> bool {
    match value {
        Value::Resource(_) => true,
        Value::Opaque(value) => value.downcast_ref::<crate::ResourceRef>().is_some(),
        _ => false,
    }
}

/// Reads a type from a value: a type, the name of one, or an `{:array, type}` tuple.
pub fn type_from_value(value: &Value) -> Option<TypeRef> {
    match value {
        Value::Type(type_) => Some(type_.clone()),
        Value::Atom(_) | Value::Str(_) => registry::get_type(value.as_text()?),
        Value::Resource(resource) if resource.is_embedded() => Some(TypeRef::from(*resource)),
        Value::Tuple(parts) => match &parts[..] {
            [Value::Atom(array), inner] if array.as_str() == "array" => {
                type_from_value(inner).map(TypeRef::array)
            }
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{kw, list};

    fn check(kind: ConstraintKind, value: impl Into<Value>) -> Result<Value, String> {
        validate(&[ConstraintSpec::new("min", kind, "")], kw! { min: value.into() })
            .map(|k| k.fetch("min"))
    }

    #[test]
    fn unknown_required_and_default() {
        let specs = [
            ConstraintSpec::new("min", ConstraintKind::Integer, ""),
            ConstraintSpec::new("trim?", ConstraintKind::Bool, "").default(true),
        ];
        assert_eq!(validate(&specs, kw! { min: 1 }), Ok(kw! { min: 1, "trim?": true }));
        assert_eq!(validate(&specs, kw! { "trim?": false }), Ok(kw! { "trim?": false }));
        assert_eq!(
            validate(&specs, kw! { foo: 1 }).unwrap_err(),
            "unknown options [:foo], valid options are: [:min, :trim?]"
        );
        let required = [ConstraintSpec::new("keys", ConstraintKind::Any, "").required()];
        assert_eq!(
            validate(&required, kw! {}).unwrap_err(),
            "required :keys option not found, received options: []"
        );
    }

    #[test]
    fn kinds() {
        use ConstraintKind::*;
        assert_eq!(
            check(Integer, "a").unwrap_err(),
            "invalid value for :min option: expected integer, got: \"a\""
        );
        assert_eq!(
            check(NonNegInteger, -1).unwrap_err(),
            "invalid value for :min option: expected non negative integer, got: -1"
        );
        let one_of = OneOf(vec![Value::atom("a"), Value::atom("b")]);
        assert_eq!(
            check(one_of.clone(), 1).unwrap_err(),
            "invalid value for :min option: expected one of [:a, :b], got: 1"
        );
        assert_eq!(
            check(WrapList(Box::new(one_of)), Value::atom("a")),
            Ok(list![Value::atom("a")])
        );
        assert!(matches!(check(Regex, "a+"), Ok(Value::Regex(_))));
        assert!(check(Regex, "(").is_err());
        let array = Value::tuple([Value::atom("array"), Value::atom("uuid")]);
        assert_eq!(check(Type, array), Ok(TypeRef::array("uuid").into()));
        assert!(check(Type, Value::atom("nope")).is_err());
        assert_eq!(
            check(Keys(vec![ConstraintSpec::new("a", Bool, "")]), Value::keyword(kw! { b: 1 }))
                .unwrap_err(),
            "unknown options [:b], valid options are: [:a] (in options [:min])"
        );
        assert_eq!(
            in_options(crate::atom!("fields"), "invalid (in options [:foo])"),
            "invalid (in options [:fields, :foo])"
        );
    }
}
