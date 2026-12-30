//! Unions (`Ash.Type.Union`): values of one of several types.
//!
//! The members are declared by the `types` constraint. A member can have a *tag*: a field that has
//! a certain value in the input. Input without a matching tag is cast to the untagged members in
//! order, and the first one that accepts it wins.
//!
//! ```
//! use ash::prelude::*;
//! use ash::types::{cast_input, init};
//!
//! let type_ = TypeRef::from("union");
//! let constraints = kw! { types: kw! {
//!     user: kw! { type: "map", tag: atom!("type"), tag_value: "user" },
//!     number: kw! { type: "integer" },
//!     text: kw! { type: "string" },
//! } };
//! # let constraints = init(&type_, constraints).unwrap();
//! let member = |input: Value| {
//!     let Ok(Value::Union(union)) = cast_input(&type_, input, &constraints) else { panic!() };
//!     union.type_name
//! };
//! assert_eq!(member(map! { type: "user", name: "Ada" }.into()), "user");
//! assert_eq!(member("12".into()), "number");
//! assert_eq!(member("twelve".into()), "text");
//! ```
//!
//! Values are [`Union`]s of the name of the member and its value. These can be given as input as
//! well, or as a map with the string keys `_union_type` and `_union_value`.

use super::composite::{self, FieldSpec, as_keyword};
use super::constraints::type_from_value;
use super::{
    AsType, ConstraintKind, ConstraintSpec, MergeLoadContext, Rewrite, RewriteStep,
    StorageStability, StorageType, Type, TypeLoadContext, TypeRef, TypeResult, api, embedded,
};
use crate::error::{AshError, ErrorDetail, Result, TypeError};
use crate::generator::Gen;
use crate::load::{LoadItem, LoadStatement, LoadedOpts};
use crate::query::QueryCalculation;
use crate::value::Union;
use crate::{Atom, Keyword, Map, Record, SubjectRef, Value, atom};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

/// `:union`: see the [module documentation](self).
pub struct UnionType;

impl AsType for UnionType {
    fn type_ref() -> TypeRef {
        TypeRef::new(&UnionType)
    }
}

/// A member of a union.
#[derive(Clone, Debug)]
pub struct Member<'a> {
    pub name: Atom,
    pub type_: TypeRef,
    pub constraints: Cow<'a, Keyword>,
    pub tag: Option<Atom>,
    pub tag_value: Value,
    /// Whether the tag is part of the input for the type of the member.
    pub cast_tag: bool,
}
impl<'a> Member<'a> {
    fn parse(name: Atom, config: &'a Value) -> Self {
        let field = FieldSpec::parse(name, config)
            .unwrap_or_else(|| composite::no_type("union type", name, config));
        let config = as_keyword(config).unwrap_or_default();
        Member {
            name,
            type_: field.type_,
            constraints: field.constraints,
            tag: config.get(atom!("tag")).and_then(Value::as_text).map(Atom::new),
            tag_value: config.fetch(atom!("tag_value")),
            cast_tag: config.get_bool(atom!("cast_tag?")) != Some(false),
        }
    }
    fn has_tag(&self, value: &Value) -> bool {
        self.tag.is_some_and(|tag| tags_equal(&self.tag_value, &get_tag(value, tag)))
    }
    /// The constraints to use the type with in a union with the given constraints. Embedded resources
    /// get to know the source of the value, and the tag, so that it is not an unknown input.
    fn constraints_in(&self, union: &Keyword) -> Keyword {
        let mut constraints = self.constraints.clone().into_owned();
        if api::embedded(&self.type_) {
            if let Some(tag) = self.tag {
                constraints.put(atom!("__union_tag__"), tag);
            }
            constraints.put_new(atom!("include_source?"), include_source_default(union));
        }
        match composite::source_of(union) {
            Some(source) => api::include_source(&self.type_, &constraints, source),
            None => constraints,
        }
    }
}

