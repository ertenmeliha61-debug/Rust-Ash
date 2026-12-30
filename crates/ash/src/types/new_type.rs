//! New types: a type with constraints baked in (`Ash.Type.NewType`).
//!
//! [`NewTypeDef`] describes one. The resulting type delegates everything to the subtype, and applies
//! the constraints as part of casting. Parts of the behaviour can be replaced with
//! [`NewTypeOverrides`]:
//!
//! ```
//! use ash::prelude::*;
//! use ash::types::new_type::{NewTypeBase, NewTypeDef, NewTypeOverrides};
//! use ash::types::{ConstraintKind, ConstraintSpec, TypeResult, cast_input, init};
//!
//! struct AllowedDomains;
//! impl NewTypeOverrides for AllowedDomains {
//!     fn constraints(&self, base: &NewTypeBase) -> Vec<ConstraintSpec> {
//!         let mut constraints = base.constraints();
//!         constraints.push(ConstraintSpec::new("domain", ConstraintKind::String, "The domain"));
//!         constraints
//!     }
//!     fn apply_constraints(
//!         &self,
//!         value: Value,
//!         constraints: &Keyword,
//!         base: &NewTypeBase,
//!     ) -> TypeResult {
//!         let domain = constraints.get("domain").and_then(Value::as_str);
//!         match (value.as_str(), domain) {
//!             (Some(email), Some(domain)) if !email.ends_with(domain) => {
//!                 Err(format!("must end with {domain}").as_str().into())
//!             }
//!             _ => base.apply_constraints(value, constraints),
//!         }
//!     }
//! }
//!
//! let email = NewTypeDef::new("MyApp.Email", || "string".into(), || kw! { match: "@" })
//!     .into_type_with(AllowedDomains);
//! let email = TypeRef::from_dynamic(email);
//! let constraints = init(&email, kw! { domain: "example.com" }).unwrap();
//! assert!(cast_input(&email, "ada@example.com".into(), &constraints).is_ok());
//! assert!(cast_input(&email, "ada@example.org".into(), &constraints).is_err());
//! ```

use super::{
    Atomic, CompositeField, ConstraintSpec, MergeLoadContext, Rewrite, StorageStability,
    StorageType, Type, TypeLoadContext, TypeRef, TypeResult, api, composite, constraints,
};
use crate::error::{Result, TypeError};
use crate::expr::Expr;
use crate::expr::function::Evaluated;
use crate::expr::{Operator, OperatorExpr};
use crate::generator::Gen;
use crate::load::{LoadStatement, LoadedOpts};
use crate::query::QueryCalculation;
use crate::{Atom, Keyword, Resource, SubjectRef, Value, atom};
use parking_lot::RwLock;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// Describes a type that wraps another one. Usually defined with
/// [`new_type!`](crate::new_type!).
pub trait NewType: Send + Sync {
    fn subtype_of(&self) -> TypeRef;
    /// The constraints given to the subtype.
    fn subtype_constraints(&self) -> Keyword;
    /// Combines constraints given by the user of the type with the ones of the subtype.
    fn type_constraints(&self, constraints: &Keyword, subtype_constraints: &Keyword) -> Keyword {
        constraints.clone().merge(subtype_constraints)
    }
    /// Initialize the subtype on use instead of on definition, for recursive types.
    fn lazy_init(&self) -> bool {
        false
    }
    /// The constraints to use the subtype with, when this type is used with `constraints`.
    fn constraints_of_subtype(&self, constraints: &Keyword) -> Keyword {
        constraints.clone()
    }
}

