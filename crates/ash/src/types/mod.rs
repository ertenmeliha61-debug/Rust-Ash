//! Types.
//!
//! A [`Type`] knows how to cast user input, load stored values, dump values for storage, validate
//! constraints, compare values and much more. The free functions in this module are the entry points
//! (`Ash.Type.cast_input/3` and friends): unlike the trait methods, they also handle arrays.

mod api;
pub mod builtin;
pub mod composite;
pub mod constraints;
pub mod embedded;
pub mod enums;
pub mod file;
pub mod keyword;
pub mod map;
pub mod new_type;
pub mod registry;
pub mod resolver;
mod result;
pub mod structs;
pub mod tuple;
pub mod typed_struct;
pub mod union;

pub use api::*;
pub use constraints::{ConstraintFn, ConstraintKind, ConstraintSpec, array_constraints};
pub use embedded::EmbeddedType;
pub use enums::EnumType;
pub use keyword::KeywordType;
pub use map::MapType;
pub use new_type::NewType;
pub use registry::{AsType, get_type, get_type_or_panic};
pub(crate) use result::mismatch;
pub use structs::StructType;
pub use tuple::TupleType;
pub use typed_struct::{TypedStructDef, TypedStructField};
pub use union::UnionType;

use crate::error::{Result, TypeError};
use crate::expr::Expr;
use crate::{Atom, Domain, Keyword, Resource, Value};
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub type TypeResult<T = Value> = std::result::Result<T, TypeError>;

/// A reference to a type: a type module, or an array of another type (`{:array, type}`).
#[derive(Clone)]
pub enum TypeRef {
    Module(&'static dyn Type),
    Array(Arc<TypeRef>),
}
impl TypeRef {
    pub fn new(type_: &'static dyn Type) -> Self {
        TypeRef::Module(type_)
    }
    /// The type that a marker defines: an enum, a new type, an embedded resource and so on.
    pub fn of<T: AsType>() -> Self {
        T::type_ref()
    }
    pub fn array(inner: impl Into<TypeRef>) -> Self {
        TypeRef::Array(Arc::new(inner.into()))
    }
    /// Leaks a type that was created at runtime. Types live forever, like Elixir modules.
    pub fn from_dynamic(type_: impl Type) -> Self {
        TypeRef::Module(Box::leak(Box::new(type_)))
    }
    pub fn is_array(&self) -> bool {
        matches!(self, TypeRef::Array(_))
    }
    pub fn array_inner(&self) -> Option<&TypeRef> {
        match self {
            TypeRef::Array(inner) => Some(inner),
            _ => None,
        }
    }
    pub fn module(&self) -> Option<&'static dyn Type> {
        match self {
            TypeRef::Module(module) => Some(*module),
            _ => None,
        }
    }
    /// The full name, such as `Ash.Type.String` or `{:array, Ash.Type.String}`.
    pub fn name(&self) -> Atom {
        match self {
            TypeRef::Module(module) => module.name(),
            TypeRef::Array(inner) => Atom::new(&format!("{{:array, {}}}", inner.name())),
        }
    }
    /// Whether this is the (non array) type with the given full or short name.
    pub fn is(&self, name: &str) -> bool {
        match self {
            TypeRef::Module(module) => {
                module.name().as_str() == name
                    || get_type(name).and_then(|t| t.module()).map(Type::name)
                        == Some(module.name())
            }
            TypeRef::Array(_) => false,
        }
    }
}
impl PartialEq for TypeRef {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (TypeRef::Module(a), TypeRef::Module(b)) => a.name() == b.name(),
            (TypeRef::Array(a), TypeRef::Array(b)) => a == b,
            _ => false,
        }
    }
}
impl Eq for TypeRef {}
impl PartialOrd for TypeRef {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for TypeRef {
    fn cmp(&self, other: &Self) -> Ordering {
        self.name().cmp(&other.name())
    }
}
impl Hash for TypeRef {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name().hash(state)
    }
}
impl fmt::Debug for TypeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}
impl fmt::Display for TypeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}
/// Resolves a type by its short name (`"string"`) or full name. Panics when there is none.
impl From<&str> for TypeRef {
    fn from(name: &str) -> Self {
        get_type_or_panic(name)
    }
}
impl From<Atom> for TypeRef {
    fn from(name: Atom) -> Self {
        get_type_or_panic(name.as_str())
    }
}
impl From<&TypeRef> for TypeRef {
    fn from(type_: &TypeRef) -> Self {
        type_.clone()
    }
}