/// The members of a union.
pub fn members(constraints: &Keyword) -> Vec<Member<'_>> {
    match declared(constraints) {
        Some(declared) => {
            declared.iter().map(|(name, config)| Member::parse(*name, config)).collect()
        }
        None => vec![],
    }
}
/// The member with the given name.
pub fn member(constraints: &Keyword, name: Atom) -> Option<Member<'_>> {
    let (name, config) = declared(constraints)?.iter().find(|(other, _)| *other == name)?;
    Some(Member::parse(*name, config))
}
fn declared(constraints: &Keyword) -> Option<&Keyword> {
    constraints.get(atom!("types")).and_then(Value::as_keyword)
}

fn include_source_default(constraints: &Keyword) -> bool {
    constraints
        .get_bool(atom!("include_source?"))
        .unwrap_or_else(|| crate::config::get().include_embedded_source_by_default)
}

fn get_tag(value: &Value, tag: Atom) -> Value {
    composite::fetch_field(value, tag).unwrap_or(Value::Nil)
}
/// Atoms and their text are the same tag.
fn tags_equal(expected: &Value, actual: &Value) -> bool {
    fn atom_text(value: &Value) -> Option<&str> {
        match value {
            Value::Nil => Some(""),
            Value::Bool(true) => Some("true"),
            Value::Bool(false) => Some("false"),
            Value::Atom(atom) => Some(atom.as_str()),
            _ => None,
        }
    }
    expected.loose_eq(actual)
        || match (expected, actual) {
            (atom, Value::Str(text)) | (Value::Str(text), atom) => atom_text(atom) == Some(&**text),
            _ => false,
        }
}

// ---------------------------------------------------------------------------------------- Casting

/// The outcome of casting to one member.
enum Attempt {
    Cast(Value),
    /// The value does not fit: try the next member.
    Next(TypeError),
    /// The tag matches, so this is the error to report.
    Failed(TypeError),
}

fn cast_member(
    value: Value,
    constraints: &Keyword,
    member: &Member<'_>,
    tags_must_match: bool,
) -> Attempt {
    let union = |value| Value::union(member.name, value);
    let Some(tag) = member.tag else {
        return match api::cast(&member.type_, value, &member.constraints) {
            Ok(value) => Attempt::Cast(union(value)),
            Err(error) => Attempt::Next(error),
        };
    };
    if !composite::is_map(&value) {
        return Attempt::Next("is not a map".into());
    }
    if tags_must_match && !member.has_tag(&value) {
        return Attempt::Next(format!("{tag} does not equal {}", member.tag_value).into());
    }
    let mut value = value;
    if let (Value::Record(record), false) = (&mut value, member.cast_tag) {
        let default = Record::new(record.resource).value(tag);
        Arc::make_mut(record).fields.insert(tag, default);
    }
    if let Value::Map(map) = &mut value {
        let resource = member.type_.module().and_then(|module| module.embedded_resource());
        let map = Arc::make_mut(map);
        // Forms submit lists as maps.
        for attribute in resource.iter().flat_map(|resource| resource.attributes()) {
            if attribute.type_.is_array() {
                lists_from_maps(map, attribute.name);
            }
        }
        if !member.cast_tag {
            map.remove_name(tag);
        }
    }
    match api::cast(&member.type_, value, &member.constraints_in(constraints)) {
        Ok(value) => Attempt::Cast(union(value)),
        Err(error) => Attempt::Failed(error),
    }
}
fn lists_from_maps(map: &mut Map, name: Atom) {
    for key in [Value::Atom(name), Value::str(name.as_str())] {
        if let Some(value) = map.0.get_mut(&key) {
            if let Value::Map(items) = value {
                *value = Value::list(items.values());
            }
            return;
        }
    }
}

/// Casts to the member that the input names.
fn cast_to(value: Value, constraints: &Keyword, name: Atom) -> TypeResult {
    let member = member(constraints, name).ok_or(TypeError::Invalid)?;
    match cast_member(value, constraints, &member, false) {
        Attempt::Cast(value) => Ok(value),
        Attempt::Next(error) | Attempt::Failed(error) => Err(error),
    }
}

