use crate::{Atom, Resource, Value};
use indexmap::IndexMap;
use std::any::Any;
use std::fmt;
use std::sync::Arc;

/// Lowercases every character on its own (`String.downcase/1`). [`str::to_lowercase`] has two forms
/// for a sigma, depending on where it is, so that `ΑΣ` would not equal `ασ`.
pub(crate) fn lowercase(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// A string that compares without regard to case.
#[derive(Clone, Debug)]
pub struct CiString {
    pub string: String,
    /// Set when the string was already converted to `case`.
    pub casted: bool,
    pub case: Option<Casing>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Casing {
    Lower,
    Upper,
}
impl CiString {
    pub fn new(value: impl Into<String>) -> Self {
        CiString { string: value.into(), casted: false, case: None }
    }
    pub fn with_case(value: impl Into<String>, case: Option<Casing>) -> Self {
        let string = value.into();
        let string = match case {
            None => string,
            Some(Casing::Lower) => lowercase(&string),
            Some(Casing::Upper) => string.to_uppercase(),
        };
        CiString { string, casted: case.is_some(), case }
    }
    pub fn as_str(&self) -> &str {
        &self.string
    }
    /// The form used for comparison.
    pub fn to_comparable_string(&self) -> String {
        lowercase(&self.string)
    }
}

/// A calendar duration. Mirrors Elixir's `Duration`.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Duration {
    pub year: i64,
    pub month: i64,
    pub week: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
    /// Microseconds, and the number of significant digits (0 to 6).
    pub microsecond: (i64, u8),
}

/// The value of a tagged union.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Union {
    pub type_name: Atom,
    pub value: Value,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Bounds {
    /// `[)`
    #[default]
    IncludeLower,
    /// `[]`
    Inclusive,
    /// `()`
    Exclusive,
    /// `(]`
    IncludeUpper,
}

/// A range between two values. `None` bounds are infinite.
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Range {
    pub lower: Option<Value>,
    pub upper: Option<Value>,
    pub bounds: Bounds,
    pub empty: bool,
}

/// A vector of 32 bit floats, for embeddings.
#[derive(Clone, Debug, PartialEq)]
pub struct Vector(pub Vec<f32>);

/// The stored form of an encrypted value.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Encrypted {
    pub ciphertext: Vec<u8>,
    pub constraints: crate::Keyword,
}
/// The stored form of a hashed value.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Hmac {
    pub hash: Vec<u8>,
    pub constraints: crate::Keyword,
}

/// An instance of a struct that is not a resource.
#[derive(Clone, PartialEq, Eq)]
pub struct StructValue {
    /// The name of the struct, for example the name of the typed struct module.
    pub name: Atom,
    pub fields: IndexMap<Atom, Value>,
}
impl StructValue {
    pub fn new(name: impl Into<Atom>) -> Self {
        StructValue { name: name.into(), fields: IndexMap::new() }
    }
    pub fn get(&self, field: impl Into<Atom>) -> Option<&Value> {
        self.fields.get(&field.into())
    }
}
/// The value of a field. Panics when there is no such field.
impl std::ops::Index<&str> for StructValue {
    type Output = Value;
    fn index(&self, field: &str) -> &Value {
        self.get(field).unwrap_or_else(|| panic!("{:?} has no field `{field}`", self.name))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NotLoadedType {
    Relationship,
    Calculation,
    Aggregate,
    Attribute,
}

/// Takes the place of a field that was not selected or loaded.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NotLoaded {
    pub field: Atom,
    pub kind: NotLoadedType,
    pub resource: Option<Resource>,
}

/// Takes the place of a field that field policies forbid access to.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ForbiddenField {
    pub field: Atom,
    pub kind: NotLoadedType,
    /// The hidden value of an attribute of an embedded resource, which has to be written back
    /// together with the rest of the resource, also by actors who can not see it.
    pub original_value: Value,
}
/// Does not reveal the original value.
impl fmt::Debug for ForbiddenField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ForbiddenField")
            .field("field", &self.field)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// A function stored as a value.
#[derive(Clone)]
pub struct FunctionValue {
    pub name: Arc<str>,
    pub arity: usize,
    pub fun: Arc<dyn Fn(&[Value]) -> crate::Result<Value> + Send + Sync>,
}
impl FunctionValue {
    pub fn new(
        name: impl AsRef<str>,
        arity: usize,
        fun: impl Fn(&[Value]) -> crate::Result<Value> + Send + Sync + 'static,
    ) -> Self {
        FunctionValue { name: Arc::from(name.as_ref()), arity, fun: Arc::new(fun) }
    }
    pub fn call(&self, args: &[Value]) -> crate::Result<Value> {
        (self.fun)(args)
    }
}
impl fmt::Debug for FunctionValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "&{}/{}", self.name, self.arity)
    }
}

/// A zero argument function that produces a value, for example an attribute default.
///
/// Two lazy functions with the same name are considered the same function, which is what
/// `match_other_defaults?` relies on.
#[derive(Clone)]
pub struct LazyFn {
    pub name: Arc<str>,
    pub fun: Arc<dyn Fn() -> Value + Send + Sync>,
}
impl LazyFn {
    pub fn new<V: Into<Value>>(
        name: impl AsRef<str>,
        fun: impl Fn() -> V + Send + Sync + 'static,
    ) -> Self {
        LazyFn { name: Arc::from(name.as_ref()), fun: Arc::new(move || fun().into()) }
    }
    pub fn call(&self) -> Value {
        (self.fun)()
    }
}
impl PartialEq for LazyFn {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}
impl fmt::Debug for LazyFn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "&{}/0", self.name)
    }
}

/// Any Rust value. Equality is identity.
#[derive(Clone)]
pub struct Opaque(pub Arc<dyn Any + Send + Sync>);
impl Opaque {
    pub fn new<T: Any + Send + Sync>(value: T) -> Self {
        Opaque(Arc::new(value))
    }
    pub fn downcast_ref<T: Any>(&self) -> Option<&T> {
        self.0.downcast_ref()
    }
    pub(crate) fn address(&self) -> usize {
        Arc::as_ptr(&self.0) as *const () as usize
    }
}