/// How a type is represented by a data layer (`Ecto.Type`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum StorageType {
    String,
    CiString,
    Integer,
    Float,
    Decimal,
    Boolean,
    Binary,
    Uuid,
    Map,
    Date,
    Time,
    TimeUsec,
    UtcDatetime,
    UtcDatetimeUsec,
    NaiveDatetime,
    Duration,
    Vector,
    Range(Box<StorageType>),
    Array(Box<StorageType>),
    Custom(Atom),
}

/// Whether equal values are always stored as equal bytes. `Runtime` means that it depends on
/// runtime data, `Opaque` that it is not (for example when a random nonce is used), so stored values
/// can not be compared or sorted.
///
/// Ordered from most to least stable: something that contains several values is as stable as the
/// `max` of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum StorageStability {
    #[default]
    Stable,
    Runtime,
    Opaque,
}

/// A member of a composite type.
#[derive(Clone, Debug, PartialEq)]
pub struct CompositeField {
    pub name: Atom,
    pub storage_key: Option<Atom>,
    pub type_: TypeRef,
    pub constraints: Keyword,
}

/// The outcome of asking a type or a change to work atomically.
#[derive(Clone, Debug, PartialEq)]
pub enum Atomic<T = Expr> {
    Atomic(T),
    /// Not possible, and why.
    NotAtomic(String),
}

/// Context for [`Type::load`].
#[derive(Clone, Default)]
pub struct TypeLoadContext {
    pub domain: Option<Domain>,
    pub actor: Option<Value>,
    pub tenant: Option<Value>,
    pub authorize: Option<bool>,
    pub tracer: Vec<crate::tracer::TracerRef>,
    pub shared: crate::Map,
}
/// Context for [`Type::merge_load`]: the calculation that the loads are merged for. Types that load
/// on records pass it to [`crate::actions::read::calculations::merge_query_load`].
#[derive(Clone, Default)]
pub struct MergeLoadContext {
    pub domain: Option<Domain>,
    pub calc_name: Value,
    /// The field that holds the result of the calculation.
    pub calc_load: Option<Atom>,
    pub relationship_path: Vec<Atom>,
    pub reuse_values: bool,
    pub strict_loads: bool,
    pub authorize: bool,
    /// Whether relationships that the calculation needs are read with authorization.
    pub authorize_relationships: bool,
}
/// Tells [`Type::rewrite`] how to change the records inside of a value.
#[derive(Clone, Debug, PartialEq)]
pub enum Rewrite {
    /// Moves something that was loaded under the name of a dependency to where the calculation
    /// that depends on it finds it. Types that contain records of several types handle their own
    /// [`RewriteStep::Member`], and pass the rest on.
    Move { path: Vec<RewriteStep>, target: RewriteTarget, source: Value },
    /// Removes the values that the actor may not see. The statement is what was loaded on the
    /// value.
    CleanupFieldAuth(crate::load::LoadStatement),
}
/// A step on the way to the records that a [`Rewrite`] changes.
#[derive(Clone, Debug, PartialEq)]
pub enum RewriteStep {
    Attribute(Atom),
    Relationship(Atom),
    Calculation {
        name: Value,
        load: Option<Atom>,
        type_: TypeRef,
        constraints: Keyword,
    },
    /// The value of a union that has this type.
    Member(Atom),
}
/// Where a [`Rewrite`] puts a value.
#[derive(Clone, Debug, PartialEq)]
pub enum RewriteTarget {
    Calculation { name: Value, load: Option<Atom> },
    Aggregate { name: Value, load: Option<Atom> },
    Relationship(Atom),
}

