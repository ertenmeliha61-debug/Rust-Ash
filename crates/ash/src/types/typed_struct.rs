//! Typed structs (`Ash.TypedStruct`): structs with a type for every field, that can be used as a
//! type themselves. Usually defined with [`typed_struct!`](crate::typed_struct!).
//!
//! Instances are [`StructValue`]s that carry the name of the typed struct. Other structs can be
//! made known with [`define_struct`], to use them for the `instance_of` constraint of `:struct`.

use super::composite::{self, decode_json, to_invalid_attributes};
use super::new_type::{NewTypeBase, NewTypeImpl, NewTypeOverrides};
use super::structs::{InstanceOf, StructType};
use super::{Type, TypeRef, TypeResult, api, registry};
use crate::error::{TypeError, to_error_class};
use crate::resource::DefaultValue;
use crate::value::StructValue;
use crate::{Atom, Keyword, Labels, Map, Result, Value, atom};
use indexmap::IndexMap;
use parking_lot::RwLock;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, OnceLock};

/// A field of a typed struct.
#[derive(Clone, Debug)]
pub struct TypedStructField {
    pub name: Atom,
    pub type_: TypeRef,
    pub constraints: Keyword,
    pub allow_nil: bool,
    pub default: Option<DefaultValue>,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
}
impl TypedStructField {
    pub fn new(name: impl Into<Atom>, type_: impl Into<TypeRef>) -> Self {
        TypedStructField {
            name: name.into(),
            type_: type_.into(),
            constraints: Keyword::new(),
            allow_nil: true,
            default: None,
            description: None,
            labels: Labels::default(),
        }
    }
}

/// The definition behind [`typed_struct!`](crate::typed_struct!).
#[derive(Clone, Debug)]
pub struct TypedStructDef {
    pub name: Atom,
    pub fields: Vec<TypedStructField>,
}

type PrepareInput = Box<dyn Fn(Map) -> Map + Send + Sync>;
struct Definition {
    def: TypedStructDef,
    prepare: Option<PrepareInput>,
    /// The constraints of the `struct` type, initialized on first use.
    constraints: OnceLock<Keyword>,
}
static DEFINITIONS: LazyLock<RwLock<HashMap<Atom, &'static Definition>>> =
    LazyLock::new(Default::default);

fn definition(name: Atom) -> Option<&'static Definition> {
    DEFINITIONS.read().get(&name).copied()
}

impl TypedStructDef {
    pub fn new(name: impl Into<Atom>, fields: Vec<TypedStructField>) -> Self {
        TypedStructDef { name: name.into(), fields }
    }
    /// The type for a definition: a new type of `struct` with `fields` constraints. Also registers it.
    pub fn into_type(self) -> TypeRef {
        self.define(None)
    }
    /// [`TypedStructDef::into_type`] with a function that changes the input before instances are
    /// created from it, for example to compute missing fields. This is what overriding `new/1` is
    /// used for in Elixir.
    pub fn into_type_with(self, prepare: impl Fn(Map) -> Map + Send + Sync + 'static) -> TypeRef {
        self.define(Some(Box::new(prepare)))
    }
    fn define(self, prepare: Option<PrepareInput>) -> TypeRef {
        let name = self.name;
        let definition: &'static Definition =
            Box::leak(Box::new(Definition { def: self, prepare, constraints: OnceLock::new() }));
        DEFINITIONS.write().insert(name, definition);
        let type_ = TypeRef::from_dynamic(NewTypeImpl::new(
            name,
            || TypeRef::new(&StructType),
            || definition.def.constraints(),
            false,
            Some(Box::new(TypedStructType(&definition.def))),
        ));
        registry::register(type_.clone());
        type_
    }
    /// The definition of a typed struct, by its type.
    pub fn of(type_: &TypeRef) -> Option<&'static TypedStructDef> {
        TypedStructDef::lookup(type_.module()?.name())
    }
    /// The definition of a typed struct that was turned into a type before, by its name.
    pub fn lookup(name: impl Into<Atom>) -> Option<&'static TypedStructDef> {
        definition(name.into()).map(|definition| &definition.def)
    }

    pub fn field_names(&self) -> Vec<Atom> {
        self.fields.iter().map(|field| field.name).collect()
    }
    pub fn field(&self, name: &str) -> Option<&TypedStructField> {
        self.fields.iter().find(|field| field.name.as_str() == name)
    }
    /// The constraints for the `struct` type.
    pub fn constraints(&self) -> Keyword {
        let fields: Keyword = self
            .fields
            .iter()
            .map(|field| {
                let mut config = Keyword::new()
                    .with(atom!("type"), field.type_.clone())
                    .with(atom!("constraints"), field.constraints.clone())
                    .with(atom!("allow_nil?"), field.allow_nil);
                if let Some(description) = &field.description {
                    config.put(atom!("description"), description);
                }
                if !field.labels.is_empty() {
                    config.put(atom!("labels"), field.labels.to_keyword());
                }
                (field.name, config)
            })
            .collect();
        Keyword::new().with(atom!("fields"), fields).with(atom!("instance_of"), self.name)
    }
    fn defaults(&self) -> impl Iterator<Item = (Atom, Value)> + '_ {
        self.fields.iter().filter_map(|field| {
            let default = field.default.as_ref()?.resolve();
            Some((field.name, default.into_option()?))
        })
    }

    /// Fields that were not given are `nil`, also when the definition was not made a type yet, so
    /// that nothing else knows its fields.
    fn with_every_field(&self, mut value: StructValue) -> StructValue {
        if self.fields.iter().any(|field| !value.fields.contains_key(&field.name)) {
            let mut take = |name| value.fields.shift_remove(&name).unwrap_or(Value::Nil);
            value.fields = self.fields.iter().map(|f| (f.name, take(f.name))).collect();
        }
        value
    }
    /// Casts and validates input, and fills in defaults (`new/1`).
    pub fn new_value(&self, input: Map) -> Result<StructValue> {
        let definition = definition(self.name);
        let mut input = match definition.and_then(|definition| definition.prepare.as_ref()) {
            Some(prepare) => prepare(input),
            None => input,
        };
        for (name, default) in self.defaults() {
            if !input.has_name(name) {
                input.put(name, default);
            }
        }
        let initialize = || {
            api::init(&TypeRef::new(&StructType), self.constraints())
                .unwrap_or_else(|error| panic!("invalid definition of {}: {error}", self.name))
        };
        let constraints = match definition {
            Some(definition) => Cow::Borrowed(definition.constraints.get_or_init(initialize)),
            None => Cow::Owned(initialize()),
        };
        match StructType.apply_constraints(input.into(), &constraints) {
            Ok(Value::Struct(value)) => Ok(self.with_every_field(Arc::unwrap_or_clone(value))),
            Ok(other) => Err(TypeError::message(format!("unexpected value {other:?}")).into()),
            Err(error) => {
                let mut errors = to_invalid_attributes(error);
                Err(if errors.len() == 1 { errors.remove(0) } else { to_error_class(errors) })
            }
        }
    }
}