/// Whether a type is a new type, or an array of one.
pub fn is_new_type(type_: &TypeRef) -> bool {
    match type_ {
        TypeRef::Module(module) => module.new_type().is_some(),
        TypeRef::Array(inner) => is_new_type(inner),
    }
}
/// The innermost type and its constraints, unwrapping nested new types. Works on any type.
pub fn unwrap(type_: &TypeRef, constraints: &Keyword) -> (TypeRef, Keyword) {
    match type_ {
        TypeRef::Array(inner) => {
            if !is_new_type(inner) {
                return (type_.clone(), constraints.clone());
            }
            let items = constraints.get_keyword(atom!("items")).cloned().unwrap_or_default();
            let (inner, items) = unwrap(inner, &items);
            (TypeRef::array(inner), constraints.clone().with(atom!("items"), items))
        }
        TypeRef::Module(module) => match module.new_type() {
            Some(new_type) => {
                unwrap(&new_type.subtype_of(), &new_type.constraints_of_subtype(constraints))
            }
            None => (type_.clone(), constraints.clone()),
        },
    }
}

/// A new type, and the implementation behind `new_type!`: delegates everything to the subtype.
#[derive(Clone)]
pub struct NewTypeDef {
    pub name: Atom,
    pub subtype_of: fn() -> TypeRef,
    pub constraints: fn() -> Keyword,
    /// Initialize the constraints when the type is used, instead of when it is mentioned in a
    /// definition. Allows for recursive types.
    pub lazy_init: bool,
}
impl NewTypeDef {
    pub fn new(
        name: impl Into<Atom>,
        subtype_of: fn() -> TypeRef,
        constraints: fn() -> Keyword,
    ) -> Self {
        NewTypeDef { name: name.into(), subtype_of, constraints, lazy_init: false }
    }
    pub fn lazy_init(mut self, lazy_init: bool) -> Self {
        self.lazy_init = lazy_init;
        self
    }
    /// The type for a definition.
    pub fn into_type(self) -> impl Type {
        NewTypeImpl::new(self.name, self.subtype_of, self.constraints, self.lazy_init, None)
    }
    /// [`NewTypeDef::into_type`] with parts of the behaviour replaced.
    pub fn into_type_with(self, overrides: impl NewTypeOverrides) -> impl Type {
        let overrides = Some(Box::new(overrides) as Box<dyn NewTypeOverrides>);
        NewTypeImpl::new(self.name, self.subtype_of, self.constraints, self.lazy_init, overrides)
    }
}

type Lazily<T> = Box<dyn Fn() -> T + Send + Sync>;

pub(super) struct NewTypeImpl {
    name: Atom,
    subtype_of: Lazily<TypeRef>,
    subtype_constraints: Lazily<Keyword>,
    lazy_init: bool,
    overrides: Option<Box<dyn NewTypeOverrides>>,
    subtype: OnceLock<TypeRef>,
    custom_constraints: OnceLock<Vec<Atom>>,
    /// Constraints initialized on use, by the constraints they were made from.
    initialized: RwLock<HashMap<Keyword, Keyword>>,
}

/// Constraints that are added for a single cast.
const TRANSIENT: [&str; 2] = ["__source__", "__union_tag__"];