/// The behaviour of a type. Only [`Type::name`], [`Type::storage_type`], [`Type::cast_input`],
/// [`Type::cast_stored`] and [`Type::dump_to_native`] are required.
///
/// Implement it on a unit struct and refer to the type by that struct in DSLs, or wrap an existing
/// type with [`NewType`].
#[allow(unused_variables)]
pub trait Type: Send + Sync + 'static {
    /// A unique name, by convention the full path of the type.
    fn name(&self) -> Atom;
    fn storage_type(&self, constraints: &Keyword) -> StorageType;
    /// Casts untrusted input. `nil` is always given to the type as well.
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult;
    /// Casts a value loaded from the data layer.
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult;
    /// Converts to the representation the data layer stores.
    fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult;

    // Constraints
    /// The supported constraints: used to validate them and to fill in defaults.
    fn constraints(&self) -> Vec<ConstraintSpec> {
        vec![]
    }
    /// The constraints of lists of this type, see [`array_constraints`].
    fn array_constraints(&self) -> Vec<ConstraintSpec> {
        array_constraints()
    }
    /// Validates and prepares constraints once, when the type is used in a definition.
    fn init(&self, constraints: Keyword) -> TypeResult<Keyword> {
        Ok(constraints)
    }
    /// Checks a cast value against the constraints, and may change it.
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        Ok(value)
    }
    /// Array version, called with the constraints of the items. Only used when
    /// [`Type::custom_apply_constraints_array`] is true.
    fn apply_constraints_array(
        &self,
        values: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        values.into_iter().map(|v| self.apply_constraints(v, constraints)).collect()
    }
    fn custom_apply_constraints_array(&self) -> bool {
        false
    }
    /// Lets constraints depend on the changeset, query or action input (`include_source/2`).
    fn include_source(&self, constraints: &Keyword, source: crate::SubjectRef<'_>) -> Keyword {
        constraints.clone()
    }

    // Casting
    /// Like `cast_input`, for values that already come from Rust code or expressions.
    fn coerce(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn matches_type(&self, value: &Value, constraints: &Keyword) -> bool {
        false
    }
    fn cast_input_array(
        &self,
        values: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        api::map_with_path(values, |v| Ok(api::cast_one(self, v, constraints)?.0))
    }
    /// Like `cast_input`, and tells whether [`Type::apply_constraints`] was applied to the result as
    /// well. Types that check their constraints as part of casting have to say so when they can
    /// contain themselves: doing it again at every level takes exponential time.
    fn cast_and_check(&self, value: Value, constraints: &Keyword) -> TypeResult<(Value, bool)> {
        Ok((self.cast_input(value, constraints)?, false))
    }
    /// The same for `cast_input_array`.
    fn cast_and_check_array(
        &self,
        values: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<(Vec<Value>, bool)> {
        Ok((self.cast_input_array(values, constraints)?, false))
    }
    fn cast_stored_array(
        &self,
        values: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        api::map_with_index(values, |v| self.cast_stored(v, constraints))
    }
    fn dump_to_native_array(
        &self,
        values: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        api::map_with_index(values, |v| self.dump_to_native(v, constraints))
    }
    /// Converts to a JSON compatible representation, for storage inside of maps.
    fn dump_to_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.dump_to_native(value, constraints)
    }
    fn dump_to_embedded_array(
        &self,
        values: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        api::map_with_index(values, |v| self.dump_to_embedded(v, constraints))
    }
    fn cast_from_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_stored(value, constraints)
    }
    fn cast_from_embedded_array(
        &self,
        values: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        api::map_with_index(values, |v| self.cast_from_embedded(v, constraints))
    }
    /// Like `cast_from_embedded`, for data that may have been tampered with. Implement it, together
    /// with [`Type::casts_from_untrusted_embedded`], when that is safe for any input: it must return
    /// only valid values, and must not create atoms.
    fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        Err(TypeError::Invalid)
    }
    /// Whether [`Type::cast_from_untrusted_embedded`] is implemented.
    fn casts_from_untrusted_embedded(&self) -> bool {
        false
    }
    fn cast_in_query(&self, constraints: &Keyword) -> bool {
        true
    }

    // Changes
    /// Whether [`Type::handle_change`] and [`Type::prepare_change`] do anything.
    fn handles_change(&self) -> bool {
        false
    }
    /// Called with the old and the new (cast) value when an attribute changes.
    fn handle_change(&self, old: &Value, new: Value, constraints: &Keyword) -> TypeResult {
        Ok(new)
    }
    /// Called with the old value and the new uncast value before casting.
    fn prepare_change(&self, old: &Value, new: Value, constraints: &Keyword) -> TypeResult {
        Ok(new)
    }
    fn handle_change_array_enabled(&self) -> bool {
        false
    }
    fn handle_change_array(
        &self,
        old: &[Value],
        new: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        Ok(new)
    }
    fn prepare_change_array_enabled(&self) -> bool {
        false
    }
    fn prepare_change_array(
        &self,
        old: &[Value],
        new: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        Ok(new)
    }

    // Atomics
    fn may_support_atomic_update(&self, constraints: &Keyword) -> bool {
        true
    }
    /// Casts an expression in an atomic update. Plain values are cast and checked by default.
    fn cast_atomic(&self, value: Expr, constraints: &Keyword) -> TypeResult<Atomic> {
        match value.to_value() {
            Some(value) => {
                let (mut value, checked) = self.cast_and_check(value, constraints)?;
                if !checked {
                    value = self.apply_constraints(value, constraints)?;
                }
                Ok(Atomic::Atomic(Expr::Value(value)))
            }
            None => Ok(Atomic::NotAtomic(format!(
                "Type `{}` does not support atomic updates with expressions",
                self.name()
            ))),
        }
    }
    /// Casts a list of expressions. The items are cast with [`Type::cast_atomic`] by default.
    fn cast_atomic_array(&self, value: Expr, constraints: &Keyword) -> TypeResult<Atomic> {
        api::cast_atomic_items(value, |item| self.cast_atomic(item, constraints))
    }
    /// Wraps an atomic value with checks for the constraints.
    fn apply_atomic_constraints(&self, value: Expr, constraints: &Keyword) -> TypeResult<Expr> {
        Ok(value)
    }
    fn apply_atomic_constraints_array(
        &self,
        value: Expr,
        constraints: &Keyword,
    ) -> TypeResult<Expr> {
        api::map_atomic_items(value, |item| self.apply_atomic_constraints(item, constraints))
    }

    // Comparison
    fn equal(&self, left: &Value, right: &Value, constraints: &Keyword) -> bool {
        left.loose_eq(right)
    }
    /// Whether `==` on values is the same as [`Type::equal`].
    fn simple_equality(&self) -> bool {
        true
    }
    /// Converts a value so that `==` can be used, when [`Type::simple_equality`] is false.
    fn to_simple_equality_comparable(&self, value: Value) -> Option<Value> {
        None
    }
    /// Whether [`Type::to_simple_equality_comparable`] can be used, or is not needed.
    fn simple_equality_comparable(&self) -> bool {
        self.simple_equality()
    }
    fn storage_stability(&self, constraints: &Keyword) -> StorageStability {
        StorageStability::Stable
    }

    // Structure
    /// The types mentioned by the constraints, and where, for tooling.
    fn referenced_types(&self, constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
        vec![]
    }
    /// The type that expressions should treat this type as.
    fn acts_as(&self, constraints: &Keyword) -> Option<TypeRef> {
        None
    }
    /// The type parameter of a generic type, such as the bounds of a range.
    fn type_parameter(&self, constraints: &Keyword) -> Option<(TypeRef, Keyword)> {
        None
    }
    fn with_type_parameter(&self, constraints: Keyword, parameter: (TypeRef, Keyword)) -> Keyword {
        constraints
    }
    fn composite(&self, constraints: &Keyword) -> bool {
        false
    }
    fn composite_types(&self, constraints: &Keyword) -> Vec<CompositeField> {
        vec![]
    }
    fn embedded(&self) -> bool {
        false
    }
    /// The resource, for embedded resource types.
    fn embedded_resource(&self) -> Option<Resource> {
        None
    }
    /// The subtype and its constraints, for new types.
    fn new_type(&self) -> Option<&dyn NewType> {
        None
    }
    fn enum_type(&self) -> Option<&dyn EnumType> {
        None
    }
    fn describe(&self, constraints: &Keyword) -> Option<String> {
        let name = self.name();
        let name = name.trim_start_matches("Ash.Type.");
        if constraints.is_empty() {
            Some(name.to_owned())
        } else {
            Some(format!("{name} | {constraints:?}"))
        }
    }
    /// Generates valid values for tests.
    fn generator(&self, constraints: &Keyword) -> Option<crate::generator::Gen> {
        None
    }

    // Loading
    /// Whether values of this type can have things loaded on them.
    fn can_load(&self, constraints: &Keyword) -> bool {
        false
    }
    fn load(
        &self,
        values: Vec<Value>,
        load: &crate::load::LoadStatement,
        constraints: &Keyword,
        context: &TypeLoadContext,
    ) -> Result<Vec<Value>> {
        Ok(values)
    }
    fn loaded(
        &self,
        value: &Value,
        path: &[Atom],
        constraints: &Keyword,
        opts: &crate::load::LoadedOpts,
    ) -> bool {
        false
    }
    fn merge_load(
        &self,
        left: &crate::load::LoadStatement,
        right: &crate::load::LoadStatement,
        constraints: &Keyword,
        context: &MergeLoadContext,
    ) -> Result<crate::load::LoadStatement> {
        Ok(left.clone().merge(right.clone()))
    }
    fn get_rewrites(
        &self,
        merged_load: &crate::load::LoadStatement,
        calculation: &crate::query::QueryCalculation,
        constraints: &Keyword,
    ) -> Vec<Rewrite> {
        vec![]
    }
    fn rewrite(&self, value: Value, rewrites: &[Rewrite], constraints: &Keyword) -> Value {
        value
    }

    // Operators
    /// Overloads of operators: operator symbol, argument types, and result type. Only used when
    /// the type is one of the [`known_types`](crate::config::Config::known_types).
    fn operator_overloads(&self) -> Vec<(crate::expr::Operator, [TypeRef; 2], TypeRef)> {
        vec![]
    }
    /// Overloads of operators that convert their operands: operator symbol, argument types, the
    /// types that the arguments are converted to, and result type. They are only used when nothing
    /// else fits.
    fn converting_operator_overloads(
        &self,
    ) -> Vec<(crate::expr::Operator, [TypeRef; 2], [TypeRef; 2], TypeRef)> {
        vec![]
    }
    /// Overloads of functions: name, argument types, and result type.
    fn function_overloads(&self) -> Vec<(Atom, Vec<TypeRef>, TypeRef)> {
        vec![]
    }
    /// Evaluates an overloaded operator.
    fn evaluate_operator(
        &self,
        op: crate::expr::Operator,
        left: &Value,
        right: &Value,
    ) -> Result<crate::expr::function::Evaluated> {
        Ok(crate::expr::function::Evaluated::Unknown)
    }
    /// Replaces an overloaded operator with another expression.
    fn operator_expression(&self, operator: &crate::expr::OperatorExpr) -> Option<Expr> {
        None
    }
}