/// Casts input like `new/1` before treating it as a struct, so that defaults are applied.
struct TypedStructType(&'static TypedStructDef);
impl NewTypeOverrides for TypedStructType {
    fn cast_input(
        &self,
        value: Value,
        constraints: &Keyword,
        base: &NewTypeBase<'_>,
    ) -> TypeResult {
        let input = match &value {
            Value::Nil => return Ok(value),
            Value::Str(text) if text.is_empty() => return Ok(Value::Nil),
            Value::Str(text) => return self.cast_input(decode_json(text)?, constraints, base),
            _ if InstanceOf::Struct(self.0.name).matches(&value) => {
                return base.cast_input(value, constraints);
            }
            Value::Map(map) => (**map).clone(),
            Value::Struct(value) => {
                value.fields.iter().map(|(name, value)| (*name, value.clone())).collect()
            }
            Value::Record(record) => {
                record.fields.iter().map(|(name, value)| (*name, value.clone())).collect()
            }
            Value::Keyword(fields) => fields.iter().cloned().collect(),
            Value::List(pairs) => pairs
                .iter()
                .map(|pair| match pair.as_tuple()? {
                    [name, value] => Some((name.clone(), value.clone())),
                    _ => None,
                })
                .collect::<Option<Map>>()
                .ok_or(TypeError::Invalid)?,
            other if composite::is_struct(other) => Map::new(),
            _ => return Err(TypeError::Invalid),
        };
        let value = self
            .0
            .new_value(input)
            .map_err(|error| TypeError::Errors(error.leaves().into_iter().cloned().collect()))?;
        Ok(base.checked(value.into(), constraints))
    }
}

// ----------------------------------------------------------------------------------- Other structs

static STRUCTS: LazyLock<RwLock<HashMap<Atom, IndexMap<Atom, Value>>>> =
    LazyLock::new(Default::default);

/// Declares the fields of a struct that is not a typed struct, with their default values. New
/// instances only have declared fields. Structs that were not declared have the fields that they are
/// given.
pub fn define_struct(name: impl Into<Atom>, fields: IndexMap<Atom, Value>) {
    STRUCTS.write().insert(name.into(), fields);
}
/// The fields of a new instance of a struct, if it is known.
pub(super) fn struct_defaults(name: Atom) -> Option<IndexMap<Atom, Value>> {
    if let Some(def) = TypedStructDef::lookup(name) {
        return Some(
            def.fields
                .iter()
                .map(|field| {
                    let default = field.default.as_ref().map(DefaultValue::resolve);
                    (field.name, default.unwrap_or(Value::Nil))
                })
                .collect(),
        );
    }
    STRUCTS.read().get(&name).cloned()
}