impl NewTypeImpl {
    pub(super) fn new(
        name: Atom,
        subtype_of: impl Fn() -> TypeRef + Send + Sync + 'static,
        subtype_constraints: impl Fn() -> Keyword + Send + Sync + 'static,
        lazy_init: bool,
        overrides: Option<Box<dyn NewTypeOverrides>>,
    ) -> Self {
        NewTypeImpl {
            name,
            subtype_of: Box::new(subtype_of),
            subtype_constraints: Box::new(subtype_constraints),
            lazy_init,
            overrides,
            subtype: OnceLock::new(),
            custom_constraints: OnceLock::new(),
            initialized: Default::default(),
        }
    }
    fn subtype(&self) -> &TypeRef {
        self.subtype.get_or_init(|| (self.subtype_of)())
    }
    fn base(&self) -> NewTypeBase<'_> {
        NewTypeBase { type_: self, checked: Default::default() }
    }
    /// The names of constraints that the subtype does not know.
    fn custom_constraint_names(&self) -> &[Atom] {
        self.custom_constraints.get_or_init(|| {
            if self.overrides.is_none() {
                return vec![];
            }
            let known = constraint_names(self.subtype());
            let own = self.constraints().into_iter().map(|spec| spec.name);
            own.filter(|name| !known.contains(name)).collect()
        })
    }
    fn is_custom(&self, name: Atom) -> bool {
        self.custom_constraint_names().contains(&name)
    }
    /// The constraints for the subtype.
    fn sub<'a>(&self, constraints: &'a Keyword) -> Cow<'a, Keyword> {
        let mut constraints = Cow::Borrowed(constraints);
        if self.lazy_init {
            constraints = Cow::Owned(self.initialize(&constraints));
        }
        if constraints.keys().any(|name| self.is_custom(name)) {
            constraints.to_mut().0.retain(|(name, _)| !self.is_custom(*name));
        }
        constraints
    }
    fn initialize(&self, constraints: &Keyword) -> Keyword {
        let key = constraints.drop_keys(&TRANSIENT);
        let cached = self.initialized.read().get(&key).cloned();
        let initialized = cached.unwrap_or_else(|| {
            let initialized = self.do_init(key.clone()).unwrap_or_else(|error| {
                let error = crate::AshError::from(error);
                panic!("invalid constraints for `{}`: {error}", self.name)
            });
            self.initialized.write().insert(key, initialized.clone());
            initialized
        });
        initialized.merge(&constraints.take(&TRANSIENT))
    }
    fn do_init(&self, constraints: Keyword) -> TypeResult<Keyword> {
        validate_names(self.name, &self.constraints(), &constraints)?;
        let (custom, given): (Vec<_>, Vec<_>) =
            constraints.into_iter().partition(|(name, _)| self.is_custom(*name));
        let specs = self.constraints().into_iter().filter(|spec| self.is_custom(spec.name));
        let custom = constraints::validate(&specs.collect::<Vec<_>>(), Keyword(custom))?;
        let merged = self.type_constraints(&Keyword(given), &(self.subtype_constraints)());
        Ok(api::init(self.subtype(), merged)?.merge(&custom))
    }
    fn not_atomic(&self, value: &Expr) -> Option<String> {
        (value.is_expr() && !self.custom_constraint_names().is_empty()).then(|| {
            format!("Type `{}` does not support atomic updates with custom constraints", self.name)
        })
    }
}
/// Refuses constraints that a new type does not have.
pub(super) fn validate_names(
    type_name: Atom,
    specs: &[ConstraintSpec],
    constraints: &Keyword,
) -> TypeResult<()> {
    let is_known = |name: &Atom| specs.iter().any(|spec| spec.name == *name);
    let unknown: Vec<Value> =
        constraints.keys().filter(|name| !is_known(name)).map(Value::Atom).collect();
    if unknown.is_empty() {
        return Ok(());
    }
    let unknown = Value::from(unknown);
    Err(format!("Unknown options given to `{type_name}`: {unknown:?}").into())
}
fn constraint_names(type_: &TypeRef) -> Vec<Atom> {
    let specs = type_.module().map(|module| module.constraints()).unwrap_or_default();
    specs.into_iter().map(|spec| spec.name).collect()
}

