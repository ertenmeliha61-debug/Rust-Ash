//! Structs (`Ash.Type.Struct`).

use super::composite::{self, FieldSpec};
use super::map::{cast_map_input, generate_map};
use super::{
    AsType, ConstraintFn, ConstraintKind, ConstraintSpec, MergeLoadContext, Rewrite,
    StorageStability, StorageType, Type, TypeLoadContext, TypeRef, TypeResult, api, embedded,
    typed_struct,
};
use crate::error::{AshError, ErrorKind, Result, TypeError};
use crate::generator::Gen;
use crate::gettext::error_message;
use crate::load::{LoadStatement, LoadedOpts};
use crate::query::QueryCalculation;
use crate::resource::ActionType;
use crate::value::StructValue;
use crate::{Atom, Keyword, Record, Resource, ResourceRef, Value, atom};
use std::borrow::Cow;

/// `:struct`: an instance of a resource, a [typed struct](super::typed_struct), or any other struct.
///
/// The `instance_of` constraint says which struct is expected. The `fields` constraint declares the
/// types of the fields; for resources it defaults to the attributes. With `fields` alone, values
/// are maps with these fields. Without any of them, values can only be used as input, for example
/// for arguments, and can not be stored.
pub struct StructType;

impl AsType for StructType {
    fn type_ref() -> TypeRef {
        TypeRef::new(&StructType)
    }
}

/// What the `instance_of` constraint refers to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InstanceOf {
    Resource(Resource),
    /// The name of a struct that is not a resource.
    Struct(Atom),
}
impl InstanceOf {
    /// Reads the `instance_of` constraint: a resource, a type, or the name of a struct.
    pub fn from_constraints(constraints: &Keyword) -> Option<Self> {
        let named = |name: Atom| match Resource::lookup(name) {
            Some(resource) => InstanceOf::Resource(resource),
            None => InstanceOf::Struct(name),
        };
        Some(match constraints.get(atom!("instance_of"))? {
            Value::Resource(resource) => InstanceOf::Resource(*resource),
            Value::Type(type_) => match type_.module()?.embedded_resource() {
                Some(resource) => InstanceOf::Resource(resource),
                None => named(type_.name()),
            },
            Value::Atom(name) => named(*name),
            Value::Str(name) => named(Atom::new(name)),
            Value::Opaque(reference) => {
                InstanceOf::Resource(reference.downcast_ref::<ResourceRef>()?.get())
            }
            _ => return None,
        })
    }
    pub fn resource(&self) -> Option<Resource> {
        match self {
            InstanceOf::Resource(resource) => Some(*resource),
            InstanceOf::Struct(_) => None,
        }
    }
    /// Whether a value is an instance of this struct.
    pub fn matches(&self, value: &Value) -> bool {
        let name = match self {
            InstanceOf::Resource(resource) => resource.name(),
            InstanceOf::Struct(name) => *name,
        };
        composite::struct_name(value) == Some(name)
    }
    /// A new instance with the given fields set, and the others at their defaults (`struct/2`).
    /// Unknown fields are ignored.
    pub fn build(&self, fields: impl IntoIterator<Item = (Atom, Value)>) -> Value {
        match self {
            InstanceOf::Resource(resource) => {
                let mut record = Record::new(*resource);
                for (name, value) in fields {
                    if let Some(field) = record.fields.get_mut(&name) {
                        *field = value;
                    }
                }
                record.into()
            }
            InstanceOf::Struct(name) => {
                let mut instance = StructValue::new(*name);
                let defaults = typed_struct::struct_defaults(*name);
                let closed = defaults.is_some();
                instance.fields = defaults.unwrap_or_default();
                for (name, value) in fields {
                    if !closed || instance.fields.contains_key(&name) {
                        instance.fields.insert(name, value);
                    }
                }
                instance.into()
            }
        }
    }
}