fn cast_input(value: Value, constraints: &Keyword) -> TypeResult {
    match value {
        Value::Nil => return Ok(Value::Nil),
        Value::Union(union) => {
            let Union { type_name, value } = Arc::unwrap_or_clone(union);
            return cast_to(value, constraints, type_name);
        }
        Value::Map(map) if map.contains_key(&Value::str("_union_type")) => {
            let mut map = Arc::unwrap_or_clone(map);
            let type_ = map.remove(&Value::str("_union_type")).unwrap_or(Value::Nil);
            let known = members(constraints)
                .iter()
                .map(|member| member.name)
                .find(|name| matches!(&type_, Value::Str(type_) if name.as_str() == &**type_));
            let mut value = map.remove(&Value::str("_union_value")).unwrap_or_else(|| map.into());
            if let Some(name) = known {
                return cast_to(value, constraints, name);
            }
            if let Value::Map(map) = &mut value {
                Arc::make_mut(map).remove(&Value::str("_union_type"));
            }
            return cast_input(value, constraints);
        }
        _ => {}
    }
    let mut errors: Vec<(Atom, TypeError)> = vec![];
    for member in members(constraints) {
        match cast_member(value.clone(), constraints, &member, true) {
            Attempt::Cast(value) => return Ok(value),
            Attempt::Failed(error) => return Err(error),
            Attempt::Next(error) => errors.push((member.name, error)),
        }
    }
    let lines: Vec<String> = errors
        .into_iter()
        .rev()
        .map(|(name, error)| format!("  {name}: {}", inspect_error(error)))
        .collect();
    Err(format!("No union type matched\n{}", lines.join("\n")).into())
}
fn inspect_error(error: TypeError) -> String {
    let details = error.into_details();
    if let [Ok(ErrorDetail { message, vars })] = &details[..]
        && vars.is_empty()
    {
        return format!("{:?}", Value::str(message));
    }
    let details: Vec<String> = details
        .into_iter()
        .map(|detail| match detail {
            Ok(ErrorDetail { message, vars }) => {
                let detail = Keyword::new().with(atom!("message"), message);
                format!("{:?}", Keyword(detail.into_iter().chain(vars).collect()))
            }
            Err(error) => format!("{error:?}"),
        })
        .collect();
    format!("[{}]", details.join(", "))
}

#[derive(Clone, Copy, PartialEq)]
enum Storage {
    TypeAndValue,
    MapWithTag,
}
fn storage(constraints: &Keyword) -> Storage {
    match constraints.get(atom!("storage")).and_then(Value::as_text) {
        Some("map_with_tag") => Storage::MapWithTag,
        _ => Storage::TypeAndValue,
    }
}
fn require_tag(member: &Member<'_>, constraints: &Keyword) -> TypeResult<Atom> {
    member.tag.filter(|_| !member.tag_value.is_nil()).ok_or_else(|| {
        AshError::framework(format!(
            "Found a type without a tag when using the `:map_with_tag` storage constraint. \
             Constraints: {:?}",
            constraints.drop_keys(&["__source__"])
        ))
        .into()
    })
}

// ---------------------------------------------------------------------------------------- Changes

/// Runs `f` with the type and constraints of a member, on the values inside of the unions.
fn change_member(
    constraints: &Keyword,
    name: Atom,
    f: impl FnOnce(&Member<'_>) -> TypeResult,
) -> TypeResult {
    let member = member(constraints, name).ok_or(TypeError::Invalid)?;
    Ok(Value::union(name, f(&member)?))
}
fn handle_member_change(constraints: &Keyword, name: Atom, old: &Value, new: Value) -> TypeResult {
    change_member(constraints, name, |member| {
        api::handle_change(&member.type_, old, new, &member.constraints_in(constraints))
    })
}
fn prepare_member_change(constraints: &Keyword, name: Atom, old: &Value, new: Value) -> TypeResult {
    change_member(constraints, name, |member| {
        api::prepare_change(&member.type_, old, new, &member.constraints_in(constraints))
    })
}

fn any_member(constraints: &Keyword, f: impl Fn(&dyn Type) -> bool) -> bool {
    fn innermost(type_: &TypeRef) -> &'static dyn Type {
        match type_ {
            TypeRef::Module(module) => *module,
            TypeRef::Array(inner) => innermost(inner),
        }
    }
    members(constraints).iter().any(|member| f(innermost(&member.type_)))
}

