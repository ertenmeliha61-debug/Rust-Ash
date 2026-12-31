//! Enum types (`Ash.Type.Enum`): a fixed set of atoms or strings, with labels and descriptions.
//!
//! The input for a value is the value itself, or its text in any case. Implement [`EnumType`] by
//! hand and use [`enum_type`] to accept other input, or to compute labels and descriptions.

use super::{Atomic, StorageType, Type, TypeRef, TypeResult, registry};
use crate::error::{ErrorKind, TypeError};
use crate::expr::Expr;
use crate::generator::Gen;
use crate::gettext::error_message;
use crate::value::lowercase;
use crate::{Atom, Keyword, Labels, Map, Value, atom};
use rand::Rng;

/// A value of an enum.
#[derive(Clone, Debug, PartialEq)]
pub struct EnumValue {
    /// An atom or a string.
    pub value: Value,
    /// Defaults to a readable form of the value.
    pub label: Option<String>,
    /// What it is called in several languages. Without a `label`, the English one is it.
    pub labels: Labels,
    pub description: Option<String>,
}
impl EnumValue {
    /// A value without a description. Pass an [`Atom`] or a string.
    pub fn new(value: impl Into<Value>) -> Self {
        EnumValue { value: value.into(), label: None, labels: Labels::default(), description: None }
    }
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
    pub fn labels(mut self, labels: Labels) -> Self {
        self.labels = labels;
        self
    }
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

/// Describes an enum type. Usually defined with [`enum_type!`](crate::enum_type!).
pub trait EnumType: Send + Sync {
    fn values(&self) -> Vec<EnumValue>;
    /// Finds the value for an input. Override it to accept more than exact and case insensitive
    /// matches, and fall back to [`match_values`].
    fn match_value(&self, input: &Value) -> Option<Value> {
        match_values(&self.values(), input)
    }
    /// The label of a value, `None` when there is no such value.
    fn label(&self, value: &Value) -> Option<String> {
        let found = self.values().into_iter().find(|v| v.value == *value)?;
        let english = || found.labels.get("en").map(str::to_owned);
        found.label.clone().or_else(english).or_else(|| Some(humanize(value.as_text()?)))
    }
    /// The names of a value in several languages.
    fn labels(&self, value: &Value) -> Labels {
        let found = self.values().into_iter().find(|v| v.value == *value);
        found.map(|found| found.labels).unwrap_or_default()
    }
    fn description(&self, value: &Value) -> Option<String> {
        self.values().into_iter().find(|v| v.value == *value).and_then(|v| v.description)
    }
}

/// Finds the value that is equal to the input, or has the same text when case is ignored.
pub fn match_values(values: &[EnumValue], input: &Value) -> Option<Value> {
    if let Some(value) = values.iter().find(|v| v.value == *input) {
        return Some(value.value.clone());
    }
    let input = input.to_text()?;
    let exact = values.iter().find(|v| v.value.as_text() == Some(&*input));
    let matching = exact.or_else(|| {
        let input = lowercase(&input);
        values.iter().find(|v| v.value.as_text().is_some_and(|text| lowercase(text) == input))
    });
    matching.map(|v| v.value.clone())
}
/// `follow_up` becomes `Follow up`.
fn humanize(text: &str) -> String {
    let spaced = text.chars().map(|c| if c.is_ascii_alphabetic() { c } else { ' ' });
    let mut chars =
        spaced.collect::<String>().to_lowercase().chars().collect::<Vec<_>>().into_iter();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The definition behind `enum_type!`.
#[derive(Clone, Debug)]
pub struct EnumDef {
    pub name: Atom,
    pub values: Vec<EnumValue>,
}
impl EnumDef {
    pub fn new(name: impl Into<Atom>, values: Vec<EnumValue>) -> Self {
        EnumDef { name: name.into(), values }
    }
    /// The type for a definition.
    pub fn into_type(self) -> TypeRef {
        enum_type(self.name, self)
    }
}
impl EnumType for EnumDef {
    fn values(&self) -> Vec<EnumValue> {
        self.values.clone()
    }
    fn match_value(&self, input: &Value) -> Option<Value> {
        match_values(&self.values, input)
    }
}

/// Makes a type of an enum, and registers it. Types live forever, so call this once for each enum.
/// Panics when a value is neither an atom nor a string.
pub fn enum_type(name: impl Into<Atom>, definition: impl EnumType + 'static) -> TypeRef {
    let name = name.into();
    let values: Vec<Value> = definition.values().into_iter().map(|v| v.value).collect();
    if let Some(value) = values.iter().find(|v| !matches!(v, Value::Atom(_) | Value::Str(_))) {
        panic!("the values of the enum {name} must be atoms or strings, got {value:?}");
    }
    let type_ = TypeRef::from_dynamic(EnumImpl {
        name,
        any_not_downcase: values.iter().any(|value| {
            let text = value.to_string();
            lowercase(&text) != text
        }),
        values,
        definition: Box::new(definition),
    });
    registry::register(type_.clone());
    type_
}

struct EnumImpl {
    name: Atom,
    values: Vec<Value>,
    any_not_downcase: bool,
    definition: Box<dyn EnumType>,
}
impl EnumImpl {
    fn find(&self, value: Value) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        self.definition.match_value(&value).ok_or(TypeError::Invalid)
    }
}
impl Type for EnumImpl {
    fn name(&self) -> Atom {
        self.name
    }
    fn enum_type(&self) -> Option<&dyn EnumType> {
        Some(&*self.definition)
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::String
    }
    fn acts_as(&self, _constraints: &Keyword) -> Option<TypeRef> {
        registry::get_type("atom")
    }
    fn generator(&self, _constraints: &Keyword) -> Option<Gen> {
        let values = self.values.clone();
        (!values.is_empty())
            .then(|| Gen::new(move |rng| values[rng.random_range(0..values.len())].clone()))
    }
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        self.values.contains(value)
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        self.find(value)
    }
    fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        self.find(value)
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        true
    }
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.coerce(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        to_native(value)
    }
    fn cast_atomic(&self, value: Expr, constraints: &Keyword) -> TypeResult<Atomic> {
        Ok(Atomic::Atomic(match value.to_value() {
            Some(value) => Expr::value(self.cast_input(value, constraints)?),
            None if self.any_not_downcase => value,
            None => Expr::call("string_downcase", vec![value]),
        }))
    }
    fn apply_atomic_constraints(&self, value: Expr, constraints: &Keyword) -> TypeResult<Expr> {
        match value.to_value() {
            Some(value) => self.apply_constraints(value, constraints).map(Expr::value),
            None => Ok(check_atomic(value, &self.values, self.any_not_downcase)),
        }
    }
}