/// The default behaviour of a new type, for use in [`NewTypeOverrides`] (Elixir's `super`).
pub struct NewTypeBase<'a> {
    type_: &'a NewTypeImpl,
    /// A value that satisfies the constraints at an address, so that they are not checked again.
    checked: RefCell<Option<(Value, *const Keyword)>>,
}
/// Whether two values are the same object. Always false for values that can not contain others.
fn is_same(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Nil, Value::Nil) => true,
        (Value::List(a), Value::List(b)) | (Value::Tuple(a), Value::Tuple(b)) => Arc::ptr_eq(a, b),
        (Value::Map(a), Value::Map(b)) => Arc::ptr_eq(a, b),
        (Value::Keyword(a), Value::Keyword(b)) => Arc::ptr_eq(a, b),
        (Value::Record(a), Value::Record(b)) => Arc::ptr_eq(a, b),
        (Value::Struct(a), Value::Struct(b)) => Arc::ptr_eq(a, b),
        (Value::Union(a), Value::Union(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// Replaces parts of the behaviour of a new type. Every method defaults to calling `base`. Arrays of
/// the type go through the same methods, item by item.
#[allow(unused_variables)]
pub trait NewTypeOverrides: Send + Sync + 'static {
    /// The supported constraints. Constraints that the subtype does not have are not given to it, so
    /// they have to be checked in [`NewTypeOverrides::apply_constraints`].
    fn constraints(&self, base: &NewTypeBase<'_>) -> Vec<ConstraintSpec> {
        base.constraints()
    }
    /// Combines constraints given by the user of the type with the ones of the subtype.
    fn type_constraints(
        &self,
        constraints: &Keyword,
        subtype_constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> Keyword {
        base.type_constraints(constraints, subtype_constraints)
    }
    fn init(&self, constraints: Keyword, base: &NewTypeBase<'_>) -> TypeResult<Keyword> {
        base.init(constraints)
    }
    fn storage_type(&self, constraints: &Keyword, base: &NewTypeBase<'_>) -> StorageType {
        base.storage_type(constraints)
    }
    fn storage_stability(&self, constraints: &Keyword, base: &NewTypeBase<'_>) -> StorageStability {
        base.storage_stability(constraints)
    }
    fn cast_input(
        &self,
        value: Value,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult {
        base.cast_input(value, constraints)
    }
    fn cast_stored(
        &self,
        value: Value,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult {
        base.cast_stored(value, constraints)
    }
    fn cast_from_embedded(
        &self,
        value: Value,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult {
        base.cast_from_embedded(value, constraints)
    }
    fn cast_from_untrusted_embedded(
        &self,
        value: Value,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult {
        base.cast_from_untrusted_embedded(value, constraints)
    }
    fn dump_to_native(
        &self,
        value: Value,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult {
        base.dump_to_native(value, constraints)
    }
    fn dump_to_embedded(
        &self,
        value: Value,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult {
        base.dump_to_embedded(value, constraints)
    }
    fn apply_constraints(
        &self,
        value: Value,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult {
        base.apply_constraints(value, constraints)
    }
    fn cast_atomic(
        &self,
        value: Expr,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult<Atomic> {
        base.cast_atomic(value, constraints)
    }
    fn apply_atomic_constraints(
        &self,
        value: Expr,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult<Expr> {
        base.apply_atomic_constraints(value, constraints)
    }
    /// Return true when overriding `handle_change` or `prepare_change`.
    fn handles_change(&self, base: &NewTypeBase<'_>) -> bool {
        base.handles_change()
    }
    fn handle_change(
        &self,
        old: &Value,
        new: Value,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult {
        base.handle_change(old, new, constraints)
    }
    fn prepare_change(
        &self,
        old: &Value,
        new: Value,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult {
        base.prepare_change(old, new, constraints)
    }
    fn generator(&self, constraints: &Keyword, base: &NewTypeBase<'_>) -> Option<Gen> {
        base.generator(constraints)
    }

    // Operators: a new type does not have the overloads of its subtype.
    /// See [`Type::operator_overloads`].
    fn operator_overloads(&self) -> Vec<(Operator, [TypeRef; 2], TypeRef)> {
        vec![]
    }
    /// See [`Type::converting_operator_overloads`].
    fn converting_operator_overloads(
        &self,
    ) -> Vec<(Operator, [TypeRef; 2], [TypeRef; 2], TypeRef)> {
        vec![]
    }
    /// See [`Type::function_overloads`].
    fn function_overloads(&self) -> Vec<(Atom, Vec<TypeRef>, TypeRef)> {
        vec![]
    }
    /// See [`Type::evaluate_operator`].
    fn evaluate_operator(&self, op: Operator, left: &Value, right: &Value) -> Result<Evaluated> {
        Ok(Evaluated::Unknown)
    }
    /// See [`Type::operator_expression`].
    fn operator_expression(&self, operator: &OperatorExpr) -> Option<Expr> {
        None
    }
}

impl NewTypeBase<'_> {
    /// The name of the new type.
    pub fn name(&self) -> Atom {
        self.type_.name
    }
    pub fn subtype(&self) -> &TypeRef {
        self.type_.subtype()
    }
    /// Remembers that a value satisfies the constraints.
    pub(super) fn checked(&self, value: Value, constraints: &Keyword) -> Value {
        self.checked.replace(Some((value.clone(), constraints)));
        value
    }
    fn is_checked(&self, value: &Value, constraints: &Keyword) -> bool {
        self.checked.borrow().as_ref().is_some_and(|(checked, with)| {
            std::ptr::eq(*with, constraints) && is_same(checked, value)
        })
    }
    pub fn constraints(&self) -> Vec<ConstraintSpec> {
        self.subtype().module().map(|module| module.constraints()).unwrap_or_default()
    }
    pub fn type_constraints(
        &self,
        constraints: &Keyword,
        subtype_constraints: &Keyword,
    ) -> Keyword {
        constraints.clone().merge(subtype_constraints)
    }
    pub fn init(&self, constraints: Keyword) -> TypeResult<Keyword> {
        if self.type_.lazy_init { Ok(constraints) } else { self.type_.do_init(constraints) }
    }
    pub fn storage_type(&self, constraints: &Keyword) -> StorageType {
        api::storage_type(self.subtype(), &self.type_.sub(constraints))
    }
    pub fn storage_stability(&self, constraints: &Keyword) -> StorageStability {
        api::storage_stability(self.subtype(), &self.type_.sub(constraints))
    }
    /// Casts, and applies the constraints of the subtype and of the new type.
    pub fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let mut value = api::cast(self.subtype(), value, &self.type_.sub(constraints))?;
        if let Some(overrides) = &self.type_.overrides {
            let base = self.type_.base();
            let checked = base.checked(value, constraints);
            value = overrides.apply_constraints(checked, constraints, &base)?;
        }
        Ok(self.checked(value, constraints))
    }
    pub fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        api::cast_stored(self.subtype(), value, &self.type_.sub(constraints))
    }
    pub fn cast_from_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        api::cast_from_embedded(self.subtype(), value, &self.type_.sub(constraints))
    }
    pub fn cast_from_untrusted_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        api::cast_from_untrusted_embedded(self.subtype(), value, &self.type_.sub(constraints))
    }
    pub fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
        api::dump_to_native(self.subtype(), value, &self.type_.sub(constraints))
    }
    pub fn dump_to_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        api::dump_to_embedded(self.subtype(), value, &self.type_.sub(constraints))
    }
    pub fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if self.is_checked(&value, constraints) {
            return Ok(value);
        }
        api::apply_constraints(self.subtype(), value, &self.type_.sub(constraints))
    }
    pub fn cast_atomic(&self, value: Expr, constraints: &Keyword) -> TypeResult<Atomic> {
        if let Some(reason) = self.type_.not_atomic(&value) {
            return Ok(Atomic::NotAtomic(reason));
        }
        let constraints = self.type_.sub(constraints);
        match self.subtype() {
            TypeRef::Module(module) => module.cast_atomic(value, &constraints),
            array => api::cast_atomic(array, value, &constraints),
        }
    }
    pub fn apply_atomic_constraints(&self, value: Expr, constraints: &Keyword) -> TypeResult<Expr> {
        match self.type_.not_atomic(&value) {
            Some(reason) => Err(TypeError::message(reason)),
            None => {
                api::apply_atomic_constraints(self.subtype(), value, &self.type_.sub(constraints))
            }
        }
    }
    pub fn handles_change(&self) -> bool {
        match self.subtype() {
            TypeRef::Module(module) => module.handles_change(),
            TypeRef::Array(_) => true,
        }
    }
    pub fn handle_change(&self, old: &Value, new: Value, constraints: &Keyword) -> TypeResult {
        api::handle_change(self.subtype(), old, new, &self.type_.sub(constraints))
    }
    pub fn prepare_change(&self, old: &Value, new: Value, constraints: &Keyword) -> TypeResult {
        api::prepare_change(self.subtype(), old, new, &self.type_.sub(constraints))
    }
    pub fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let generate = || api::generator(self.subtype(), &self.type_.sub(constraints));
        if self.type_.lazy_init {
            composite::generate_once(self.type_.name, generate)
        } else {
            generate()
        }
    }
}

impl NewType for NewTypeImpl {
    fn subtype_of(&self) -> TypeRef {
        self.subtype().clone()
    }
    fn subtype_constraints(&self) -> Keyword {
        (self.subtype_constraints)()
    }
    fn type_constraints(&self, constraints: &Keyword, subtype_constraints: &Keyword) -> Keyword {
        match &self.overrides {
            Some(o) => o.type_constraints(constraints, subtype_constraints, &self.base()),
            None => self.base().type_constraints(constraints, subtype_constraints),
        }
    }
    fn lazy_init(&self) -> bool {
        self.lazy_init
    }
    fn constraints_of_subtype(&self, constraints: &Keyword) -> Keyword {
        self.sub(constraints).into_owned()
    }
}

/// Calls the override when there is one, and the default behaviour otherwise.
macro_rules! overridable {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $result:ty;)*) => {$(
        fn $name(&self, $($arg: $ty),*) -> $result {
            match &self.overrides {
                Some(overrides) => overrides.$name($($arg,)* &self.base()),
                None => self.base().$name($($arg),*),
            }
        }
    )*};
}

impl Type for NewTypeImpl {
    overridable! {
        constraints() -> Vec<ConstraintSpec>;
        init(constraints: Keyword) -> TypeResult<Keyword>;
        storage_type(constraints: &Keyword) -> StorageType;
        storage_stability(constraints: &Keyword) -> StorageStability;
        cast_input(value: Value, constraints: &Keyword) -> TypeResult;
        cast_stored(value: Value, constraints: &Keyword) -> TypeResult;
        cast_from_embedded(value: Value, constraints: &Keyword) -> TypeResult;
        cast_from_untrusted_embedded(value: Value, constraints: &Keyword) -> TypeResult;
        dump_to_native(value: Value, constraints: &Keyword) -> TypeResult;
        dump_to_embedded(value: Value, constraints: &Keyword) -> TypeResult;
        apply_constraints(value: Value, constraints: &Keyword) -> TypeResult;
        cast_atomic(value: Expr, constraints: &Keyword) -> TypeResult<Atomic>;
        apply_atomic_constraints(value: Expr, constraints: &Keyword) -> TypeResult<Expr>;
        handles_change() -> bool;
        handle_change(old: &Value, new: Value, constraints: &Keyword) -> TypeResult;
        prepare_change(old: &Value, new: Value, constraints: &Keyword) -> TypeResult;
        generator(constraints: &Keyword) -> Option<Gen>;
    }

    fn cast_and_check(&self, value: Value, constraints: &Keyword) -> TypeResult<(Value, bool)> {
        let base = self.base();
        let Some(overrides) = &self.overrides else {
            return Ok((base.cast_input(value, constraints)?, true));
        };
        let value = overrides.cast_input(value, constraints, &base)?;
        let checked = base.is_checked(&value, constraints);
        Ok((value, checked))
    }
    fn cast_and_check_array(
        &self,
        values: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<(Vec<Value>, bool)> {
        api::all_checked(values, |value| api::cast_one(self, value, constraints))
    }
    fn name(&self) -> Atom {
        self.name
    }
    fn new_type(&self) -> Option<&dyn NewType> {
        Some(self)
    }
    fn casts_from_untrusted_embedded(&self) -> bool {
        !self.lazy_init && api::casts_from_untrusted_embedded(self.subtype())
    }
    fn coerce(&self, value: Value, constraints: &Keyword) -> TypeResult {
        api::coerce(self.subtype(), value, &self.sub(constraints))
    }
    fn matches_type(&self, value: &Value, constraints: &Keyword) -> bool {
        api::matches_type(self.subtype(), value, &self.sub(constraints))
    }
    fn cast_in_query(&self, constraints: &Keyword) -> bool {
        api::cast_in_query(self.subtype(), &self.sub(constraints))
    }
    fn include_source(&self, constraints: &Keyword, source: SubjectRef<'_>) -> Keyword {
        let custom = constraints.iter().filter(|(name, _)| self.is_custom(*name));
        let custom = Keyword(custom.cloned().collect());
        api::include_source(self.subtype(), &self.sub(constraints), source).merge(&custom)
    }
    fn custom_apply_constraints_array(&self) -> bool {
        true
    }
    fn apply_constraints_array(
        &self,
        values: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        // Whether `nil` items are allowed was already checked with the constraints of the array.
        let array = Keyword::new()
            .with(atom!("nil_items?"), true)
            .with(atom!("items"), self.sub(constraints).into_owned());
        let type_ = TypeRef::array(self.subtype());
        let values = api::apply_constraints(&type_, Value::from(values), &array)?.wrap_list();
        match self.overrides {
            Some(_) => api::map_with_index(values, |v| self.apply_constraints(v, constraints)),
            None => Ok(values),
        }
    }

    // Changes
    fn handle_change_array_enabled(&self) -> bool {
        self.subtype().module().is_some_and(|module| module.handle_change_array_enabled())
    }
    fn handle_change_array(
        &self,
        old: &[Value],
        new: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        match self.subtype().module() {
            Some(module) => module.handle_change_array(old, new, &self.sub(constraints)),
            None => Ok(new),
        }
    }
    fn prepare_change_array_enabled(&self) -> bool {
        self.subtype().module().is_some_and(|module| module.prepare_change_array_enabled())
    }
    fn prepare_change_array(
        &self,
        old: &[Value],
        new: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        match self.subtype().module() {
            Some(module) => module.prepare_change_array(old, new, &self.sub(constraints)),
            None => Ok(new),
        }
    }

    // Atomics
    fn may_support_atomic_update(&self, constraints: &Keyword) -> bool {
        api::may_support_atomic_update(self.subtype(), &self.sub(constraints))
    }
    fn cast_atomic_array(&self, value: Expr, constraints: &Keyword) -> TypeResult<Atomic> {
        if let Some(reason) = self.not_atomic(&value) {
            return Ok(Atomic::NotAtomic(reason));
        }
        match self.subtype().module() {
            Some(module) => module.cast_atomic_array(value, &self.sub(constraints)),
            None => Ok(Atomic::NotAtomic(
                "cannot currently atomically update doubly nested arrays".into(),
            )),
        }
    }
    fn apply_atomic_constraints_array(
        &self,
        value: Expr,
        constraints: &Keyword,
    ) -> TypeResult<Expr> {
        if let Some(reason) = self.not_atomic(&value) {
            return Err(TypeError::message(reason));
        }
        match self.subtype().module() {
            Some(module) => module.apply_atomic_constraints_array(value, &self.sub(constraints)),
            None => Ok(value),
        }
    }

    // Comparison
    fn equal(&self, left: &Value, right: &Value, constraints: &Keyword) -> bool {
        api::equal(self.subtype(), left, right, &self.sub(constraints))
    }
    fn simple_equality(&self) -> bool {
        api::simple_equality(self.subtype())
    }
    fn simple_equality_comparable(&self) -> bool {
        api::simple_equality_comparable(self.subtype())
    }
    fn to_simple_equality_comparable(&self, value: Value) -> Option<Value> {
        api::to_simple_equality_comparable(self.subtype(), value)
    }

    // Structure
    fn referenced_types(&self, constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
        if self.lazy_init {
            return vec![];
        }
        let merged = self.type_constraints(&self.sub(constraints), &(self.subtype_constraints)());
        vec![(self.subtype().clone(), merged, Value::Atom(atom!("subtype_of")))]
    }
    fn composite(&self, constraints: &Keyword) -> bool {
        api::composite(self.subtype(), &self.sub(constraints))
    }
    fn composite_types(&self, constraints: &Keyword) -> Vec<CompositeField> {
        api::composite_types(self.subtype(), &self.sub(constraints))
    }
    fn embedded(&self) -> bool {
        api::embedded(self.subtype())
    }
    fn embedded_resource(&self) -> Option<Resource> {
        self.subtype().module()?.embedded_resource()
    }
    fn describe(&self, constraints: &Keyword) -> Option<String> {
        api::describe(self.subtype(), &self.sub(constraints))
    }

    // Loading
    fn can_load(&self, constraints: &Keyword) -> bool {
        api::can_load(self.subtype(), &self.sub(constraints))
    }
    fn load(
        &self,
        values: Vec<Value>,
        load: &LoadStatement,
        constraints: &Keyword,
        context: &TypeLoadContext,
    ) -> Result<Vec<Value>> {
        api::load(self.subtype(), values, load, &self.sub(constraints), context)
    }
    fn loaded(
        &self,
        value: &Value,
        path: &[Atom],
        constraints: &Keyword,
        opts: &LoadedOpts,
    ) -> bool {
        api::loaded(self.subtype(), value, path, &self.sub(constraints), opts)
    }
    fn merge_load(
        &self,
        left: &LoadStatement,
        right: &LoadStatement,
        constraints: &Keyword,
        context: &MergeLoadContext,
    ) -> Result<LoadStatement> {
        api::merge_load(self.subtype(), left, right, &self.sub(constraints), context)
    }
    fn get_rewrites(
        &self,
        merged_load: &LoadStatement,
        calculation: &QueryCalculation,
        constraints: &Keyword,
    ) -> Vec<Rewrite> {
        api::get_rewrites(self.subtype(), merged_load, calculation, &self.sub(constraints))
    }
    fn rewrite(&self, value: Value, rewrites: &[Rewrite], constraints: &Keyword) -> Value {
        api::rewrite(self.subtype(), value, rewrites, &self.sub(constraints))
    }

    // Operators
    fn operator_overloads(&self) -> Vec<(Operator, [TypeRef; 2], TypeRef)> {
        self.overrides.as_ref().map(|o| o.operator_overloads()).unwrap_or_default()
    }
    fn converting_operator_overloads(
        &self,
    ) -> Vec<(Operator, [TypeRef; 2], [TypeRef; 2], TypeRef)> {
        self.overrides.as_ref().map(|o| o.converting_operator_overloads()).unwrap_or_default()
    }
    fn function_overloads(&self) -> Vec<(Atom, Vec<TypeRef>, TypeRef)> {
        self.overrides.as_ref().map(|o| o.function_overloads()).unwrap_or_default()
    }
    fn evaluate_operator(&self, op: Operator, left: &Value, right: &Value) -> Result<Evaluated> {
        match &self.overrides {
            Some(overrides) => overrides.evaluate_operator(op, left, right),
            None => Ok(Evaluated::Unknown),
        }
    }
    fn operator_expression(&self, operator: &OperatorExpr) -> Option<Expr> {
        self.overrides.as_ref()?.operator_expression(operator)
    }
}