/// Groups the values of unions by member, with their positions.
fn group_unions(values: Vec<Value>) -> BTreeMap<Atom, Vec<(usize, Value)>> {
    let mut groups: BTreeMap<Atom, Vec<(usize, Value)>> = BTreeMap::new();
    for (index, value) in values.into_iter().enumerate() {
        if let Value::Union(union) = value {
            let Union { type_name, value } = Arc::unwrap_or_clone(union);
            groups.entry(type_name).or_default().push((index, value));
        }
    }
    groups
}
/// Changes the values of every group as a whole, and puts the results back in their positions.
fn change_groups(
    old: &[Value],
    groups: BTreeMap<Atom, Vec<(usize, Value)>>,
    out: &mut [Value],
    mut change: impl FnMut(Atom, Value, Value) -> TypeResult,
) -> TypeResult<()> {
    let mut old = group_unions(old.to_vec());
    for (name, group) in groups {
        let old = old.remove(&name).unwrap_or_default();
        let old = Value::list(old.into_iter().map(|(_, value)| value));
        let (positions, new): (Vec<usize>, Vec<Value>) = group.into_iter().unzip();
        let changed = change(name, old, Value::list(new))?.wrap_list();
        for (position, value) in positions.into_iter().zip(changed) {
            out[position] = Value::union(name, value);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------- Loading

/// The statement for a member: what is loaded on it, and what is loaded on every member (`:*`).
/// `None` when it is not mentioned.
fn load_for(load: &LoadStatement, name: Atom) -> [Option<LoadStatement>; 2] {
    let mut found = [None, None];
    for item in load.iter() {
        let (index, nested) = match item {
            LoadItem::All => (1, LoadStatement::new()),
            LoadItem::Field { name: other, nested, .. } if *other == "*" => (1, nested.clone()),
            LoadItem::Field { name: other, nested, .. } if *other == name => (0, nested.clone()),
            _ => continue,
        };
        found[index].get_or_insert_with(LoadStatement::new).extend(nested);
    }
    found
}

impl Type for UnionType {
    fn name(&self) -> Atom {
        atom!("Ash.Type.Union")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Map
    }
    fn acts_as(&self, _constraints: &Keyword) -> Option<TypeRef> {
        Some(TypeRef::new(&super::map::MapType))
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        let one_of = vec![Value::atom("type_and_value"), Value::atom("map_with_tag")];
        vec![
            ConstraintSpec::new(
                "storage",
                ConstraintKind::OneOf(one_of),
                "How the value will be stored when persisted. `:type_and_value` will store the \
                 type and value in a map like so `{type: :type_name, value: the_value}`. \
                 `:map_with_tag` will store the value directly. This only works if all types have \
                 a `tag` and `tag_value` configured.",
            )
            .default(atom!("type_and_value")),
            ConstraintSpec::new(
                "include_source?",
                ConstraintKind::Bool,
                "Whether to include the source changeset in the context. Defaults to the \
                 `include_embedded_source_by_default` setting.",
            )
            .default(crate::config::get().include_embedded_source_by_default),
            ConstraintSpec::new(
                "types",
                ConstraintKind::Any,
                "The types to be unioned, a map of an identifier for the enum value to its \
                 configuration.",
            ),
        ]
    }
    fn init(&self, mut constraints: Keyword) -> TypeResult<Keyword> {
        let key = atom!("types");
        let types = constraints.fetch(key);
        let Some(declared) = as_keyword(&types) else {
            return Err(format!("types must be a list, got `{types}`").into());
        };
        let mut initialized = Keyword::new();
        for (name, config) in declared.iter() {
            let Some(config) = as_keyword(config) else {
                return Err(format!("expected a keyword list for {name:?}, got: {config:?}").into());
            };
            let type_ = config.fetch(atom!("type"));
            let Some(resolved) = type_from_value(&type_) else {
                return Err(format!("Unknown type in union type \"{name}\": {type_:?}").into());
            };
            let constraints = composite::init_member(&config, &resolved)?;
            let mut config = config.into_owned();
            config.put_first(atom!("type"), resolved).put_first(atom!("constraints"), constraints);
            initialized.put(*name, config);
        }
        constraints.put_first(key, initialized);
        Ok(constraints)
    }
    fn include_source(&self, constraints: &Keyword, source: SubjectRef<'_>) -> Keyword {
        embedded::include_source(constraints, source)
    }

    fn matches_type(&self, value: &Value, constraints: &Keyword) -> bool {
        value.as_union().is_some_and(|union| {
            member(constraints, union.type_name).is_some_and(|member| {
                api::matches_type(&member.type_, &union.value, &member.constraints)
            })
        })
    }
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        cast_input(value, constraints)
    }
    // Stored values are in the embedded format, because data layers encode them as JSON.
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let map = match &value {
            Value::Nil => return Ok(value),
            Value::Map(map) => map,
            _ => return Err(TypeError::Invalid),
        };
        let (member, value) = match storage(constraints) {
            Storage::TypeAndValue => {
                let (Some(type_), Some(value)) = (map.get_str("type"), map.get_str("value")) else {
                    return Err(TypeError::Invalid);
                };
                let member = type_
                    .as_text()
                    .and_then(Atom::existing)
                    .and_then(|name| member(constraints, name))
                    .ok_or(TypeError::Invalid)?;
                (member, value.clone())
            }
            Storage::MapWithTag => {
                let mut found = None;
                for member in members(constraints) {
                    require_tag(&member, constraints)?;
                    if member.has_tag(&value) {
                        found = Some(member);
                        break;
                    }
                }
                (found.ok_or(TypeError::Invalid)?, value)
            }
        };
        let cast = api::cast_from_embedded(&member.type_, value, &member.constraints)?;
        Ok(Value::union(member.name, cast))
    }
    fn dump_to_native(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let union = match value {
            Value::Nil => return Ok(value),
            Value::Union(union) => Arc::unwrap_or_clone(union),
            _ => return Err(TypeError::Invalid),
        };
        let member = member(constraints, union.type_name).ok_or(TypeError::Invalid)?;
        let dump = |value| api::dump_to_embedded(&member.type_, value, &member.constraints);
        match storage(constraints) {
            Storage::TypeAndValue => {
                let mut map = Map::new();
                map.insert("type", member.name);
                map.insert("value", dump(union.value)?);
                Ok(map.into())
            }
            Storage::MapWithTag => {
                let tag = require_tag(&member, constraints)?;
                match dump(union.value)? {
                    Value::Nil => Ok(Value::Nil),
                    Value::Map(map) => {
                        let mut map = Arc::unwrap_or_clone(map);
                        map.remove_name(tag);
                        map.put(tag, member.tag_value.clone());
                        Ok(map.into())
                    }
                    _ => Err(TypeError::Invalid),
                }
            }
        }
    }
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let generators = members(constraints)
            .into_iter()
            .map(|member| {
                let generator = api::generator(&member.type_, &member.constraints)?;
                Some(generator.map(move |value| Value::union(member.name, value)))
            })
            .collect::<Option<Vec<Gen>>>()?;
        (!generators.is_empty()).then(|| Gen::one_of(generators))
    }

    fn equal(&self, left: &Value, right: &Value, constraints: &Keyword) -> bool {
        match (left, right) {
            (Value::Union(left), Value::Union(right)) if left.type_name == right.type_name => {
                match member(constraints, left.type_name) {
                    Some(member) => {
                        api::equal(&member.type_, &left.value, &right.value, &member.constraints)
                    }
                    None => left.value.loose_eq(&right.value),
                }
            }
            _ => left.loose_eq(right),
        }
    }
    fn simple_equality(&self) -> bool {
        false
    }
    fn storage_stability(&self, constraints: &Keyword) -> StorageStability {
        composite::least_stable(
            members(constraints)
                .iter()
                .map(|member| api::storage_stability(&member.type_, &member.constraints)),
        )
    }
    fn referenced_types(&self, constraints: &Keyword) -> Vec<(TypeRef, Keyword, Value)> {
        composite::referenced_types(constraints, atom!("types"))
    }

    // Changes
    fn handles_change(&self) -> bool {
        true
    }
    fn handle_change(&self, old: &Value, new: Value, constraints: &Keyword) -> TypeResult {
        match (old, new) {
            (Value::Union(old), Value::Nil) => {
                handle_member_change(constraints, old.type_name, &old.value, Value::Nil)
            }
            (old, Value::Union(new)) => {
                let Union { type_name, value } = Arc::unwrap_or_clone(new);
                match old {
                    Value::Union(old) if old.type_name == type_name => {
                        handle_member_change(constraints, type_name, &old.value, value)
                    }
                    _ => handle_member_change(constraints, type_name, &Value::Nil, value),
                }
            }
            (_, new) => Ok(new),
        }
    }
    fn prepare_change(&self, old: &Value, new: Value, constraints: &Keyword) -> TypeResult {
        let prepare = |name, old, new| prepare_member_change(constraints, name, old, new);
        let old = match old {
            Value::Union(old) => Some(&**old),
            _ => None,
        };
        match (old, new) {
            (_, Value::Nil) => Ok(Value::Nil),
            (Some(old), Value::Union(new)) => {
                let Union { type_name, value } = Arc::unwrap_or_clone(new);
                let old = if old.type_name == type_name { &old.value } else { &Value::Nil };
                prepare(type_name, old, value)
            }
            (Some(old), new) if composite::is_map(&new) => {
                match member(constraints, old.type_name) {
                    Some(member) if member.has_tag(&new) => prepare(member.name, &old.value, new),
                    _ => Ok(new),
                }
            }
            // Errors are reported when the result is cast.
            (old, new) => match cast_input(new.clone(), constraints) {
                Ok(Value::Union(cast)) => {
                    let Union { type_name, value } = Arc::unwrap_or_clone(cast);
                    let old = old.filter(|old| old.type_name == type_name);
                    prepare(type_name, old.map_or(&Value::Nil, |old| &old.value), value)
                }
                _ => Ok(new),
            },
        }
    }
    fn handle_change_array_enabled(&self) -> bool {
        true
    }
    fn handle_change_array(
        &self,
        old: &[Value],
        new: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        if !any_member(constraints, |type_| type_.handle_change_array_enabled()) {
            return Ok(new);
        }
        let mut out = new.clone();
        change_groups(old, group_unions(new), &mut out, |name, old, new| {
            let member = member(constraints, name).ok_or(TypeError::Invalid)?;
            let array = Keyword::new().with(atom!("items"), member.constraints_in(constraints));
            api::handle_change(&TypeRef::array(&member.type_), &old, new, &array)
        })?;
        Ok(out)
    }
    fn prepare_change_array_enabled(&self) -> bool {
        true
    }
    fn prepare_change_array(
        &self,
        old: &[Value],
        new: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        if !any_member(constraints, |type_| type_.prepare_change_array_enabled()) {
            return Ok(new);
        }
        let members = members(constraints);
        let mut out = new.clone();
        let mut groups: BTreeMap<Atom, Vec<(usize, Value)>> = BTreeMap::new();
        for (index, item) in new.into_iter().enumerate() {
            let (name, value) = match item {
                Value::Union(union) => {
                    let Union { type_name, value } = Arc::unwrap_or_clone(union);
                    (type_name, value)
                }
                item => {
                    let tagged =
                        |member: &&Member<'_>| !member.tag_value.is_nil() && member.has_tag(&item);
                    match members.iter().find(tagged) {
                        Some(member) => (member.name, item),
                        // Untagged values are left as they are.
                        None => continue,
                    }
                }
            };
            groups.entry(name).or_default().push((index, value));
        }
        change_groups(old, groups, &mut out, |name, old, new| {
            let member =
                members.iter().find(|member| member.name == name).ok_or(TypeError::Invalid)?;
            let array = Keyword::new().with(atom!("items"), member.constraints_in(constraints));
            api::prepare_change(&TypeRef::array(&member.type_), &old, new, &array)
        })?;
        Ok(out)
    }

    // Loading
    fn can_load(&self, constraints: &Keyword) -> bool {
        members(constraints).iter().any(|member| api::can_load(&member.type_, &member.constraints))
    }
    fn load(
        &self,
        values: Vec<Value>,
        load: &LoadStatement,
        constraints: &Keyword,
        context: &TypeLoadContext,
    ) -> Result<Vec<Value>> {
        if !self.can_load(constraints) {
            return Ok(values);
        }
        let mut out = values.clone();
        for (name, group) in group_unions(values) {
            let Some(member) = member(constraints, name) else {
                continue;
            };
            let [own, all] = load_for(load, name);
            let requested = own.is_some() || all.is_some();
            if !requested && !api::can_load(&member.type_, &member.constraints) {
                continue;
            }
            let mut nested = all.unwrap_or_default();
            nested.extend(own.unwrap_or_default());
            let (positions, values): (Vec<usize>, Vec<Value>) = group.into_iter().unzip();
            let loaded = api::load(&member.type_, values, &nested, &member.constraints, context)?;
            for (position, value) in positions.into_iter().zip(loaded) {
                out[position] = Value::union(name, value);
            }
        }
        Ok(out)
    }
    fn loaded(
        &self,
        value: &Value,
        path: &[Atom],
        constraints: &Keyword,
        opts: &LoadedOpts,
    ) -> bool {
        let Some((first, rest)) = path.split_first() else {
            return true;
        };
        let Value::Union(union) = value else {
            return false;
        };
        let Some(member) = member(constraints, union.type_name) else {
            return false;
        };
        let loaded = || api::loaded(&member.type_, &union.value, rest, &member.constraints, opts);
        if !opts.request {
            return *first == "value" && loaded();
        }
        if *first == "*" || *first == union.type_name {
            return loaded();
        }
        // Loading on another member does not concern this value.
        members(constraints).iter().any(|member| member.name == *first)
    }
    fn merge_load(
        &self,
        left: &LoadStatement,
        right: &LoadStatement,
        constraints: &Keyword,
        context: &MergeLoadContext,
    ) -> Result<LoadStatement> {
        let mut merged = LoadStatement::new();
        for member in members(constraints) {
            let ([left, left_all], [right, right_all]) =
                (load_for(left, member.name), load_for(right, member.name));
            let mut nested = LoadStatement::new();
            for statement in [left, right, left_all, right_all].into_iter().flatten() {
                nested = if nested.is_empty() {
                    statement
                } else {
                    let constraints = &member.constraints;
                    api::merge_load(&member.type_, &nested, &statement, constraints, context)?
                };
            }
            if !nested.is_empty() {
                merged.push((member.name, nested));
            }
        }
        Ok(merged)
    }
    fn get_rewrites(
        &self,
        merged_load: &LoadStatement,
        calculation: &QueryCalculation,
        constraints: &Keyword,
    ) -> Vec<Rewrite> {
        let mut rewrites = vec![];
        for item in merged_load.iter() {
            let LoadItem::Field { name, nested, .. } = item else {
                continue;
            };
            let Some(member) = member(constraints, *name) else {
                continue;
            };
            if !api::can_load(&member.type_, &member.constraints) {
                continue;
            }
            let inner = api::get_rewrites(&member.type_, nested, calculation, &member.constraints);
            rewrites.extend(inner.into_iter().map(|rewrite| match rewrite {
                Rewrite::Move { mut path, target, source } => {
                    path.insert(0, RewriteStep::Member(*name));
                    Rewrite::Move { path, target, source }
                }
                other => other,
            }));
        }
        rewrites
    }
    fn rewrite(&self, value: Value, rewrites: &[Rewrite], constraints: &Keyword) -> Value {
        let Value::Union(union) = value else {
            return value;
        };
        let Union { type_name, value } = Arc::unwrap_or_clone(union);
        let Some(member) = member(constraints, type_name) else {
            return Value::union(type_name, value);
        };
        let rewrites: Vec<Rewrite> = rewrites
            .iter()
            .filter_map(|rewrite| match rewrite {
                Rewrite::CleanupFieldAuth(load) => {
                    let [own, all] = load_for(load, type_name);
                    Some(Rewrite::CleanupFieldAuth(own.or(all).unwrap_or_default()))
                }
                Rewrite::Move { path, target, source } => match path.split_first() {
                    Some((RewriteStep::Member(name), rest)) if *name == type_name => {
                        Some(Rewrite::Move {
                            path: rest.to_vec(),
                            target: target.clone(),
                            source: source.clone(),
                        })
                    }
                    _ => None,
                },
            })
            .collect();
        let value = api::rewrite(&member.type_, value, &rewrites, &member.constraints);
        Value::union(type_name, value)
    }
}