/// The text of a value.
pub(super) fn to_native(value: Value) -> TypeResult {
    match value {
        Value::Nil => Ok(value),
        value => value.to_text().map(Value::from).ok_or(TypeError::Invalid),
    }
}
/// Checks that an expression is `nil` or one of the values.
pub(super) fn check_atomic(value: Expr, values: &[Value], any_not_downcase: bool) -> Expr {
    let list: Vec<String> = values.iter().map(Value::to_string).collect();
    let error = Expr::call(
        "error",
        vec![
            Expr::value(Atom::new(ErrorKind::InvalidChanges.name())),
            Expr::value(
                Map::new()
                    .with(atom!("message"), error_message("must be one of %{values}"))
                    .with(atom!("vars"), Map::new().with(atom!("values"), list.join(", "))),
            ),
        ],
    );
    let branch = |condition, yes, no| Expr::call("if", vec![condition, yes, no]);
    let downcase = |value: Expr| Expr::call("string_downcase", vec![value]);
    let checked = if any_not_downcase {
        values.iter().fold(error, |otherwise, valid| {
            let valid = Expr::value(valid);
            let same = downcase(value.clone()).eq(downcase(valid.clone()));
            branch(same, valid, otherwise)
        })
    } else {
        branch(value.clone().is_in(Expr::value(values.to_vec())), value.clone(), error)
    };
    branch(Expr::call("is_nil", vec![value.clone()]), value, checked)
}