/// The declared fields, or the attributes when the struct is a resource.
fn fields<'a>(constraints: &'a Keyword) -> Option<Vec<FieldSpec<'a>>> {
    if constraints.has_key(atom!("fields")) {
        return composite::fields(constraints);
    }
    let resource = InstanceOf::from_constraints(constraints)?.resource()?;
    Some(
        resource
            .attributes()
            .iter()
            .map(|attribute| FieldSpec {
                name: attribute.name,
                type_: attribute.type_.clone(),
                constraints: Cow::Borrowed(&attribute.constraints),
                allow_nil: attribute.allow_nil,
                init: true,
            })
            .collect(),
    )
}

/// The resource, for constraints that say that the value is an instance of one.
fn resource(constraints: &Keyword) -> Option<Resource> {
    InstanceOf::from_constraints(constraints)?.resource()
}

impl Type for StructType {
    fn name(&self) -> Atom {
        atom!("Ash.Type.Struct")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Map
    }
    fn acts_as(&self, _constraints: &Keyword) -> Option<TypeRef> {
        Some(TypeRef::new(&super::map::MapType))
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        vec![
            ConstraintSpec::new(
                "instance_of",
                ConstraintKind::Custom(ConstraintFn(|value| match value {
                    Value::Nil
                    | Value::Atom(_)
                    | Value::Str(_)
                    | Value::Type(_)
                    | Value::Resource(_)
                    | Value::Opaque(_) => Ok(value),
                    value => Err(format!("expected atom, got: {value:?}")),
                })),
                "The struct that the value should be an instance of: a resource, a typed struct, \
                 or the name of a struct.",
            ),
            ConstraintSpec::new(
                "preserve_nil_values?",
                ConstraintKind::Bool,
                "Controls how loading stored or embedded values treats `nil` field values. By \
                 default, loading keeps the struct default for those fields. Set it to true to load \
                 `nil` instead. Input casting ignores this option.",
            )
            .default(false),
            composite::fields_constraint(
                "The types of the fields in the struct, and their constraints.",
            ),
        ]
    }
    fn init(&self, constraints: Keyword) -> TypeResult<Keyword> {
        composite::init_fields(constraints)
    }
    fn matches_type(&self, value: &Value, constraints: &Keyword) -> bool {
        match InstanceOf::from_constraints(constraints) {
            Some(instance_of) => instance_of.matches(value),
            None => composite::is_struct(value),
        }
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        cast_map_input(value)
    }
    // Stored fields are in the embedded format, because data layers encode the map as JSON.
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let (true, Some(fields)) = (composite::is_map(&value), fields(constraints)) else {
            return Err(TypeError::Invalid);
        };
        let keep_nil = constraints.get_bool(atom!("preserve_nil_values?")) == Some(true);
        let cast = composite::convert_fields(
            &fields,
            |name| composite::fetch_field(&value, name),
            api::cast_from_embedded,
        )?;
        let present = cast.into_iter().filter_map(|(name, value)| Some((name, value?)));
        Ok(match InstanceOf::from_constraints(constraints) {
            Some(instance_of) => {
                instance_of.build(present.filter(|(_, value)| keep_nil || !value.is_nil()))
            }
            None => Value::map(present.collect()),
        })
    }
    /// `nil` fields are always kept.
    fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let (true, Some(fields)) = (composite::is_map(&value), fields(constraints)) else {
            return Err(TypeError::Invalid);
        };
        let dumped = composite::convert_fields(
            &fields,
            |name| composite::fetch_atom_field(&value, name),
            api::dump_to_embedded,
        )?;
        let present = dumped.into_iter().filter_map(|(name, value)| Some((name, value?)));
        Ok(Value::map(present.collect()))
    }
    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        let instance_of = InstanceOf::from_constraints(constraints);
        let matches = instance_of.is_some_and(|instance_of| instance_of.matches(&value));
        if matches && constraints.fetch(atom!("fields")).is_nil() {
            return Ok(value);
        }
        if let Some(fields) = fields(constraints) {
            let checked =
                composite::check_fields(&fields, |name| composite::fetch_field(&value, name))?;
            return Ok(match instance_of {
                Some(instance_of) => instance_of.build(checked),
                None => Value::map(checked.into_iter().collect()),
            });
        }
        match instance_of {
            Some(_) if matches => Ok(value),
            None if composite::is_struct(&value) => Ok(value),
            _ => Err(error_message("is invalid").into()),
        }
    }
    fn storage_stability(&self, constraints: &Keyword) -> StorageStability {
        composite::storage_stability(composite::fields(constraints))
    }
    fn referenced_types(&self, constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
        composite::referenced_types(constraints, atom!("fields"))
    }
    /// Requires the `instance_of` constraint.
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let instance_of = InstanceOf::from_constraints(constraints)?;
        let maps = generate_map(composite::fields(constraints))?;
        Some(Gen::new(move |rng| {
            let map = maps.generate(rng);
            let fields = map.as_map().into_iter().flatten();
            instance_of
                .build(fields.filter_map(|(name, value)| Some((name.as_atom()?, value.clone()))))
        }))
    }

    fn can_load(&self, constraints: &Keyword) -> bool {
        resource(constraints).is_some()
    }
    fn load(
        &self,
        values: Vec<Value>,
        load: &LoadStatement,
        constraints: &Keyword,
        context: &TypeLoadContext,
    ) -> Result<Vec<Value>> {
        let Some(resource) = resource(constraints) else {
            return Err(AshError::new(ErrorKind::InvalidLoad).with("load", format!("{load:?}")));
        };
        // Without a read action there is no way to load.
        if resource.primary_action(ActionType::Read).is_none() {
            return Ok(values);
        }
        let opts = composite::load_opts(context);
        embedded::map_records(values, |mut records| {
            if opts.authorize == Some(true) {
                records = hide_forbidden_fields(records, resource, &opts)?;
            }
            if load.is_empty() { Ok(records) } else { crate::load(records, load.clone(), opts) }
        })
    }
    fn loaded(
        &self,
        value: &Value,
        path: &[Atom],
        _constraints: &Keyword,
        opts: &LoadedOpts,
    ) -> bool {
        embedded::path_loaded(value, path, opts)
    }
    fn merge_load(
        &self,
        left: &LoadStatement,
        right: &LoadStatement,
        constraints: &Keyword,
        context: &MergeLoadContext,
    ) -> Result<LoadStatement> {
        match resource(constraints) {
            Some(resource) => embedded::merge_loads(resource, left, right, context),
            None => {
                Err("Structs must have an `instance_of` constraint to be loaded through".into())
            }
        }
    }
    fn get_rewrites(
        &self,
        merged_load: &LoadStatement,
        calculation: &QueryCalculation,
        constraints: &Keyword,
    ) -> Vec<Rewrite> {
        match resource(constraints) {
            Some(resource) => embedded::rewrites(resource, merged_load, calculation),
            None => vec![],
        }
    }
    fn rewrite(&self, value: Value, rewrites: &[Rewrite], _constraints: &Keyword) -> Value {
        embedded::rewrite(value, rewrites)
    }
}

/// Applies field policies to fields that already have a value. What is loaded is read again by the
/// read action, which applies them, too.
fn hide_forbidden_fields(
    records: Vec<Record>,
    resource: Resource,
    opts: &crate::Opts,
) -> Result<Vec<Record>> {
    let Some(sample) = records.first() else {
        return Ok(records);
    };
    let names = (resource.attributes().iter().map(|field| field.name))
        .chain(resource.calculations().iter().map(|field| field.name))
        .chain(resource.aggregates().iter().map(|field| field.name));
    let populated: Vec<Atom> = names
        .filter(|name| sample.get(*name).is_some_and(|value| !value.is_not_loaded()))
        .collect();
    if populated.is_empty() {
        return Ok(records);
    }
    embedded::apply_field_level_auth(resource, records, &populated, opts)
}
